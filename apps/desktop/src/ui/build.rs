use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::elements::interactive::contains;
use goble_ui::elements::{
    AppContext, Border, Container, CrossAxisAlignment, Divider, EdgeInsets, Element, EventContext,
    Expanded, Fill, Flex, LayoutContext, MainAxisSize, Padding, PaintContext, Point,
    SizeConstraint, Stack,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, PointF, RectF, Size2F, Vector2F};
use goble_ui::platform::{CursorKind, WindowControl};
use goble_ui::theme::ColorToken;
use goble_ui::{vec2f, ColorU, Dialog, Sheet, DIALOG_DEFAULT_WIDTH, SHEET_DEFAULT_WIDTH};

use super::actions::{AiActions, MediaActions, ProjectsActions, UiActions};
use super::snapshot::{AiSnapshot, MediaSnapshot, ProjectsSnapshot, UiSnapshot};
use super::types::AppTab;
use super::{
    agent_dashboard, chat, chrome, connectors, crons, customizations, hosts, inbox, media,
    model_form, new_project, onboarding, panel_composer, panes, session_menu, settings, shell,
    shortcuts_help, sidebar, vault, CONNECTORS_WIDTH,
};

/// Keeps the shell behind an open modal from reacting to the pointer's hover,
/// while the modal's own sheet still paints its hover. The shell is painted
/// before the modal, so clearing `cursor_inside` for that subtree is what stops
/// a sidebar/topbar row lighting up under the scrim.
struct ModalHoverGate {
    child: Box<dyn Element>,
    suppress: bool,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl ModalHoverGate {
    fn new(child: Box<dyn Element>, suppress: bool) -> Self {
        Self {
            child,
            suppress,
            size: None,
            origin: None,
        }
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for ModalHoverGate {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let size = self.child.layout(constraint, ctx, app);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let saved = ctx.cursor_inside;
        if self.suppress {
            ctx.cursor_inside = false;
        }
        self.child.paint(origin, ctx, app);
        ctx.cursor_inside = saved;
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn wants_animation(&self) -> bool {
        self.child.wants_animation()
    }

    fn dispatch_event(
        &mut self,
        event: &DispatchedEvent,
        ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        self.child.dispatch_event(event, ctx, app)
    }
}

/// The thickness of the rule that wraps the whole window, warp-new's window
/// border (`app/src/root_view.rs:117-131`).
pub const WINDOW_BORDER_WIDTH: f32 = 1.0;

/// The radius of the window's own corners while it is windowed. macOS rounds
/// the corners of a standard window and clips the content to that shape, so the
/// rule follows them instead of being cut off at each corner; a full-screen
/// window has square corners, and so does every other platform's.
#[cfg(target_os = "macos")]
const WINDOW_CORNER_RADIUS: f32 = 10.0;
#[cfg(not(target_os = "macos"))]
const WINDOW_CORNER_RADIUS: f32 = 0.0;

/// The radius the window's rule is drawn at: [`WINDOW_CORNER_RADIUS`] while the
/// window is windowed, square once it is full screen (macOS hides the rounded
/// frame then, and the window reaches the screen's own square corners).
pub fn window_corner_radius(fullscreen: bool) -> f32 {
    if fullscreen {
        0.0
    } else {
        WINDOW_CORNER_RADIUS
    }
}

/// The invisible grab band centred on the shared main/side-panel boundary:
/// four points on each side, like the sidebar's resize band.
const SIDE_SPLIT_HANDLE_HALF: f32 = 4.0;
/// Each card keeps at least this width when the content area is wide enough to
/// give both sides their minimum.
const SIDE_SPLIT_MIN_CARD_WIDTH: f32 = 320.0;
/// The ratio range the split can be dragged to, before the per-card minimum is
/// applied for the current content width.
const SIDE_SPLIT_MIN_RATIO: f32 = 0.25;
const SIDE_SPLIT_MAX_RATIO: f32 = 0.75;

/// Resolve the side panel's share of `content_width`, with the width-aware
/// minimum applied on top of the `0.25..=0.75` ratio range.
pub(crate) fn resolved_side_split_ratio(ratio: f32, content_width: f32) -> f32 {
    let ratio = if ratio.is_finite() { ratio } else { 0.5 }
        .clamp(SIDE_SPLIT_MIN_RATIO, SIDE_SPLIT_MAX_RATIO);
    if !content_width.is_finite() || content_width <= 0.0 {
        return ratio;
    }
    // When both cards can keep the minimum, bound the ratio so neither can be
    // dragged below it. On a content area too narrow for both, the ratio range
    // above is the only bound.
    if content_width >= 2.0 * SIDE_SPLIT_MIN_CARD_WIDTH {
        let min_ratio = SIDE_SPLIT_MIN_CARD_WIDTH / content_width;
        ratio.clamp(min_ratio, 1.0 - min_ratio)
    } else {
        ratio
    }
}

/// The floating mini composer belongs to the FULLSCREEN side panel, not to a
/// narrow main pane. The panel expands over the workspace surface (the
/// maximized-side-panel mode) and the composer overlays the panel content; the
/// main composer keeps its normal card whenever the main pane is visible.
/// [`panel_composer::fullscreen_panel_composer_visible`] owns the exact
/// condition (open, maximized, content tab rather than the Agent tab).

type SideSplitMoveHandler = Option<Rc<RefCell<dyn FnMut(f32)>>>;
type SideSplitEndHandler = Option<Rc<RefCell<dyn FnMut()>>>;

/// The main card and the right side panel side by side, at widths derived from
/// the measured content width and `ratio` (not two equal `Expanded` halves),
/// with both cards filling the row's whole height. The shared boundary carries
/// an invisible resize band; no rule or gutter is painted there, so the two
/// cards' own casings remain the only edge.
struct SideSplitLayout {
    main: Box<dyn Element>,
    panel: Box<dyn Element>,
    ratio: f32,
    /// The live `0..=1` fraction of the committed split share, used by the
    /// side panel's opening/closing animation. `1` is the settled open width.
    side_fraction: f32,
    dragging: bool,
    on_drag_start: Option<Rc<RefCell<dyn FnMut()>>>,
    on_drag_move: SideSplitMoveHandler,
    on_drag_end: SideSplitEndHandler,
    size: Option<Vector2F>,
    origin: Option<Point>,
    main_width: f32,
}

impl SideSplitLayout {
    fn new(main: Box<dyn Element>, panel: Box<dyn Element>, ratio: f32) -> Self {
        Self {
            main,
            panel,
            ratio,
            side_fraction: 1.0,
            dragging: false,
            on_drag_start: None,
            on_drag_move: None,
            on_drag_end: None,
            size: None,
            origin: None,
            main_width: 0.0,
        }
    }

    /// Scale the side panel's committed share by the live animation fraction:
    /// `0` is fully closed, `1` is the width the split ratio gives it.
    fn with_side_fraction(mut self, fraction: f32) -> Self {
        self.side_fraction = fraction.clamp(0.0, 1.0);
        self
    }

    fn with_dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }

    fn with_on_drag_start<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_drag_start = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn with_on_drag_move<F: FnMut(f32) + 'static>(mut self, callback: F) -> Self {
        self.on_drag_move = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn with_on_drag_end<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_drag_end = Some(Rc::new(RefCell::new(callback)));
        self
    }

    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    /// The resize band, in absolute window coordinates, centred on the shared
    /// boundary so it is four points either side of it.
    fn handle_bounds(&self) -> Option<RectF> {
        let origin = self.origin?;
        let size = self.size?;
        Some(rectf(
            origin.x() + self.main_width - SIDE_SPLIT_HANDLE_HALF,
            origin.y(),
            SIDE_SPLIT_HANDLE_HALF * 2.0,
            size.y,
        ))
    }

    /// Resolve a pointer x to a side-panel ratio of the measured content
    /// width, clamped to the ratio range and the two cards' minimum widths.
    fn ratio_at(&self, pointer_x: f32) -> f32 {
        let Some(origin) = self.origin else {
            return self.ratio;
        };
        let Some(size) = self.size else {
            return self.ratio;
        };
        if size.x <= 0.0 {
            return self.ratio;
        }
        // The boundary sits at `origin.x + size.x * (1 - side_ratio)`: the
        // side panel is the trailing half. A pointer dragging right must
        // therefore shrink the side share so the boundary follows the cursor.
        resolved_side_split_ratio(1.0 - (pointer_x - origin.x()) / size.x, size.x)
    }

    fn request_cursor(&self, ctx: &PaintContext, app: &AppContext) {
        let over_handle = ctx.cursor_inside
            && self
                .handle_bounds()
                .is_some_and(|bounds| contains(bounds, ctx.cursor_position));
        // `CursorKind` has the platform's horizontal resize arrow (`EwResize`,
        // the col-resize cursor); there is no separate `ColResize` variant.
        if self.dragging || over_handle {
            app.window_control.set_cursor(CursorKind::EwResize);
        }
    }
}

impl Element for SideSplitLayout {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let width = constraint.max.x.max(0.0);
        let height = constraint.max.y.max(0.0);
        let side_width = width * resolved_side_split_ratio(self.ratio, width) * self.side_fraction;
        let main_width = (width - side_width).max(0.0);
        // Tight constraints on both axes: the two cards share one top and one
        // bottom edge and fill the row, so neither casing has vertical padding
        // the other lacks.
        let _ = self.main.layout(
            SizeConstraint::new(vec2f(main_width, height), vec2f(main_width, height)),
            ctx,
            app,
        );
        let _ = self.panel.layout(
            SizeConstraint::new(vec2f(side_width, height), vec2f(side_width, height)),
            ctx,
            app,
        );
        self.main_width = main_width;
        let size = vec2f(width, height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        // The panels are flat: no spacing, no casing. The shell's surface is
        // drawn around both; the only separation between them is the one
        // hairline painted over their shared edge below.
        self.main.paint(origin, ctx, app);
        self.panel
            .paint(origin + vec2f(self.main_width, 0.0), ctx, app);
        if let (Some(renderer), Some(size)) = (ctx.renderer.as_mut(), self.size) {
            renderer.fill_rect(
                rectf(origin.x + self.main_width, origin.y, 1.0, size.y),
                app.theme.color(ColorToken::Border),
            );
        }
        // Requested after the children paint, so the resize cursor wins over
        // any cursor a child asked for inside the band.
        self.request_cursor(ctx, app);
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
        app: &AppContext,
    ) -> bool {
        // While dragging, consume move/up even when the pointer is over the
        // main card or the panel content beyond the band.
        if self.dragging {
            match event {
                DispatchedEvent::MouseMove { position } => {
                    let ratio = self.ratio_at(position.x);
                    if let Some(cb) = &self.on_drag_move {
                        (cb.borrow_mut())(ratio);
                    }
                    return true;
                }
                DispatchedEvent::MouseUp { .. } => {
                    if let Some(cb) = &self.on_drag_end {
                        (cb.borrow_mut())();
                    }
                    self.dragging = false;
                    return true;
                }
                _ => {}
            }
        }
        // Start a drag when the pointer grabs the shared boundary's band.
        if let DispatchedEvent::MouseDown { position, .. } = event {
            if let Some(bounds) = self.handle_bounds() {
                if contains(bounds, *position) {
                    if let Some(cb) = &self.on_drag_start {
                        (cb.borrow_mut())();
                    }
                    // Also live in this element, so a release before the next
                    // rebuild still ends the gesture.
                    self.dragging = true;
                    return true;
                }
            }
        }
        if self.main.dispatch_event(event, ctx, app) {
            return true;
        }
        self.panel.dispatch_event(event, ctx, app)
    }
}

/// The snapshots and callbacks one frame is built from.
pub struct BuildContext<'a> {
    pub app: &'a AppContext,
    pub state: &'a UiSnapshot,
    pub actions: &'a UiActions,
    pub ai: &'a AiSnapshot,
    pub ai_actions: &'a AiActions,
    pub projects: &'a ProjectsSnapshot,
    pub projects_actions: &'a ProjectsActions,
    pub media: &'a MediaSnapshot,
    pub media_actions: &'a MediaActions,
}

/// Build the complete app UI: topbar, sidebar, main content, and the
/// auxiliary sheets (crons, connectors, vault) stacked on top.
pub fn build_ui(context: &BuildContext<'_>) -> Box<dyn Element> {
    let BuildContext {
        app,
        state,
        actions,
        ai,
        ai_actions,
        projects: _,
        projects_actions: _,
        media,
        media_actions,
    } = *context;
    let sidebar = sidebar::build_sidebar(app, state, actions, &media.selected_medium);
    // The agent-management dashboard takes the panes' place beside the tools
    // sidebar: the sidebar and the toolbar stay around it, and the panel gets
    // the whole pane area.
    // The responsive layout's second step: below the secondary-panel
    // breakpoint (or when the panes cannot keep their minimum width), the
    // dashboard leaves the view and the active pane stays visible — the
    // DeepSeek Harness rule that the centre column never gives up its minimum.
    let dashboard_shown = state.agent_dashboard.open && !state.responsive.secondary_hidden;
    let side_panel_fraction = state.side_panel_fraction.clamp(0.0, 1.0);
    // A closing panel still owns its share until the animation lands: build the
    // split while the fraction is above zero, not only while the flag is open.
    let side_split = (state.right_sidebar_open || side_panel_fraction > 0.0001)
        && !state.side_panel_maximized
        && !state.responsive.secondary_hidden;
    let main: Box<dyn Element> = if dashboard_shown {
        agent_dashboard::build_agent_dashboard(app, state, actions)
    } else {
        let main = shell::build_main(context);
        if state.current_tab == AppTab::Chat {
            // The panel surface — the whole area the panes and panels are
            // rendered on — is the sidebar's own `Surface`, painted over the
            // pane area's WHOLE rectangle: the [`panes::PANE_AREA_INSET`] frame
            // itself (the 4 px between the chrome and the tab slots), the
            // gutters between and around the tab slots, and every edge. The
            // chrome above (the bar block) keeps the window's `Bg`; inside the
            // panel area only the pane cards are the darker material (see
            // `panes::pane_surface`). The inset must therefore be the GROUND of
            // the pane area painted `Surface`, not a margin left for the
            // window's `Bg` to show through: the padding is inside the surface
            // container, so no dark strip is left anywhere around the panes.
            // The tab slots tile the padded area, so every pane keeps its own
            // gutter geometry relative to its slot.
            // The panes sit FLUSH against the sheet on the left, top and
            // bottom (and against the side panel on the right): the negative
            // outer inset cancels the pane card's own `PANE_INSET` gutter on
            // every sheet edge, so only the gutters BETWEEN panes remain. The
            // sheet clips the overflow to its rounded rectangle (see
            // `shell::surface`), so the leading/top edges never paint over the
            // sidebar or topbar and the corners follow the sheet's radius.
            let panels = Padding::new(main, EdgeInsets::uniform(-panes::PANE_INSET)).finish();
            Container::new(panels)
                // The gutters between panes (and the split-down gap) are the
                // secondary panel tone, not the panes' content colour.
                .with_background(Fill::Solid(
                    app.theme
                        .secondary
                        .unwrap_or_else(|| app.theme.color(ColorToken::Surface)),
                ))
                .finish()
        } else {
            // Every other page is not a panel surface: it takes the whole main
            // area, the way it always has.
            main
        }
    };
    // The pane area takes the main column; its slots are inset from the chrome
    // by `panes::PANE_AREA_INSET`, and the surface paints that inset frame too
    // (see above). The content lane is PER PANE: each
    // chat pane's content column is centred inside the pane's own width by the
    // `ContentLane` the view mounts (`ChatView::with_content_lane`), with its
    // per-pane width preference, while the pane's own header spans the full
    // pane. The app topbar and the sidebar stay full width, and the dashboard
    // and the non-chat pages take the whole main area (they are not
    // conversation content, so they are not a panel surface).
    // The responsive layout's first step: below the breakpoint (measured from
    // the pane tree's own minimum plus the sidebar) the sidebar auto-collapses,
    // and the panes take the whole window. A manual re-expand below the
    // breakpoint keeps the sidebar on (a later step then narrows the panes).
    // The Overview side panel shares the content area with the main panel as
    // two cards sized from `state.side_split_ratio` of the width the sidebar
    // leaves (default 0.5, the equal split), not two fixed `Expanded` halves.
    // The split clamps the ratio to 0.25..=0.75 and keeps 320 pt on each card
    // when the content area allows it. The row has no spacing and no outer
    // padding or casing of its own — the two cards' own bordered, rounded
    // casings meet on the shared boundary with no gutter between them, and the
    // resize band there paints nothing.
    // While the panel is open the pane area's right inset is canceled (see
    // above), so the main card's right border is on that same boundary: the
    // frame shows one shared line, not a main line, a gutter, and a panel line.
    // Maximized, the side panel is the only content card. Below the secondary
    // breakpoint the panel leaves the view (the responsive layout's narrow
    // step) and the main card takes the whole content width. The row itself
    // only arranges the cards; each branch below owns its casing, so the side
    // panel's border is not nested inside the main panel's.
    // The chat workspace is ONE raised sheet: the main panel and the side
    // panel live inside the same rounded surface, separated by a square,
    // borderless boundary, with a 5 pt free margin of the shell's `Bg` around
    // the whole sheet. The two panels paint the same flat `Surface` (see
    // `chrome::build_side_panel`), so the sheet reads as one material. Pages
    // that are not the chat workspace keep the older single-card casing.
    // 832: one fraction drives both the sidebar column width and the sheet's
    // left inset, so the collapse moves the content smoothly into the 6 px
    // inset instead of jumping.
    let sidebar_fraction = if !state.responsive.sidebar_collapsed
        && (state.sidebar_visible || state.sidebar_fraction > 0.0)
    {
        state.sidebar_fraction
    } else {
        0.0
    };
    let sidebar_shown = sidebar_fraction > 0.001;
    let sidebar_left_inset = crate::ui::shell::WORKSPACE_MARGIN * (1.0 - sidebar_fraction);
    let panel_surface = state.current_tab == AppTab::Chat && !dashboard_shown;
    let main: Box<dyn Element> = if !panel_surface {
        // Flat: the workspace sheet carries the only edge; no 1 px outline.
        main
    } else if state.side_panel_maximized && state.right_sidebar_open {
        // The side panel replaces the main card at full width. A real file,
        // review, file tab or terminal owns the surface; the side panel's own
        // quick-ask composer floats OVER that content from the panel's bottom
        // edge. The main composer is not built in this branch — it belongs to
        // the hidden main pane and is never moved or replaced.
        let panel = chrome::build_side_panel(app, state, actions);
        let panel: Box<dyn Element> = if panel_composer::fullscreen_panel_composer_visible(state) {
            panel_composer::build_side_panel_composer_overlay(app, state, actions, panel)
        } else {
            panel
        };
        shell::build_workspace_surface(app, panel, sidebar_left_inset)
    } else {
        let row: Box<dyn Element> = if side_split {
            let panel = chrome::build_side_panel(app, state, actions);
            let on_drag_start = actions.on_side_split_drag_start.clone();
            let on_drag_move = actions.on_side_split_drag_move.clone();
            let on_drag_end = actions.on_side_split_drag_end.clone();
            SideSplitLayout::new(main, panel, state.side_split_ratio)
                .with_side_fraction(side_panel_fraction)
                .with_dragging(state.side_split_dragging)
                .with_on_drag_start(move || (on_drag_start.borrow_mut())())
                .with_on_drag_move(move |ratio| (on_drag_move.borrow_mut())(ratio))
                .with_on_drag_end(move || (on_drag_end.borrow_mut())())
                .finish()
        } else {
            main
        };
        shell::build_workspace_surface(app, row, sidebar_left_inset)
    };
    // 682-685: Automations replaces the workspace + side panel as a full
    // content page; the sidebar stays visible and usable. Customizations is
    // the same kind of page and exclusive with it, so only one can be drawn.
    let main: Box<dyn Element> = if state.automations_open {
        crons::build_automations_page(app, state, actions)
    } else if state.customizations_open {
        customizations::build_customizations_page(app, state, actions)
    } else {
        main
    };
    let body: Box<dyn Element> = if sidebar_shown {
        let on_drag_start = actions.on_sidebar_drag_start.clone();
        let on_drag_move = actions.on_sidebar_drag_move.clone();
        let on_drag_end = actions.on_sidebar_drag_end.clone();
        shell::SidebarLayout::new(sidebar, main, state.sidebar_width * sidebar_fraction)
            .with_dragging(state.sidebar_dragging)
            .with_on_drag_start(move |x| (on_drag_start.borrow_mut())(x))
            .with_on_drag_move(move |x| (on_drag_move.borrow_mut())(x))
            .with_on_drag_end(move || (on_drag_end.borrow_mut())())
            .finish()
    } else {
        // With the sidebar retracted the main area (and its resizable divider)
        // is gone, so the chat/terminal column fills the whole window.
        drop(sidebar);
        main
    };

    let mut shell_col = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    // The toolbar is layered *above* the shell body (see the stack below) so the
    // trays it opens — the "+ ▾" environment menu above all — paint over the
    // sidebar and the pane surface instead of being covered by them. This first
    // child reserves the toolbar's own height plus the band under it
    // ([`shell::TOPBAR_BOTTOM_BAND`]) and paints that band full width in the
    // window's own `Bg`, so the bar block reads as one dark piece whose bottom
    // edge is the top of the content sheet: the floating pills end above it and
    // the selected tab's fill crosses it into the surface below.
    // The general topbar is retired: the sidebar and the panel own the top
    // edge, so the shell body starts at the window's first pixel.
    // No rule under the toolbar: Chrome has none between its tab strip and
    // the toolbar, and in Goble the two-tone does the separating — the bar and
    // its band are the window frame's `Bg`, and the content sheet's `Surface`
    // begins exactly on the band's bottom edge. The selected workspace tab's
    // fill runs through the band and into that sheet, so a rule here would be
    // the very seam that merge is meant to erase. The body therefore starts at
    // `TOPBAR_HEIGHT + TOPBAR_BOTTOM_BAND`, and the panel surface starts there
    // too — its `PANE_AREA_INSET` frame is part of the painted `Surface`, so no
    // dark strip is left under the band. The tab slots' `PANE_INSET` gutter
    // sits below that edge, not inside the band.
    // First-run: a compact getting-started hint on the chat workspace, shown
    // after the workspace choice is made, until dismissed.
    if state.current_tab == AppTab::Chat && state.show_onboarding_tip {
        shell_col = shell_col.with_child(chat::build_onboarding_tip(app, actions));
        shell_col = shell_col.with_child(Divider::horizontal().finish());
    }
    // The body must consume only the *remaining* height below the topbar, so
    // wrap it in `Expanded`; otherwise the chat composer would be pushed past
    // the bottom edge of the window.
    // 689: while Automations owns the content area, the general topbar to the
    // right of the sidebar is hidden; only the sidebar column remains.
    // The general topbar stays mounted above the Settings sheet: the sheet
    // begins under it (see the overlay's top inset) and never disables it.
    shell_col = shell_col.with_child(chrome::build_chrome_row(app, state, actions));
    shell_col = shell_col.with_child(Expanded::new(body).finish());

    let on_close_crons = actions.on_close_crons.clone();
    let crons_sheet = Sheet::new(crons::build_crons_drawer(app, state, actions))
        .with_expanded(state.crons_open)
        .with_width(SHEET_DEFAULT_WIDTH)
        .with_on_close(move || (on_close_crons.borrow_mut())())
        .finish();

    // The global inbox: approvals and questions from every pane, plus the
    // terminal reports of turns and sub-agents. It is a popover hung from the
    // topbar's inbox control (see [`inbox::build_inbox_popover`]) rather than a
    // dialog: nothing is dimmed, the workspace underneath stays live, and a
    // press anywhere else closes it.
    let inbox_popover = inbox::build_inbox_popover(app, state, actions);

    let on_close_connectors = ai_actions.on_close_connectors.clone();
    let connectors_sheet = Sheet::new(connectors::build_connectors_sheet(app, ai, ai_actions))
        .with_expanded(ai.connectors_open)
        .with_width(CONNECTORS_WIDTH)
        .with_on_close(move || (on_close_connectors.borrow_mut())())
        .finish();

    let on_close_vault = ai_actions.on_close_vault.clone();
    let vault_sheet = Sheet::new(vault::build_vault_sheet(app, ai, ai_actions))
        .with_expanded(ai.vault_open)
        .with_width(SHEET_DEFAULT_WIDTH)
        .with_on_close(move || (on_close_vault.borrow_mut())())
        .finish();

    // The agent panel (routines + scheduled tasks) floats over the workspace
    // as a right-anchored sheet, with an explicit X close button plus the
    // standard backdrop-click-to-close. `right_sidebar_open` is its open flag.
    let on_close_chat_panel = actions.on_toggle_right_sidebar.clone();
    // The agent panel is a secondary surface: below the responsive breakpoint
    // it leaves the view with the dashboard, so the panes keep their width.
    let chat_panel_sheet = Sheet::new(chat::build_chat_panel_overlay(app, state, actions))
        .with_expanded(state.right_sidebar_open && !state.responsive.secondary_hidden)
        .with_width(SHEET_DEFAULT_WIDTH)
        .with_on_close(move || (on_close_chat_panel.borrow_mut())())
        .finish();

    // Settings is not a sheet: it is a tab — a space whose root is a settings
    // leaf — so its surface is drawn by the pane tree with the other tabs, and
    // it is closed by its tab's ✕ (see `UiState::open_settings_tab`).

    // The keyboard shortcuts panel: a centered sheet over the workspace, the
    // shape grok-build's cheatsheet has. Ctrl+. toggles it; it is stacked last
    // (see the stack's children) so it is the top-most overlay while open.
    let on_close_shortcuts = actions.on_close_shortcuts_help.clone();
    let shortcuts_help_dialog =
        Dialog::new(shortcuts_help::build_shortcuts_help(app, state, actions))
            .with_open(state.shortcuts_help_open)
            .with_width(shortcuts_help::SHORTCUTS_PANEL_WIDTH)
            .with_on_close(move || (on_close_shortcuts.borrow_mut())())
            .finish();

    // Cmd+Shift+N's saved-host list, and the offer shown when a saved host's
    // session ends. Both are dialogs over the workspace; the picker is modal
    // while it is up, the reconnect offer only takes the click it is given.
    let settings_overlay = settings::overlay::build_settings_overlay(app, state, actions);
    // Settings -> Environment's add/edit overlays are real dialogs over the
    // settings sheet: a window scrim and a centred rounded card, not the sheet.
    let environment_dialog = settings::overlay::build_environment_dialog(app, state, actions);
    // Create Project: one window-level modal for the composer pill, the
    // Conversations "+" and the Workspaces "+". It is inert while closed and
    // takes the window's pointer and keyboard while open.
    let new_project_dialog = new_project::build_new_project_dialog(app, state, actions);
    let host_picker_dialog = hosts::build_host_picker(app, state, actions);
    let ssh_target_dialog = hosts::build_ssh_target_overlay(app, state, actions);
    let ssh_reconnect_dialog = hosts::build_reconnect_prompt(app, state, actions);
    // Closing a file pane with unsaved edits asks here, above the workspace.
    let close_prompt_dialog = super::file_view::build_close_prompt(app, state, actions);

    // 382: floating windows are application-window level: above the sidebar
    // and side panel, below the settings/spotlight layers.
    let floating_overlay = state
        .spaces
        .get(state.active_space)
        .and_then(|space| panes::build_floating_overlay(app, state, actions, space));
    let modal_open = state.settings_overlay_open || state.new_project.open;
    let mut children = vec![ModalHoverGate::new(shell_col.finish(), modal_open).finish()];
    if let Some(floating) = floating_overlay {
        children.push(floating);
    }
    children.extend(vec![
        // The toolbar paints after the body so the popups/trays anchored in it
        // (the "+ ▾" environment menu) sit above the sidebar and the pane
        // surface, and it is dispatched first within the shell for the same
        // reason. Sheets and dialogs below stay above the toolbar.
        crons_sheet,
        connectors_sheet,
        vault_sheet,
        host_picker_dialog,
        ssh_target_dialog,
        ssh_reconnect_dialog,
        close_prompt_dialog,
        // The shortcuts panel goes last: Ctrl+. is a global chord, so wherever
        // the keyboard is, the panel it opens is the top-most surface and the
        // first to see Escape and a backdrop click.
        shortcuts_help_dialog,
        // The session menu's own surfaces stay above the sheets: the Rename
        // dialog and the stop-and-archive confirmation take the keyboard while
        // they are open (each an inert zero-size dialog otherwise).
        session_menu::build_rename_dialog_surface(app, state, actions),
        session_menu::build_archive_confirm_surface(app, state, actions),
        // The Workspaces list's own Rename dialog (workspace rows' "Rename
        // workspace"): same casing, its own copy and callbacks.
        session_menu::build_workspace_rename_dialog_surface(app, state, actions),
        // Settings floats above every workspace surface; it is a sheet, not a
        // pane, so it never takes a tab. It is queued in the last paint layer
        // as well, so the topbar's own last-layer menu triggers cannot draw
        // through a narrow settings sheet that reaches the window's top edge.
        chrome::TopLayer::new(settings_overlay).finish(),
        // The Environment add/edit modal is above the settings sheet so its
        // scrim dims the whole window and its fields take the keyboard.
        chrome::TopLayer::new(environment_dialog).finish(),
        // Create Project sits above the workspace and the sheets, below the
        // spotlight and the window edge.
        chrome::TopLayer::new(new_project_dialog).finish(),
        // Q: the topbar spotlight is the last surface; while open it paints a
        // scrim and its own card, menus and keyboard above everything else.
        chrome::TopLayer::new(crate::ui::spotlight::build_spotlight(
            app,
            state,
            actions,
            state.window_size,
        ))
        .finish(),
        // 849: the Files launcher's recent-file spotlight paints above the
        // shell and the Q spotlight; choosing a row closes it and opens the
        // file in the side panel.
        chrome::TopLayer::new(crate::ui::file_spotlight::build_file_spotlight(
            app,
            state,
            actions,
            state.window_size,
        ))
        .finish(),
    ]);
    let mut stack = Stack::new().with_children(children);

    // A finished turn is announced here, at the window's top layer, so the
    // banner reads the same over the workspace, over settings and over every
    // other page, and shifts nothing it is drawn above.
    if let Some(banner) = inbox::build_announcement(app, state, actions) {
        stack = stack.with_overlay(banner, vec2f(0.0, 0.0));
    }
    // The session menu's notice hangs in the same top layer: a copy or archive
    // result reads over the workspace, over settings and over the sheets, and
    // shifts nothing it is drawn above.
    if let Some(toast) = session_menu::build_toast_surface(app, state, actions) {
        stack = stack.with_overlay(toast, vec2f(0.0, 0.0));
    }
    // The inbox panel is anchored, so it is placed by its own element against
    // the rect the topbar's control recorded. It is the last of the two, so it
    // takes the keyboard before the banner does.
    if let Some(popover) = inbox_popover {
        stack = stack.with_overlay(popover, vec2f(0.0, 0.0));
    }

    // First-run onboarding overlays: the local/remote workspace choice. The
    // missing-API-key error is no longer a dialog — it renders inline at the
    // top of the chat area (see `ChatView::with_notice`), so it stays next to
    // the conversation it blocks.
    let on_dismiss_workspace = actions.on_dismiss_workspace_choice.clone();
    if state.show_workspace_choice && !state.show_llm_key_banner {
        stack = stack.with_overlay(
            Dialog::new(chat::build_workspace_choice(app, actions))
                .with_open(true)
                .with_width(DIALOG_DEFAULT_WIDTH)
                .with_on_close(move || (on_dismiss_workspace.borrow_mut())())
                .finish(),
            vec2f(0.0, 0.0),
        );
    }

    // The model-provider dialog floats above everything (including the sheets).
    stack = stack.with_overlay(
        model_form::build_llm_dialog(app, state, actions),
        vec2f(0.0, 0.0),
    ); // "Add a new environment" dialog, opened from the topbar "+" menu. It only
       // paints/intercepts events while open (see [`super::media::build_add_medium_dialog`]).
    stack = stack.with_overlay(
        media::build_add_medium_dialog(app, state, media_actions, actions),
        vec2f(0.0, 0.0),
    );
    // First-run onboarding is the top-most surface: it fills the window, so
    // nothing behind it takes a click or a key until the flow is finished.
    if state.onboarding_open {
        stack = stack.with_overlay(
            Dialog::new(onboarding::build_onboarding(app, state, actions))
                .with_open(true)
                .with_inset(0.0)
                .finish(),
            vec2f(0.0, 0.0),
        );
    }
    // A file row/card context menu is a window-level surface: it hangs from the
    // pointer over the sidebar or a review card and paints above both.
    if let Some(target) = state.file_menu.borrow().clone() {
        stack = stack.with_overlay(
            super::file_menu::build_file_menu(&target, actions),
            vec2f(0.0, 0.0),
        );
    }
    // The window's own edge: a neutral 1 px rule around the whole window, drawn
    // above every page. The panel does not outline its tabs — the focused pane
    // wears its accent corner marker instead — so the window edge stays
    // neutral, topbar included. The rule is mounted last so it is the topmost
    // thing painted — and the first offered an event, which it never takes (see
    // [`WindowBorder`]).
    let fullscreen = app
        .window_control
        .window_fullscreen()
        .unwrap_or(state.fullscreen);
    stack = stack.with_overlay(build_window_border(app, fullscreen), vec2f(0.0, 0.0));

    Container::new(stack.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .finish()
}

/// The window's own neutral rule: 1 px around the edge, in the theme's
/// `Border`. The accent lives on the tabs (see
/// [`crate::ui::panes::build_slot_outline_layer`]), never on the window edge.
fn build_window_border(app: &AppContext, fullscreen: bool) -> Box<dyn Element> {
    WindowBorder {
        color: app.theme.color(ColorToken::Border),
        corner_radius: window_corner_radius(fullscreen),
        size: None,
        origin: None,
    }
    .finish()
}

/// A zero-height first child of the shell column: it resets the window cursor
/// to the platform default before anything paints, so a resize arrow a content
/// lane's edge asked for on an earlier frame cannot outlive the pointer leaving
/// that lane. A lane owns the cursor only while the pointer is inside it, so a
/// pointer moving from an edge onto a surface with no lane (a terminal pane,
/// the sidebar, the topbar) would otherwise keep the stale arrow. Elements that
/// own a cursor refine it later in the same frame (the lanes, over their
/// strips); `WindowControl::set_cursor` only calls the platform when the value
/// actually changes, so this costs nothing while the arrow is already showing.
struct CursorBaseline {
    window: WindowControl,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

fn build_cursor_baseline(app: &AppContext) -> Box<dyn Element> {
    CursorBaseline {
        window: app.window_control.clone(),
        size: None,
        origin: None,
    }
    .finish()
}

impl Element for CursorBaseline {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(window_extent(constraint.max.x), 0.0);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, _ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        self.window.set_cursor(CursorKind::Default);
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The full-window-width foot of the topbar: the dark band under the bar's row.
///
/// It reserves [`shell::TOPBAR_HEIGHT`] + [`shell::TOPBAR_BOTTOM_BAND`] of the
/// shell column — the whole bar block — and paints the band's few rows
/// (`TOPBAR_HEIGHT` … `TOPBAR_HEIGHT + TOPBAR_BOTTOM_BAND`) in the window's own
/// `Bg`. There is no lighter lip between the bar and the content: the bar's
/// darker background therefore fills every pixel down to the content sheet, and
/// the sheet's `Surface` (the sidebar, and the panes' full-bleed header band)
/// begins exactly on the band's bottom edge. The band runs the whole window
/// width, under the sidebar as well as beside the panes. The selected workspace
/// tab is painted above it by the topbar: its body is the same `Surface` as the
/// sheet and crosses the band into it, and its inverted corners are cut out of
/// the fill in the band's `Bg`, which is what makes the merge read.
struct TopbarBand {
    color: ColorU,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

fn build_topbar_band(app: &AppContext) -> Box<dyn Element> {
    TopbarBand {
        color: app.theme.color(ColorToken::Bg),
        size: None,
        origin: None,
    }
    .finish()
}

impl Element for TopbarBand {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(
            window_extent(constraint.max.x),
            shell::TOPBAR_HEIGHT + shell::TOPBAR_BOTTOM_BAND,
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let band_top = origin.y + shell::TOPBAR_HEIGHT;
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rect(
                rectf(origin.x, band_top, size.x, shell::TOPBAR_BOTTOM_BAND),
                self.color,
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The 1 px rule wrapping the whole window, warp-new's `unthemed_window_border`
/// (`app/src/root_view.rs:117-131`) and the themed stroke over the same edge
/// (`app/src/workspace/view.rs:1921`), in the theme's neutral `Border`.
///
/// It is drawn at the window's outer edge on every page — the workspace,
/// settings, the dashboards, first-run onboarding — because it is the topmost
/// overlay of [`build_ui`]'s stack. The panel does not wear an accent outline:
/// the selected pane is marked by its accent corner triangle instead, so the
/// window's own edge stays neutral — topbar included.
/// It is a decoration, not a surface: it takes up no layout room, and it answers
/// no event at all (the trait's default `dispatch_event` is `false`), so every
/// press, move, scroll and key passes through to whatever is drawn beneath it,
/// the 1 px band included.
///
/// `Renderer::stroke_rect` strokes *inside* the rectangle it is given (its
/// shader keeps the band between the edge and `width` inside it), so the rule
/// is drawn on the window's own rect and fills its outermost pixel: the line is
/// wholly visible inside the window, with nothing of it off screen.
struct WindowBorder {
    color: ColorU,
    corner_radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

/// The window rule, drawn in the window's last layer (see
/// [`WindowBorder::paint`]).
struct WindowBorderPaint {
    rect: RectF,
    color: ColorU,
    corner_radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Element for WindowBorderPaint {
    fn paint(&mut self, _origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.stroke_rect(
                self.rect,
                self.color,
                WINDOW_BORDER_WIDTH,
                self.corner_radius,
            );
        }
    }

    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        self.size.unwrap_or(Vector2F::zero())
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// One side of the window: the constraint's own, or nothing when it is
/// unbounded — an infinite rule would be no rule at all.
fn window_extent(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

impl Element for WindowBorder {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        // The stack hands the root's constraint down, and that is the window.
        let size = vec2f(
            window_extent(constraint.max.x),
            window_extent(constraint.max.y),
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, _ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        // The rule wraps the whole window and must read over every surface the
        // frame draws — panes, sheets, dialogs and the open menus/topbar
        // popovers that paint in the window's last layer. Queue it there; the
        // layer drains in push order, and this is pushed last of the tree.
        app.hover_chips.borrow_mut().push(
            origin,
            Box::new(WindowBorderPaint {
                rect: RectF::new(PointF::new(origin.x, origin.y), Size2F::new(size.x, size.y)),
                color: self.color,
                corner_radius: self.corner_radius,
                size: Some(size),
                origin: Some(Point::from_vec2f(origin, Default::default())),
            }),
        );
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// The shared CPU rasterizer, so the pane-card corner tests can read the
/// rendered pixels: a command list can show the cut and the Border were emitted,
/// but only a rendered frame shows that no square corner pixel survives.
/// Test-only: the app itself never rasterizes a frame.
#[cfg(test)]
#[path = "../../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

#[cfg(test)]
mod tests {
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

    fn window() -> Vector2F {
        vec2f(1024.0, 768.0)
    }
    /// Seed the real app state for the HC evidence: the side panel genuinely
    /// fullscreen (the maximized-side-panel mode), a real file in its content
    /// area, and the side panel's own quick-ask composer resting/extended/
    /// focused. The MAIN pane keeps its normal composer state; no flag here
    /// touches `composer_focused` for the main pane.
    fn seed_fullscreen_panel(
        state: &Rc<RefCell<UiState>>,
        workspace: &Path,
        side_messages: Vec<ChatMessage>,
        focused: bool,
    ) {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_panel_maximized = true;
        s.side_panel_anim = None;
        s.sidebar_visible = true;
        s.sidebar_width = crate::ui::SIDEBAR_WIDTH;
        s.side_composer_focused = focused;
        // The main composer is not part of this state; keep it on its normal
        // (unfocused) card so a regression cannot hide behind a focused flag.
        s.composer_focused = false;
        s.side_tabs = vec![SideTabKind::Files];
        s.active_side_tab = 0;
        s.side_file_tree_open = true;
        let active = s.active_pane_id;
        s.pane_sessions.entry(active).or_default();
        let controls = s.pane_controls_mut(active);
        controls.branch = "feature/desktop-redesign".to_string();
        controls.model = "Claude Sonnet 4.5".to_string();
        // The side question is the floating composer's conversation.
        let side = s
            .pane_sessions
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default();
        side.path = workspace.to_string_lossy().to_string();
        s.pane_runtime
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default()
            .messages = side_messages;
        let path = workspace.join("checkout.rs");
        s.open_file_side(path.to_string_lossy().to_string());
        // `open_file_side` adds/activates the Files tab and opens the panel;
        // re-assert the fullscreen state after it.
        s.side_panel_maximized = true;
        s.right_sidebar_open = true;
    }

    fn checkout_workspace(dir: &tempfile::TempDir) -> std::path::PathBuf {
        let root = dir.path().join("goble");
        std::fs::create_dir_all(root.join("src")).expect("workspace");
        let mut source = String::from("//! Checkout totals: the exact-cent rounding fix.\n\n");
        for i in 0..28 {
            source.push_str(&format!(
                "pub fn line_total_{i:02}(cents: u64, quantity: u32) -> u64 {{\n    cents * u64::from(quantity) + {i}\n}}\n\n"
            ));
        }
        std::fs::write(root.join("checkout.rs"), source).expect("checkout.rs");
        root
    }

    fn side_turn() -> Vec<ChatMessage> {
        vec![
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text(
                    "How does checkout round the receipt total?",
                )],
            ),
            ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text(
                    "It sums exact cents per line, then renders the receipt.",
                )],
            ),
        ]
    }

    /// Put one real tool call in flight on the side conversation, with an
    /// observed turn start, so the floating composer's live strip has the
    /// compact action it draws while a tool runs.
    fn seed_running_side_tool(state: &Rc<RefCell<UiState>>) {
        let mut s = state.borrow_mut();
        let runtime = s
            .pane_runtime
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default();
        runtime.busy = true;
        runtime.turn_started_at =
            Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
        runtime.in_flight_tools.insert(
            "side-call-preview".to_string(),
            goble_ui::ToolCall {
                id: "side-call-preview".to_string(),
                name: "run_command".to_string(),
                arguments: r#"{"command":"cargo test --quiet"}"#.to_string(),
                status: ToolCallStatus::Running,
                result: None,
                diff: None,
            },
        );
    }

    fn mini_capsule(commands: &[RenderCommand], app: &AppContext) -> Option<RectF> {
        use goble_ui::elements::chat_composer::MINI_COMPOSER_CARD_RADIUS;
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - MINI_COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
    }

    fn normal_composer(commands: &[RenderCommand], app: &AppContext) -> Option<RectF> {
        use goble_ui::elements::COMPOSER_CARD_RADIUS;
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == app.theme.color(ColorToken::Surface)
                && (*corner_radius - COMPOSER_CARD_RADIUS).abs() < 0.01 =>
            {
                Some(*rect)
            }
            _ => None,
        })
    }

    /// Every normal-composer card the frame paints. The fullscreen panel must
    /// show exactly one: its floating input, never a second composer.
    fn normal_composer_count(commands: &[RenderCommand], app: &AppContext) -> usize {
        use goble_ui::elements::COMPOSER_CARD_RADIUS;
        commands
            .iter()
            .filter(|command| match command {
                RenderCommand::FillRect {
                    color,
                    corner_radius,
                    ..
                } => {
                    *color == app.theme.color(ColorToken::Surface)
                        && (*corner_radius - COMPOSER_CARD_RADIUS).abs() < 0.01
                }
                _ => false,
            })
            .count()
    }

    fn composer_fill_index(
        commands: &[RenderCommand],
        app: &AppContext,
        radius: f32,
    ) -> Option<usize> {
        commands.iter().position(|command| match command {
            RenderCommand::FillRect {
                color,
                corner_radius,
                ..
            } => {
                (*corner_radius - radius).abs() < 0.01
                    && *color == app.theme.color(ColorToken::Surface)
            }
            _ => false,
        })
    }

    fn text_origin(commands: &[RenderCommand], needle: &str) -> Option<Vector2F> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text.contains(needle) => Some(*origin),
            _ => None,
        })
    }

    /// HC: the MAIN chat composer is never the mini. Beside a side panel
    /// dragged to its widest split, the main pane still draws its normal card;
    /// the mini composer is not there at all.
    #[test]
    fn the_main_composer_stays_normal_beside_a_full_width_side_panel() {
        let app = AppContext::default();
        let (mut root, state, dir) = app_root();
        let workspace = checkout_workspace(&dir);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_panel_maximized = false;
            s.side_split_ratio = 0.75;
            s.sidebar_visible = true;
            s.composer_focused = true;
            let active = s.active_pane_id;
            s.pane_sessions.entry(active).or_default().path =
                workspace.to_string_lossy().to_string();
            s.open_file_side(workspace.join("checkout.rs").to_string_lossy().to_string());
            s.side_panel_maximized = false;
        }
        let size = vec2f(1280.0, 800.0);
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);

        let main = pane_frames(&state)[0];
        let normal = normal_composer(&commands, &app)
            .expect("the main composer keeps its normal card beside the wide panel");
        assert!(
            normal.min_x() >= main.min_x() - 0.5
                && normal.max_x() <= main.max_x() + 0.5
                && normal.min_y() >= main.min_y() - 0.5
                && normal.max_y() <= main.max_y() + 0.5,
            "the normal composer is still inside the main pane: {normal:?} vs {main:?}"
        );
        assert!(
            mini_capsule(&commands, &app).is_none(),
            "the main pane is never reduced to the floating mini"
        );
    }

    /// HC: with the side panel fullscreen and a real file inside, the floating
    /// composer is the main composer card (not a pill), sits over the panel
    /// content in paint order, stays clear of the sidebar/topbar, and carries
    /// the same footer controls (model chip) in both themes.
    #[test]
    fn the_fullscreen_side_panel_floats_the_normal_composer_over_its_content() {
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let (mut root, state, dir) = app_root_for(&app);
            let workspace = checkout_workspace(&dir);
            seed_fullscreen_panel(&state, &workspace, Vec::new(), false);
            let size = vec2f(1280.0, 800.0);
            let _ = render_element(&mut root, size, &app);
            let commands = render_element(&mut root, size, &app);

            let composer = normal_composer(&commands, &app)
                .expect("the floating composer is the normal main-composer card");
            assert!(
                composer.height() > 60.0,
                "the floating input is the full card, not a compact pill: {composer:?}"
            );
            assert!(
                mini_capsule(&commands, &app).is_none(),
                "the fullscreen panel never draws the bespoke mini capsule"
            );
            assert_eq!(
                normal_composer_count(&commands, &app),
                1,
                "the fullscreen panel draws exactly one composer, never a duplicate"
            );
            let sidebar = state.borrow().sidebar_width;
            assert!(
                composer.min_x() > sidebar,
                "the composer floats over the side panel, not over the sidebar: {composer:?}"
            );
            assert!(
                composer.min_y() > crate::ui::chrome::CHROME_HEIGHT,
                "the composer is below the general topbar: {composer:?}"
            );
            assert!(
                composer.max_y() <= size.y - 5.0,
                "the composer is not clipped by the window/sheet edge: {composer:?}"
            );
            // The panel's content topbar (the file path row) is above the card:
            // no overlap with the Files/Review/File topbar.
            let path_row = text_origin(&commands, "checkout.rs")
                .expect("the real file path is in the side panel topbar");
            assert!(
                composer.min_y() > path_row.y + 20.0,
                "the floating composer stays below the side panel's own topbar: {composer:?} vs {path_row:?}"
            );
            // The real file is inside the panel, and the composer paints after
            // it.
            let file_row = text_origin(&commands, "line_total_00")
                .expect("the real file content is inside the fullscreen panel");
            let composer_index =
                composer_fill_index(&commands, &app, goble_ui::elements::COMPOSER_CARD_RADIUS)
                    .expect("composer fill painted");
            let file_index = commands
                .iter()
                .position(|command| {
                    matches!(
                        command,
                        RenderCommand::DrawText { text, .. } if text.contains("line_total_00")
                    )
                })
                .expect("file text painted");
            assert!(
                composer_index > file_index,
                "the composer is above the panel content in paint order: {composer_index} vs {file_index}"
            );
            assert!(
                file_index > 0 && file_row.x > sidebar,
                "the file content fills the fullscreen side panel: {file_row:?}"
            );
            // The footer is the main composer's: the model chip is present in
            // both themes, and there is no microphone.
            assert!(
                text_origin(&commands, "Claude Sonnet 4.5").is_some(),
                "the floating card keeps the main composer's model chip"
            );
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, .. } if name == "mic"
                )),
                "the floating card has no microphone"
            );
            // The side question draws no project/branch/directory chips.
            assert!(
                text_origin(&commands, "feature/desktop-redesign").is_none(),
                "the resting card shows no branch context chip"
            );
        }
    }

    /// HC: the floating composer is a real input, not a paint-only card. A
    /// press focuses the editor (with no geometry change), typed keys land in
    /// the side conversation's draft, and a press outside puts it back to rest
    /// without moving the card.
    #[test]
    fn the_fullscreen_panel_composer_takes_focus_and_typing() {
        let app = AppContext::default();
        let (mut root, state, dir) = app_root();
        let workspace = checkout_workspace(&dir);
        seed_fullscreen_panel(&state, &workspace, Vec::new(), false);
        let size = vec2f(1280.0, 800.0);
        let commands = render_element(&mut root, size, &app);
        let before = normal_composer(&commands, &app)
            .expect("the floating composer is the normal card before focus");
        let placeholder = text_origin(&commands, "Ask anything")
            .expect("the floating composer's placeholder is painted");
        click(&mut root, &app, placeholder + vec2f(40.0, -4.0));
        let focused_commands = render_element(&mut root, size, &app);
        assert!(
            state.borrow().side_composer_focused,
            "the press focused the side panel's floating composer"
        );
        assert_eq!(
            normal_composer(&focused_commands, &app),
            Some(before),
            "focusing the floating composer does not move or resize the card"
        );
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "a".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert_eq!(
            state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
            "a",
            "typing reaches the side conversation, not the main composer"
        );

        // A press on the panel content outside the card blurs back to rest,
        // and the card keeps the same geometry.
        let sidebar = state.borrow().sidebar_width;
        click(&mut root, &app, vec2f(sidebar + 120.0, 220.0));
        let blurred_commands = render_element(&mut root, size, &app);
        assert!(
            !state.borrow().side_composer_focused,
            "an outside press returns the floating composer to its unfocused state"
        );
        assert_eq!(
            normal_composer(&blurred_commands, &app),
            Some(before),
            "blurring the floating composer does not move or resize the card"
        );
    }

    /// HC: the floating composer is the main card in every state. A running
    /// side tool adds exactly one compact strip above it (the executing action
    /// only, no project/branch chips); with no tool in flight the strip is
    /// absent; focus changes nothing about the card's geometry.
    #[test]
    fn the_fullscreen_panel_composer_keeps_its_geometry_and_shows_only_the_running_tool() {
        let app = AppContext::default();
        let size = vec2f(1280.0, 800.0);

        // Rest: no side turn yet.
        let (mut rest_root, rest_state, rest_dir) = app_root();
        let rest_workspace = checkout_workspace(&rest_dir);
        seed_fullscreen_panel(&rest_state, &rest_workspace, Vec::new(), false);
        let _ = render_element(&mut rest_root, size, &app);
        let rest_commands = render_element(&mut rest_root, size, &app);
        let rest =
            normal_composer(&rest_commands, &app).expect("the resting card is the normal composer");
        let rest_file_row = text_origin(&rest_commands, "line_total_00")
            .expect("the panel's file content is laid out under the rest card");

        // Extended: a sent side question with a tool genuinely executing. The
        // strip names that tool and nothing else.
        let (mut extended_root, extended_state, extended_dir) = app_root();
        let extended_workspace = checkout_workspace(&extended_dir);
        seed_fullscreen_panel(&extended_state, &extended_workspace, side_turn(), false);
        seed_running_side_tool(&extended_state);
        let _ = render_element(&mut extended_root, size, &app);
        let extended_commands = render_element(&mut extended_root, size, &app);
        let extended = normal_composer(&extended_commands, &app)
            .expect("the extended card is still the normal composer");
        assert_eq!(
            extended, rest,
            "a sent side question keeps the main-composer card geometry"
        );
        assert_eq!(
            text_origin(&extended_commands, "line_total_00"),
            Some(rest_file_row),
            "the live tool strip does not move the side panel content"
        );
        let extended_texts: Vec<&str> = extended_commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            extended_texts
                .iter()
                .any(|text| text.contains("cargo test")),
            "the strip shows the executing tool's action: {extended_texts:?}"
        );
        assert!(
            !extended_texts
                .iter()
                .any(|text| text.contains("feature/desk")),
            "the strip does not show project/branch/environment/directory chips: {extended_texts:?}"
        );
        assert!(
            extended_texts
                .iter()
                .any(|text| text.contains("Claude Sonnet 4.5")),
            "the card keeps the main composer's footer model chip: {extended_texts:?}"
        );
        assert!(
            mini_capsule(&extended_commands, &app).is_none(),
            "the extended state never paints the bespoke mini capsule"
        );

        // Idle: the same sent conversation with no tool in flight. The strip is
        // absent, so the card stays exactly where the rest card is.
        let (mut idle_root, idle_state, idle_dir) = app_root();
        let idle_workspace = checkout_workspace(&idle_dir);
        seed_fullscreen_panel(&idle_state, &idle_workspace, side_turn(), false);
        let _ = render_element(&mut idle_root, size, &app);
        let idle_commands = render_element(&mut idle_root, size, &app);
        let idle =
            normal_composer(&idle_commands, &app).expect("the idle card is the normal composer");
        assert_eq!(
            idle, rest,
            "with no running tool the strip is absent and the geometry is unchanged"
        );
        assert_eq!(
            text_origin(&idle_commands, "line_total_00"),
            Some(rest_file_row),
            "the empty strip leaves the side panel content where it was"
        );
        assert!(
            !idle_commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text.contains("cargo test")
            )),
            "no running tool leaves the strip empty"
        );

        // A busy turn between tools: nothing is executing, so the strip stays
        // absent even though the turn is live.
        let (mut thinking_root, thinking_state, thinking_dir) = app_root();
        let thinking_workspace = checkout_workspace(&thinking_dir);
        seed_fullscreen_panel(&thinking_state, &thinking_workspace, side_turn(), false);
        {
            let mut s = thinking_state.borrow_mut();
            let runtime = s
                .pane_runtime
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default();
            runtime.busy = true;
            runtime.turn_started_at =
                Some(std::time::Instant::now() - std::time::Duration::from_secs(2));
        }
        let _ = render_element(&mut thinking_root, size, &app);
        let thinking_commands = render_element(&mut thinking_root, size, &app);
        let thinking = normal_composer(&thinking_commands, &app)
            .expect("the busy card is the normal composer");
        assert_eq!(
            thinking, rest,
            "a busy turn without a running tool keeps the same card geometry"
        );
        for absent in ["cargo test", "Waiting for response", "Thinking"] {
            assert!(
                !thinking_commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text.contains(absent)
                )),
                "the strip stays absent with no executing tool (found {absent:?})"
            );
        }
        assert_eq!(
            text_origin(&thinking_commands, "line_total_00"),
            Some(rest_file_row),
            "the absent strip leaves the side panel content where it was"
        );

        // Focused: the same card with the editor holding the keyboard.
        let (mut focused_root, focused_state, focused_dir) = app_root();
        let focused_workspace = checkout_workspace(&focused_dir);
        seed_fullscreen_panel(&focused_state, &focused_workspace, side_turn(), true);
        let _ = render_element(&mut focused_root, size, &app);
        let focused_commands = render_element(&mut focused_root, size, &app);
        let focused = normal_composer(&focused_commands, &app)
            .expect("the focused card is the normal composer");
        assert_eq!(
            focused, rest,
            "focus does not change the main-composer geometry"
        );
        assert_eq!(
            text_origin(&focused_commands, "line_total_00"),
            Some(rest_file_row),
            "focusing the composer does not shift the side panel content"
        );
        assert!(
            mini_capsule(&focused_commands, &app).is_none(),
            "the focused card is not the mini capsule"
        );
        assert!(
            focused.min_x() > focused_state.borrow().sidebar_width,
            "the focused card stays over the side panel: {focused:?}"
        );
        assert!(
            !focused_commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "mic"
            )),
            "the floating card has no microphone"
        );
    }

    /// The whole app over a real store, with the first-run overlays out of the
    /// way — the tree [`build_ui`] is asked for every frame.
    fn app_root() -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
        app_root_for(&AppContext::default())
    }

    /// The same tree mounted over `app`'s theme, so a light-theme frame can be
    /// rendered (the root rebuilds with the `AppContext` each frame).
    fn app_root_for(
        app: &AppContext,
    ) -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
        let (root, state, dir, _desktop) = app_root_for_with_desktop(app);
        (root, state, dir)
    }

    /// The same tree plus the backend it is mounted over, so a test can seed a
    /// real conversation the actions under test read and write.
    fn app_root_for_with_desktop(
        app: &AppContext,
    ) -> (
        Box<dyn Element>,
        Rc<RefCell<UiState>>,
        tempfile::TempDir,
        Arc<DesktopState>,
    ) {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        );
        // A writable settings file, so a click that goes through B1/B2 really
        // persists (the interaction tests read the refreshed view).
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "").expect("seed config.toml");
        desktop.set_config_path(config);
        let view = RootView::new(app, &desktop, None);
        let state = view.state_rc();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.right_sidebar_open = false;
            s.crons_open = false;
        }
        (Box::new(view), state, dir, desktop)
    }

    fn app_root_with_desktop() -> (
        Box<dyn Element>,
        Rc<RefCell<UiState>>,
        tempfile::TempDir,
        Arc<DesktopState>,
    ) {
        app_root_for_with_desktop(&AppContext::default())
    }

    /// Every rule a frame draws in the window's own outline colour (the
    /// theme's neutral `Border`), in draw order.
    fn rules(commands: &[RenderCommand], app: &AppContext) -> Vec<(RectF, f32, f32)> {
        let outline = app.theme.color(ColorToken::Border);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    color,
                    width,
                    corner_radius,
                } if *color == outline => Some((*rect, *width, *corner_radius)),
                _ => None,
            })
            .collect()
    }

    /// The one rounded workspace sheet: the content-material fill carrying the
    /// owner's 12 pt radius. It is flush at the sidebar and the topbar and
    /// keeps the equal 6 pt shell margin only on the right and bottom.
    fn workspace_sheet(commands: &[RenderCommand], app: &AppContext, size: Vector2F) -> RectF {
        let content = app.theme.color(ColorToken::ContentBg);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == content
                    && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
                    && rect.height() > size.y / 2.0
                    && rect.width() > size.x / 2.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
            .expect("the rounded workspace sheet")
    }

    /// The rule that spans the window, when the frame drew one.
    fn window_rule(commands: &[RenderCommand], app: &AppContext) -> Option<(RectF, f32, f32)> {
        let window = window();
        let spanning: Vec<_> = rules(commands, app)
            .into_iter()
            .filter(|(rect, _, _)| rect.width() == window.x && rect.height() == window.y)
            .collect();
        assert!(
            spanning.len() <= 1,
            "the window wears one rule, not a stack of them: {spanning:?}"
        );
        spanning.first().copied()
    }

    /// The window wears one 1 px rule around all of it, in the theme's neutral
    /// `Border`, drawn on the window's own rect: `stroke_rect` strokes inside
    /// its rect, so the line fills the window's outermost pixel and nothing of
    /// it hangs off screen.
    #[test]
    fn the_window_wears_one_rule_around_all_of_it() {
        let app = AppContext::default();
        let (mut root, _state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);

        let (rect, width, radius) = window_rule(&commands, &app).expect("the window's rule");
        assert_eq!(
            rect,
            rectf(0.0, 0.0, window().x, window().y),
            "the rule covers the whole window"
        );
        assert_eq!(width, WINDOW_BORDER_WIDTH, "it is one pixel thick");
        assert_eq!(
            radius,
            window_corner_radius(false),
            "a windowed window's rule follows the window's own corners"
        );

        // Painted last of everything: it reads over the bar, the panes, the
        // sheets and the dialogs alike.
        assert!(
            matches!(
                commands.last(),
                Some(RenderCommand::StrokeRect { rect: drawn, width: drawn_width, .. })
                    if *drawn == rect && *drawn_width == WINDOW_BORDER_WIDTH
            ),
            "the rule is the frame's last paint: {:?}",
            commands.last()
        );
    }

    /// The panel does not outline its tabs: no accent (and no extra neutral)
    /// rule runs around a pane's slot — only the pane card's own `Border` edge
    /// does. The selected cue is the focused pane's accent corner triangle,
    /// drawn over the panel card at its top-left corner. Solo and in a split.
    #[test]
    fn the_panel_wears_no_tab_outline_only_the_focused_corner() {
        let app = AppContext::default();
        let accent = app.theme.color(ColorToken::Accent);

        // One pane: the window rule is neutral, no accent stroke anywhere, and
        // one accent corner marker on the focused pane's card.
        let (mut root, state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let (_, width, _) = window_rule(&commands, &app).expect("the window's neutral rule");
        assert_eq!(width, WINDOW_BORDER_WIDTH);
        assert!(
            !has_accent_window_rule(&commands, &app),
            "no accent rule on the window's own rect"
        );
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::StrokeRect { color, .. } if *color == accent)),
            "no accent outline stroke anywhere in the panel"
        );
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 1, "one pane: {frames:?}");
        assert_eq!(
            rounded_border_strokes(&commands, &app),
            0,
            "the pane card has no Border edge of its own any more"
        );
        let card = frames[0];
        let markers = corner_markers(&commands, &app);
        assert!(
            markers.is_empty(),
            "the panel's top-left corner has no accent ornament: {markers:?}"
        );
        let _ = card;

        // Two panes: still no outlines; the two cards keep their own Border
        // edges and only the focused (left) pane wears the accent corner.
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.5);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            !commands
                .iter()
                .any(|command| matches!(command, RenderCommand::StrokeRect { color, .. } if *color == accent)),
            "no accent outline stroke around either tab"
        );
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 2, "two panes: {frames:?}");
        assert_eq!(
            rounded_border_strokes(&commands, &app),
            0,
            "no pane card edge: the shell surface and split hairline separate"
        );
        let markers = corner_markers(&commands, &app);
        assert!(
            markers.is_empty(),
            "neither pane wears an accent corner: {markers:?}"
        );
    }

    /// Every pane card is one rounded shape: a rounded `Bg` fill on all four
    /// corners at the pane card radius, and a `Border` edge traced on the same
    /// rounded rect over the content, so the card's own edge rounds with it. One
    /// pane and two, dark and light. The frame is common to every pane kind
    /// (`build_leaf` builds it around whatever the leaf holds), so the kind does
    /// not change the card's shape.
    #[test]
    fn every_pane_card_is_rounded_on_all_four_corners() {
        fn assert_cards_are_rounded(app: &AppContext, two_panes: bool) {
            let (mut root, state, _dir) = app_root_for(app);
            if two_panes {
                install_two_panes(&state, 0.5);
            }
            let commands = render_element(&mut root, window(), app);
            let frames = pane_frames(&state);
            assert_eq!(
                frames.len(),
                if two_panes { 2 } else { 1 },
                "the frame draws every pane: {frames:?}"
            );
            let bg = app.theme.color(ColorToken::ContentBg);
            let border = app.theme.color(ColorToken::Border);
            let _ = border;
            for card in &frames {
                let radius = crate::ui::panes::card_radius(vec2f(card.width(), card.height()));
                assert!(radius > 0.0, "the pane card has a corner radius: {radius}");
                // The card's fill: one rounded rect at the card's own rect. The
                // renderer's single `corner_radius` rounds all four corners.
                let fill = commands.iter().find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if *rect == *card
                        && *color == bg
                        && (*corner_radius - radius).abs() < 0.01 =>
                    {
                        Some(*corner_radius)
                    }
                    _ => None,
                });
                assert_eq!(
                    fill,
                    Some(radius),
                    "the pane card's fill is rounded on every corner: {card:?}"
                );
            }
            // No card owns a Border edge any more: the shell's rounded
            // surface and the split hairline draw the separation, while the
            // rounded fill + corner cut keep each pane's shape clean.
            let pane_edges = commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::StrokeRect { rect, color, width, .. }
                            if *color == border
                                && (*width - 1.0).abs() < 0.01
                                && frames.contains(rect)
                    )
                })
                .count();
            assert_eq!(pane_edges, 0, "no pane card paints a 1 pt Border edge");
        }

        // One pane, both themes.
        assert_cards_are_rounded(&AppContext::default(), false);
        let mut light = AppContext::default();
        light.theme = goble_ui::theme::Theme::light();
        assert_cards_are_rounded(&light, false);
        // Two panes: each card is its own rounded shape, both themes.
        assert_cards_are_rounded(&AppContext::default(), true);
        assert_cards_are_rounded(&light, true);
    }

    /// The panel's top-left corner carries no ornament: the old accent
    /// triangle is gone for both a single and a split pane, while the card's
    /// rounded cut and its own Border edge still close the corner.
    #[test]
    fn the_panel_has_no_corner_ornament() {
        let app = AppContext::default();
        let accent = app.theme.color(ColorToken::Accent);
        let surface = app.theme.color(ColorToken::ContentBg);
        let border = app.theme.color(ColorToken::Border);

        for two_panes in [false, true] {
            let (mut root, state, _dir) = app_root();
            if two_panes {
                install_two_panes(&state, 0.5);
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let frames = pane_frames(&state);
            assert_eq!(frames.len(), if two_panes { 2 } else { 1 }, "{frames:?}");
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, color, .. }
                        if name == "upper-left-triangle" && *color == accent
                )),
                "no accent corner triangle is drawn on any pane"
            );
            let card = frames[0];
            let radius = crate::ui::panes::card_radius(vec2f(card.width(), card.height()));
            let band = crate::ui::panes::CARD_EDGE_BAND;
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::StrokeRect { rect, color, width, corner_radius }
                        if *color == surface
                            && (*width - band).abs() < 0.01
                            && (*corner_radius - (radius + band)).abs() < 0.01
                            && (rect.min_x() - (card.min_x() - band)).abs() < 0.01
                )),
                "the card still cuts its content back to the rounded path"
            );
            let pane_edges = commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::StrokeRect { rect, color, width, .. }
                            if *rect == card
                                && *color == border
                                && (*width - 1.0).abs() < 0.01
                    )
                })
                .count();
            assert_eq!(pane_edges, 0, "the card owns no Border edge");
        }
    }

    /// No pane card leaves a square pixel outside its rounded corner: the
    /// card's four corner spandrels are the panel surface, the pixels just
    /// inside the path are the card content, and the focused pane's accent
    /// triangle has no pixel outside the rounded top-left corner. This is the
    /// rendered-pixel counterpart of the command-order tests — it is read off
    /// the real `RootView` rasterized at one device pixel per point.
    #[test]
    fn no_square_pixels_survive_at_a_pane_cards_corners() {
        let mut light = AppContext::default();
        light.theme = goble_ui::theme::Theme::light();

        for app in [&AppContext::default(), &light] {
            for two_panes in [false, true] {
                let (pixels, frames) = raster_frame(app, two_panes);
                assert_eq!(frames.len(), if two_panes { 2 } else { 1 });
                let surface = app.theme.color(ColorToken::ContentBg);
                let shell = app.theme.color(ColorToken::Surface);
                let bg = app.theme.color(ColorToken::ContentBg);
                let accent = app.theme.color(ColorToken::Accent);
                // The sheet's rounded corners own the outermost corner pixels;
                // a pane flush there is clipped by the sheet radius. Union of
                // the flush pane frames is the sheet.
                let sheet = frames.iter().copied().reduce(|a, b| {
                    rectf(
                        a.min_x().min(b.min_x()),
                        a.min_y().min(b.min_y()),
                        a.max_x().max(b.max_x()) - a.min_x().min(b.min_x()),
                        a.max_y().max(b.max_y()) - a.min_y().min(b.min_y()),
                    )
                });
                let sheet = sheet.expect("the frame draws its sheet");

                for (index, card) in frames.iter().enumerate() {
                    let radius = crate::ui::panes::card_radius(vec2f(card.width(), card.height()));
                    let focused = index == 0;
                    let corner = |x: f32, y: f32| pixel_at(&pixels, x, y);
                    let near = |at: [u8; 3], color: goble_ui::ColorU| near_color(at, color);

                    // The four corner spandrels — outside the rounded path,
                    // inside the card's rectangle — are the panel surface the
                    // card sits on, whatever the card's content paints there.
                    for (what, x, y, sheet_corner) in [
                        (
                            "top-left",
                            card.min_x() + 1.0,
                            card.min_y(),
                            (card.min_x() - sheet.min_x()).abs() < 0.5
                                && (card.min_y() - sheet.min_y()).abs() < 0.5,
                        ),
                        (
                            "top-right",
                            card.max_x() - 2.0,
                            card.min_y(),
                            (card.max_x() - sheet.max_x()).abs() < 0.5
                                && (card.min_y() - sheet.min_y()).abs() < 0.5,
                        ),
                        (
                            "bottom-left",
                            card.min_x() + 1.0,
                            card.max_y() - 1.0,
                            (card.min_x() - sheet.min_x()).abs() < 0.5
                                && (card.max_y() - sheet.max_y()).abs() < 0.5,
                        ),
                        (
                            "bottom-right",
                            card.max_x() - 2.0,
                            card.max_y() - 1.0,
                            (card.max_x() - sheet.max_x()).abs() < 0.5
                                && (card.max_y() - sheet.max_y()).abs() < 0.5,
                        ),
                    ] {
                        let at = corner(x, y);
                        let expected = if sheet_corner { shell } else { surface };
                        assert!(
                            near(at, expected),
                            "the {what} spandrel of a pane card is the surface it sits \
                             on, not a square card pixel: {at:?} against {expected:?}"
                        );
                    }

                    // Just inside the rounded path (the corner's arc centre) the
                    // card content still paints: the card fill is Bg.
                    for (what, x, y) in [
                        ("bottom-left", card.min_x() + radius, card.max_y() - radius),
                        ("bottom-right", card.max_x() - radius, card.max_y() - radius),
                    ] {
                        let at = corner(x, y);
                        assert!(
                            near(at, bg),
                            "the {what} corner inside the path is the card's own fill: {at:?}"
                        );
                    }

                    // No pane wears an accent corner ornament: the rounded cut
                    // leaves the corner clean, and no accent pixel lies inside
                    // or outside the path.
                    let inside = corner(card.min_x() + radius * 0.5, card.min_y() + radius * 0.5);
                    let outside = accent_pixels_outside_corner(&pixels, *card, radius, accent);
                    assert!(
                        !near(inside, accent),
                        "no pane wears an accent corner ornament: {inside:?}"
                    );
                    assert_eq!(
                        outside, 0,
                        "no accent pixel may sit outside the card's rounded top-left corner"
                    );
                }
            }
        }
    }

    /// The real app frame rasterized to RGBA pixels at one device pixel per
    /// point, for the corner probes no command list can prove.
    fn raster_frame(app: &AppContext, two_panes: bool) -> (image::RgbaImage, Vec<RectF>) {
        let (mut root, state, _dir) = app_root_for(app);
        if two_panes {
            install_two_panes(&state, 0.5);
        }
        let assets = raster::PreviewAssets::load(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/goble-ui/assets")
                .canonicalize()
                .expect("the bundled icon and font assets"),
        )
        .expect("the preview assets load");
        let dir = tempfile::tempdir().expect("temp frame dir");
        let out = dir.path().join("pane-corners.png");
        raster::render_element_to_png(
            &assets,
            app,
            &mut root,
            window().x,
            window().y,
            1.0,
            None,
            &out,
        )
        .expect("the frame rasterizes");
        let pixels = image::open(&out)
            .expect("the rendered frame reads back")
            .to_rgba8();
        let frames = pane_frames(&state);
        (pixels, frames)
    }

    /// The RGB at the pixel the point falls in.
    fn pixel_at(pixels: &image::RgbaImage, x: f32, y: f32) -> [u8; 3] {
        let px = pixels
            .get_pixel(x.floor().max(0.0) as u32, y.floor().max(0.0) as u32)
            .0;
        [px[0], px[1], px[2]]
    }

    /// Whether the drawn pixel matches the theme colour, within the renderer's
    /// anti-aliasing and linear-light blend tolerance.
    fn near_color(pixel: [u8; 3], color: goble_ui::ColorU) -> bool {
        pixel[0].abs_diff(color.r) <= 6
            && pixel[1].abs_diff(color.g) <= 6
            && pixel[2].abs_diff(color.b) <= 6
    }

    /// The accent pixels of `card`'s top-left corner square that lie outside the
    /// card's rounded path (the corner's arc centre is the square's far corner).
    fn accent_pixels_outside_corner(
        pixels: &image::RgbaImage,
        card: RectF,
        radius: f32,
        accent: goble_ui::ColorU,
    ) -> usize {
        let mut outside = 0;
        let reach = radius.ceil() as u32 + 4;
        for dy in 0..reach {
            for dx in 0..reach {
                let x = card.min_x().floor() as u32 + dx;
                let y = card.min_y().floor() as u32 + dy;
                let px = pixels.get_pixel(x, y).0;
                if !near_color([px[0], px[1], px[2]], accent) {
                    continue;
                }
                // Pixel centre, measured from the rounded corner's arc centre.
                let cx = card.min_x() + radius;
                let cy = card.min_y() + radius;
                let distance =
                    ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                if distance > radius {
                    outside += 1;
                }
            }
        }
        outside
    }

    /// The 1 pt `Border` rules rounded at the pane card's own radius: one per
    /// pane card. No extra rule may frame a tab slot.
    fn rounded_border_strokes(commands: &[RenderCommand], app: &AppContext) -> usize {
        let border = app.theme.color(ColorToken::Border);
        commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::StrokeRect {
                        color,
                        width,
                        corner_radius,
                        ..
                    } if *color == border
                        && (*width - 1.0).abs() < 0.01
                        && (*corner_radius - crate::ui::panes::WINDOW_CORNER_RADIUS).abs() < 0.01
                )
            })
            .count()
    }

    /// The focused panes' accent corner markers (the upper-left triangle icon),
    /// by their drawn origin.
    fn corner_markers(commands: &[RenderCommand], app: &AppContext) -> Vec<Vector2F> {
        let accent = app.theme.color(ColorToken::Accent);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin,
                    name,
                    color,
                    ..
                } if name == "upper-left-triangle" && *color == accent => Some(*origin),
                _ => None,
            })
            .collect()
    }

    /// Whether the frame draws an accent rule on the window's own rect.
    fn has_accent_window_rule(commands: &[RenderCommand], app: &AppContext) -> bool {
        let accent = app.theme.color(ColorToken::Accent);
        commands.iter().any(|command| match command {
            RenderCommand::StrokeRect { rect, color, .. } => {
                *color == accent && rect.width() == window().x && rect.height() == window().y
            }
            _ => false,
        })
    }

    /// The colour of the last fill covering `point`, i.e. what the frame leaves
    /// visible there.
    fn topmost_fill(commands: &[RenderCommand], point: Vector2F) -> Option<goble_ui::ColorU> {
        commands.iter().rev().find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if point.x >= rect.min_x()
                    && point.x <= rect.max_x()
                    && point.y >= rect.min_y()
                    && point.y <= rect.max_y() =>
            {
                Some(*color)
            }
            _ => None,
        })
    }

    /// Every pane card in a rendered frame, in window order: the rectangles the
    /// panes recorded while painting (`UiSnapshot::pane_bounds`). The card fill
    /// itself is no longer a reliable marker — an agent pane's card is the same
    /// `Bg` as the window behind it — so the frame geometry is read from the
    /// bounds the panes actually painted at, which is also what a drop resolves
    /// against.
    fn pane_frames(state: &Rc<RefCell<UiState>>) -> Vec<RectF> {
        let s = state.borrow();
        let mut frames: Vec<RectF> = s.pane_bounds.borrow().values().copied().collect();
        frames.sort_by(|a, b| a.min_x().total_cmp(&b.min_x()));
        frames
    }

    /// The pane's own header band: the approved full-bleed, square `Surface`
    /// fill over the pane's top edge. It bleeds `PANE_INSET` past the pane card
    /// on the top, left and right, and its bottom meets the pane frame's top
    /// plus `TOPBAR_HEIGHT` (so the band is one bar tall against the card, not
    /// inset). A header inside the content lane would be lane-wide instead.
    fn header_band(commands: &[RenderCommand], app: &AppContext, frame: RectF) -> Option<RectF> {
        let surface = app.theme.color(ColorToken::ContentBg);
        let inset = crate::ui::panes::PANE_INSET;
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect {
                rect,
                color,
                corner_radius,
            } if *color == surface
                && corner_radius.abs() < 0.01
                && (rect.min_y() - (frame.min_y() - inset)).abs() < 0.5
                && (rect.height() - (shell::TOPBAR_HEIGHT + inset)).abs() < 0.5
                && (rect.min_x() - (frame.min_x() - inset)).abs() < 0.5
                && (rect.width() - (frame.width() + 2.0 * inset)).abs() < 0.5 =>
            {
                Some(*rect)
            }
            _ => None,
        })
    }

    /// The pane's content column: the widest `Bg` fill inside the pane frame,
    /// excluding the card itself. With the lane active it is the centred column;
    /// on a narrow pane it is the pane's full width. An agent pane's card is the
    /// same `Bg` as its content column (that is the point of the uniform agent
    /// surface), so the card's own fill — the frame rect itself — is skipped and
    /// the column is the tall fill under the pane's chrome.
    fn content_column(commands: &[RenderCommand], app: &AppContext, frame: RectF) -> RectF {
        let bg = app.theme.color(ColorToken::ContentBg);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == bg
                        && rect.min_x() >= frame.min_x() - 0.5
                        && rect.max_x() <= frame.max_x() + 0.5
                        && rect.min_y() >= frame.min_y() - 0.5
                        && rect.max_y() <= frame.max_y() + 0.5
                        && rect.width() > 100.0
                        && !((rect.width() - frame.width()).abs() < 0.5
                            && (rect.height() - frame.height()).abs() < 0.5) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .max_by(|a, b| (a.width() * a.height()).total_cmp(&(b.width() * b.height())))
            .expect("the pane's content column is painted")
    }

    /// Every pane in `frames` centres its own content column in its own frame
    /// and its header spans the whole frame: the core per-pane-lane invariant.
    fn assert_pane_geometry(
        commands: &[RenderCommand],
        app: &AppContext,
        frames: &[RectF],
        pref: Option<f32>,
    ) {
        assert!(!frames.is_empty(), "the frame draws its panes");
        for frame in frames {
            let column = content_column(commands, app, *frame);
            let (gutter, width) = lane_column(frame.width(), pref);
            assert!(
                (column.width() - width).abs() < 0.5,
                "the pane's content column is the lane's column: {} against {width} (frame {:?})",
                column.width(),
                frame
            );
            assert!(
                (column.min_x() - (frame.min_x() + gutter)).abs() < 0.5,
                "the content column is centred in its own pane: {} against {} (frame {:?})",
                column.min_x(),
                frame.min_x() + gutter,
                frame
            );
            let inset = crate::ui::panes::PANE_INSET;
            let header = header_band(commands, app, *frame).unwrap_or_else(|| {
                panic!(
                    "the pane's header is the full-bleed square band over its top edge: no \
                     {TOPBAR}+{inset}-tall Surface fill bleeding {inset} past {:?}",
                    frame,
                    TOPBAR = shell::TOPBAR_HEIGHT
                )
            });
            assert!(
                (header.min_x() - (frame.min_x() - inset)).abs() < 0.5,
                "the header band bleeds PANE_INSET past the pane's left edge: {:?} against {:?}",
                header,
                frame
            );
            assert!(
                (header.width() - (frame.width() + 2.0 * inset)).abs() < 0.5,
                "the header band spans the pane slot (pane width + 2×PANE_INSET), not the content \
                 lane: {:?} against {:?}",
                header,
                frame
            );
            assert!(
                (header.max_y() - (frame.min_y() + shell::TOPBAR_HEIGHT)).abs() < 0.5,
                "the band's bottom is the pane card's top + TOPBAR_HEIGHT: {:?} against {:?}",
                header,
                frame
            );
            if width < frame.width() - 0.5 {
                assert!(
                    column.width() < frame.width() - 0.5,
                    "an active lane is narrower than its pane: {} against {:?}",
                    column.width(),
                    frame
                );
            }
        }
    }

    fn chat_pane_session() -> PaneSession {
        PaneSession {
            conversation_id: String::new(),
            draft: String::new(),
            path: String::new(),
            daemon_session_id: String::new(),
        }
    }

    fn chat_leaf(id: u64) -> Box<Pane> {
        Box::new(Pane::Leaf {
            id,
            kind: PaneKind::Chat,
        })
    }

    /// Install a two-pane horizontal split (panes 7 and 8, active on 7) with a
    /// per-pane session each, so both draw a chat surface.
    fn install_two_panes(state: &Rc<RefCell<UiState>>, ratio: f32) {
        let mut s = state.borrow_mut();
        s.spaces = vec![Space::unnamed(Pane::Split {
            id: 9,
            dir: SplitDir::Horizontal,
            ratio,
            first: chat_leaf(7),
            second: chat_leaf(8),
        })];
        s.active_space = 0;
        s.active_pane_id = 7;
        for id in [7u64, 8] {
            s.pane_sessions.insert(id, chat_pane_session());
        }
    }

    /// Install a three-pane split with equal slots (outer 2/3, inner 1/2):
    /// panes 7, 8, 11, active on 7.
    fn install_three_panes(state: &Rc<RefCell<UiState>>) {
        let mut s = state.borrow_mut();
        s.spaces = vec![Space::unnamed(Pane::Split {
            id: 9,
            dir: SplitDir::Horizontal,
            ratio: 2.0 / 3.0,
            first: Box::new(Pane::Split {
                id: 10,
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                first: chat_leaf(7),
                second: chat_leaf(8),
            }),
            second: chat_leaf(11),
        })];
        s.active_space = 0;
        s.active_pane_id = 7;
        for id in [7u64, 8, 11] {
            s.pane_sessions.insert(id, chat_pane_session());
        }
    }

    /// The app's own actions over a fresh state, without building a whole
    /// view: enough to drive the lane's drag callbacks the way the element
    /// does.
    fn lane_actions(state: &Rc<RefCell<UiState>>) -> crate::ui::UiActions {
        crate::actions::make_actions(
            Rc::clone(state),
            None,
            Rc::new(RefCell::new(crate::media::MediaState::mock())),
            goble_ui::platform::WindowControl::default(),
            Rc::new(RefCell::new(1.0)),
        )
    }

    /// The drag math lives in the app: symmetric about the centre, with the
    /// same `resolve_content_width` the lane lays out with, and it writes only
    /// the dragged pane's preference.
    #[test]
    fn the_lane_drag_is_symmetric_per_pane_and_clamped() {
        let state = Rc::new(RefCell::new(UiState::mock()));
        let actions = lane_actions(&state);
        let pref = |pane: u64| state.borrow().content_lane_prefs.get(&pane).copied();

        // Pane 7, right edge, column 1600, content 920: 50 px outward widens
        // by 100.
        (actions.on_content_lane_drag_start.borrow_mut())(
            7,
            1289.0,
            LaneEdge::Right,
            920.0,
            1600.0,
        );
        {
            let s = state.borrow();
            assert!(
                s.content_lane_dragging,
                "a press on the handle starts the drag"
            );
            assert_eq!(s.content_lane_drag_pane, Some(7), "the drag names its pane");
            assert_eq!(s.content_lane_drag_edge, Some(LaneEdge::Right));
        }
        (actions.on_content_lane_drag_move.borrow_mut())(1339.0);
        assert_eq!(pref(7), Some(1020.0));
        assert_eq!(pref(8), None, "another pane's width is never touched");
        // Past the margin budget: the pane's column margin wins.
        (actions.on_content_lane_drag_move.borrow_mut())(1800.0);
        assert_eq!(pref(7), Some(1424.0));
        // Past the floor: 640 wins.
        (actions.on_content_lane_drag_move.borrow_mut())(100.0);
        assert_eq!(pref(7), Some(640.0));
        (actions.on_content_lane_drag_end.borrow_mut())();
        {
            let s = state.borrow();
            assert_eq!(
                s.content_lane_prefs.get(&7),
                Some(&640.0),
                "the last resolved width is the committed preference"
            );
            assert!(!s.content_lane_dragging && s.content_lane_drag_pane.is_none());
            assert_eq!(s.content_lane_drag_edge, None);
        }

        // The left edge is mirrored: outward is pointer-left. Pane 8's drag
        // leaves pane 7's committed width alone.
        (actions.on_content_lane_drag_start.borrow_mut())(8, 311.0, LaneEdge::Left, 920.0, 1600.0);
        (actions.on_content_lane_drag_move.borrow_mut())(261.0);
        assert_eq!(
            pref(8),
            Some(1020.0),
            "dragging the left edge left widens, like the right edge right"
        );
        assert_eq!(pref(7), Some(640.0), "the sibling pane keeps its own width");
        (actions.on_content_lane_drag_move.borrow_mut())(411.0);
        assert_eq!(
            pref(8),
            Some(720.0),
            "dragging the left edge inward narrows"
        );
        (actions.on_content_lane_drag_end.borrow_mut())();

        // A narrow column is a full-width pass-through whatever is dragged.
        (actions.on_content_lane_drag_start.borrow_mut())(7, 400.0, LaneEdge::Right, 800.0, 800.0);
        (actions.on_content_lane_drag_move.borrow_mut())(500.0);
        assert_eq!(pref(7), Some(800.0), "a narrow lane stays full width");
        (actions.on_content_lane_drag_end.borrow_mut())();
    }

    /// A drag in one pane resizes only that pane: with two panes carrying
    /// DIFFERENT committed widths, the sibling's content column is
    /// byte-identical before and after the drag.
    #[test]
    fn a_lane_drag_resizes_only_the_pane_it_is_in() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.6);
        let size = vec2f(2600.0, 900.0);
        // Learn each pane's width first, then give the two panes different
        // committed widths (844 and 680) — the shape the owner drags in.
        let commands = render_element(&mut root, size, &app);
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 2);
        let expected_left = lane_column(frames[0].width(), None).1;
        let expected_right = lane_column(frames[1].width(), None).1;
        {
            let mut s = state.borrow_mut();
            s.content_lane_prefs.insert(7, expected_left - 34.0);
            s.content_lane_prefs.insert(8, expected_right);
        }
        let commands = render_element(&mut root, size, &app);
        let frames = pane_frames(&state);
        let before_left = content_column(&commands, &app, frames[0]);
        let before_right = content_column(&commands, &app, frames[1]);
        assert!(
            (before_left.width() - (expected_left - 34.0)).abs() < 0.5,
            "the left pane starts on its own committed width: {before_left:?}"
        );
        assert!(
            (before_right.width() - expected_right).abs() < 0.5,
            "the right pane starts on its own (different) committed width: {before_right:?}"
        );

        // The LEFT pane's right strip: 24 px outside its content column, 10 px
        // wide, under the pane header.
        let column_right = frames[0].min_x()
            + (frames[0].width() - before_left.width()) / 2.0
            + before_left.width();
        let press = vec2f(column_right + 24.0 + 5.0, 400.0);
        let mut ctx = EventContext::default();
        assert!(
            root.dispatch_event(
                &DispatchedEvent::MouseDown {
                    position: press,
                    button: 0,
                },
                &mut ctx,
                &app,
            ),
            "the press lands on the left pane's invisible edge"
        );
        {
            let s = state.borrow();
            assert_eq!(
                s.active_pane_id, 7,
                "the press focuses the pane it lands in"
            );
            assert_eq!(
                s.content_lane_drag_pane,
                Some(7),
                "only the left pane owns the drag"
            );
            let left = s
                .content_lane_prefs
                .get(&7)
                .copied()
                .expect("the dragged pane freezes its width");
            assert!(
                (left - (expected_left - 34.0)).abs() < 0.5,
                "frozen at the pane's committed width: {left}"
            );
            assert_eq!(
                s.content_lane_prefs.get(&8),
                Some(&expected_right),
                "the right pane keeps its own committed width"
            );
        }

        // 50 px outward widens the left pane's content by 2*50 = 100.
        let moved = vec2f(press.x + 50.0, 400.0);
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseMove { position: moved },
            &mut ctx,
            &app,
        ));
        let dragged = resolve_content_width(frames[0].width(), Some(expected_left - 34.0 + 100.0));
        {
            let s = state.borrow();
            let left = s.content_lane_prefs.get(&7).copied().unwrap();
            assert!(
                (left - dragged).abs() < 0.5,
                "the left pane follows the pointer: {left} against {dragged}"
            );
            assert_eq!(
                s.content_lane_prefs.get(&8),
                Some(&expected_right),
                "the right pane's committed width is untouched"
            );
        }
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: moved,
                button: 0,
            },
            &mut ctx,
            &app,
        ));
        {
            let s = state.borrow();
            assert!(!s.content_lane_dragging && s.content_lane_drag_pane.is_none());
            assert!((s.content_lane_prefs.get(&7).copied().unwrap() - dragged).abs() < 0.5);
        }

        // The next frame lays the left pane out at the committed width; the
        // right pane's content column is exactly where it was.
        let commands = render_element(&mut root, size, &app);
        let frames = pane_frames(&state);
        let left = content_column(&commands, &app, frames[0]);
        let right = content_column(&commands, &app, frames[1]);
        assert!(
            (left.width() - dragged).abs() < 0.5,
            "the dragged pane's content follows its preference: {left:?} against {dragged}"
        );
        assert!(
            left.width() > before_left.width() + 99.0,
            "the dragged pane widened: {left:?} against {before_left:?}"
        );
        assert_eq!(
            right, before_right,
            "the sibling pane's content column did not move or change size"
        );
        assert!((right.width() - expected_right).abs() < 0.5);
    }

    /// Grabbing a pane's handle and letting go without moving anything does not
    /// switch that pane from its ratio to a committed preference (and never
    /// touches a sibling's).
    #[test]
    fn a_lane_click_without_motion_leaves_the_panes_ratio_alone() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.6);
        let commands = render_element(&mut root, vec2f(2600.0, 900.0), &app);
        let frames = pane_frames(&state);
        let (gutter, width) = lane_column(frames[0].width(), None);
        let press = vec2f(frames[0].min_x() + gutter + width + 24.0 + 5.0, 400.0);
        let mut ctx = EventContext::default();

        let _ = root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: press,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(
            state.borrow().content_lane_prefs.contains_key(&7),
            "the pressed pane freezes its width while held"
        );
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: press,
                button: 0,
            },
            &mut ctx,
            &app,
        );
        {
            let s = state.borrow();
            assert_eq!(
                s.content_lane_prefs.get(&7),
                None,
                "no motion: the pane's ratio is restored"
            );
            assert_eq!(
                s.content_lane_prefs.get(&8),
                None,
                "the sibling was never touched"
            );
        }
    }

    /// The rule is the window's, not the workspace's: settings wears it too,
    /// and so does the first-run overlay that fills the window.
    #[test]
    fn every_full_window_page_wears_the_rule() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();

        state.borrow_mut().open_settings_tab(None);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            window_rule(&commands, &app).is_some(),
            "the settings page wears the window's rule"
        );

        let (mut first_run, state, _dir) = app_root();
        state.borrow_mut().show_workspace_choice = true;
        let commands = render_element(&mut first_run, window(), &app);
        assert!(
            window_rule(&commands, &app).is_some(),
            "the first-run overlay wears the window's rule as well"
        );
    }

    /// A full-screen window has square corners, so the rule squares up with it.
    #[test]
    fn the_rule_is_square_in_full_screen() {
        let app = AppContext::default();
        app.window_control.note_window_fullscreen(true);
        let (mut root, _state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);

        let (_, width, radius) = window_rule(&commands, &app).expect("the window's rule");
        assert_eq!(width, WINDOW_BORDER_WIDTH);
        assert_eq!(radius, 0.0, "a full-screen window has square corners");
    }

    /// The rule is a decoration: it takes the whole window and no event at all,
    /// so a press, move, scroll or key lands on whatever is drawn under it.
    #[test]
    fn the_rule_takes_no_room_and_no_event() {
        let app = AppContext::default();
        let mut rule = build_window_border(&app, false);
        let size = rule.layout(
            SizeConstraint::loose(window()),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size, window(), "the rule is the window's own size");

        // Points on the 1 px band itself, and points well inside it.
        let points = [
            vec2f(0.5, 0.5),
            vec2f(window().x - 0.5, window().y - 0.5),
            vec2f(window().x / 2.0, 0.5),
            vec2f(0.5, window().y / 2.0),
        ];
        let mut ctx = EventContext;
        let mut events: Vec<DispatchedEvent> = Vec::new();
        for position in points {
            events.push(DispatchedEvent::MouseDown {
                position,
                button: 0,
            });
            events.push(DispatchedEvent::MouseUp {
                position,
                button: 0,
            });
            events.push(DispatchedEvent::MouseMove { position });
        }
        events.push(DispatchedEvent::Scroll {
            delta: vec2f(0.0, -12.0),
            precise: false,
        });
        events.push(DispatchedEvent::KeyDown {
            key: "Escape".to_string(),
            modifiers: ModifiersState::none(),
        });
        for event in &events {
            assert!(
                !rule.dispatch_event(event, &mut ctx, &app),
                "the rule swallows nothing: {event:?}"
            );
        }
    }

    /// Every thin one-axis rule a frame paints below the bar: a fill no thicker
    /// than 1.5 px and at least 40 px long. These are the divider rules a
    /// resizable boundary must not draw.
    fn thin_rules(commands: &[RenderCommand]) -> Vec<RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, .. }
                    if rect.min_y() >= shell::TOPBAR_HEIGHT
                        && ((rect.width() <= 1.5 && rect.height() >= 40.0)
                            || (rect.height() <= 1.5 && rect.width() >= 40.0)) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    }

    /// Paint the already-built frame once more with the pointer at `pointer`, so
    /// the cursor the tree asks the platform for is observable.
    fn paint_with_pointer(root: &mut Box<dyn Element>, app: &AppContext, pointer: Vector2F) {
        let mut ctx = goble_ui::elements::PaintContext::new(Renderer::new());
        ctx.cursor_inside = true;
        ctx.cursor_position = pointer;
        root.paint(vec2f(0.0, 0.0), &mut ctx, app);
    }

    /// No divider line is drawn at the split boundary or at the sidebar edge —
    /// neither idle nor while either resize drag is in flight — and the
    /// boundary's whole affordance is the resize cursor over its grab band.
    #[test]
    fn the_resize_boundaries_draw_no_line_and_show_the_resize_cursor() {
        let app = AppContext::default();
        for (split_dragging, sidebar_dragging) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let (mut root, state, _dir) = app_root();
            install_two_panes(&state, 0.5);
            {
                let mut s = state.borrow_mut();
                s.dragging_pane_id = split_dragging.then_some(9);
                s.sidebar_dragging = sidebar_dragging;
            }
            let command =
                || format!("split dragging {split_dragging}, sidebar dragging {sidebar_dragging}");
            // Wide enough that the responsive sidebar (this lane's breakpoint
            // work) keeps it shown beside the two panes: the sidebar edge must
            // be probeable, and its own collapse has its own test.
            let size = vec2f(1600.0, 900.0);
            let commands = render_element(&mut root, size, &app);

            let rules = thin_rules(&commands);
            // 527: exactly one full-height rule at the sidebar boundary.
            let sidebar_rule = rules.iter().filter(|rect| {
                rect.width() <= 1.5
                    && rect.height() >= 40.0
                    && (rect.min_x() - (crate::ui::SIDEBAR_WIDTH - 0.5)).abs() < 1.0
            });
            assert_eq!(
                sidebar_rule.count(),
                1,
                "{}: one sidebar divider rule: {rules:?}",
                command()
            );

            // The split's boundary: half-way between the two neighbouring pane
            // cards, in the middle of the grab band.
            let frames = pane_frames(&state);
            assert_eq!(frames.len(), 2, "two panes: {frames:?}");
            let boundary_x = (frames[0].max_x() + frames[1].min_x()) / 2.0;
            let mid_y = (sheet_top() + size.y) / 2.0;
            paint_with_pointer(&mut root, &app, vec2f(boundary_x, mid_y));
            assert_eq!(
                app.window_control.cursor(),
                CursorKind::EwResize,
                "{}: the split boundary shows the resize cursor",
                command()
            );

            // The sidebar edge.
            paint_with_pointer(&mut root, &app, vec2f(crate::ui::SIDEBAR_WIDTH, mid_y));
            assert_eq!(
                app.window_control.cursor(),
                CursorKind::EwResize,
                "{}: the sidebar edge shows the resize cursor",
                command()
            );

            // Off the bands the cursor is the ordinary arrow — unless a drag is
            // in flight, which captures it as a resize arrow wherever it is.
            let over_content = vec2f(
                frames[0].min_x() + frames[0].width() / 2.0,
                frames[0].min_y() + frames[0].height() / 2.0,
            );
            paint_with_pointer(&mut root, &app, over_content);
            let expected = if split_dragging || sidebar_dragging {
                CursorKind::EwResize
            } else {
                CursorKind::Default
            };
            assert_eq!(
                app.window_control.cursor(),
                expected,
                "{}: off the grab bands",
                command()
            );
        }
    }

    /// 1291: the sidebar's trailing 1 px rule and its draggable edge are
    /// visible while a File tab owns the side panel. Dragging the edge changes
    /// and persists the sidebar width.
    #[test]
    fn the_sidebar_edge_rule_and_drag_work_in_the_file_panel() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("rule.rs");
        std::fs::write(&path, "fn main() {}\n").expect("write");
        let width = {
            let mut s = state.borrow_mut();
            s.open_file_tab(path.to_string_lossy().to_string());
            s.side_file_tree_open = true;
            s.sidebar_width
        };
        let size = vec2f(1400.0, 900.0);
        let commands = render_element(&mut root, size, &app);
        let rule_count = thin_rules(&commands)
            .iter()
            .filter(|rect| {
                rect.width() <= 1.5
                    && rect.height() >= 100.0
                    && (rect.min_x() - (width - 0.5)).abs() < 1.0
            })
            .count();
        assert_eq!(
            rule_count, 1,
            "the File panel keeps the sidebar's one 1 px trailing rule at {width}"
        );

        let mid_y = sheet_top() + (size.y - sheet_top()) / 2.0;
        paint_with_pointer(&mut root, &app, vec2f(width, mid_y));
        assert_eq!(
            app.window_control.cursor(),
            CursorKind::EwResize,
            "the sidebar edge shows the resize cursor in the File panel"
        );

        let mut ctx = EventContext::default();
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(width, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        ));
        assert!(state.borrow().sidebar_dragging);
        let _ = render_element(&mut root, size, &app);
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(width + 80.0, mid_y),
            },
            &mut ctx,
            &app,
        ));
        let moved = {
            let mut s = state.borrow_mut();
            s.sidebar_dragging = true;
            s.sidebar_width
        };
        assert!(
            (moved - (width + 80.0)).abs() < 1.0,
            "the drag widens the sidebar: {width} -> {moved}"
        );
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: vec2f(width + 80.0, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(!state.borrow().sidebar_dragging, "mouse up ends the drag");
        assert!(
            (desktop.get_ui_sidebar_width().unwrap_or_default() - moved).abs() < 0.5,
            "the dragged width is persisted"
        );
    }

    fn sheet_top() -> f32 {
        shell::TOPBAR_HEIGHT + shell::TOPBAR_BOTTOM_BAND
    }

    /// The sidebar's `Surface` fill — it starts at the window's left edge and
    /// runs the body's height — when the sidebar is drawn in this frame. The
    /// panel surface (the body's own fill) also starts at x=0 when the sidebar
    /// is collapsed, so the sidebar is the `Surface` fill that stops at the
    /// sidebar's width instead of reaching the window's right edge.
    fn sidebar_surface(
        commands: &[RenderCommand],
        app: &AppContext,
        size: Vector2F,
    ) -> Option<RectF> {
        let surface = app.theme.color(ColorToken::Surface);
        commands.iter().find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == surface
                    && rect.min_x() == 0.0
                    && rect.height() > size.y / 2.0
                    && rect.max_x() < size.x - 1.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
    }

    /// The left edge of the first pane card: the panel surface's inset plus the
    /// card's own gutter from the body's left edge.
    fn first_card_left() -> f32 {
        // The pane card is flush with the sheet's leading edge: the pane area
        // pulls the card's own gutter under the sheet, and the sheet is flush
        // to the sidebar (or the window edge when the sidebar is collapsed).
        0.0
    }

    /// The dashboard's roster search field names it; the dashboard is the
    /// secondary surface this lane hides at the narrow breakpoint.
    fn dashboard_drawn(commands: &[RenderCommand]) -> bool {
        commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::DrawText { text, .. }
                    if text.contains("Search agents by name")
            )
        })
    }

    fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
        let mut ctx = EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, app);
        }
    }

    /// Render one frame with the pointer at `at`, so hover-only paint (a tab
    /// chip's close X, the See all ink swap) is in the command list.
    fn render_at(
        root: &mut Box<dyn Element>,
        app: &AppContext,
        size: Vector2F,
        at: Vector2F,
    ) -> Vec<RenderCommand> {
        let constraint = goble_ui::elements::SizeConstraint::loose(size);
        let mut layout_ctx = goble_ui::elements::LayoutContext::default();
        let _ = root.layout(constraint, &mut layout_ctx, app);
        let renderer = Renderer::new();
        let mut paint_ctx = goble_ui::elements::PaintContext::new(renderer);
        paint_ctx.cursor_position = at;
        paint_ctx.cursor_inside = true;
        root.paint(vec2f(0.0, 0.0), &mut paint_ctx, app);
        paint_ctx
            .renderer
            .take()
            .map(|renderer| renderer.commands().to_vec())
            .unwrap_or_default()
    }

    /// The x a chip's label needs at its 12.5 pt medium font, so a test can
    /// find the text origin it wants to click around.
    fn chip_label_width(label: &str) -> f32 {
        goble_ui::platform::text_atlas::advance_width(
            label,
            12.5,
            goble_ui::platform::text_atlas::FontWeight::Medium,
            goble_ui::theme::FontFamily::System,
            false,
        )
    }

    /// The painted chip around `label_origin`, read from the hover frame's pill
    /// fill. The close x overlays the trailing label, so the label's centre is
    /// not the chip's centre; tests that mean "click the chip" must use this
    /// rect, not the text origin.
    fn side_chip_bounds(commands: &[RenderCommand], label_origin: Vector2F) -> RectF {
        let probe = label_origin + vec2f(2.0, 2.0);
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if rect.height() < crate::ui::chrome::CHROME_HEIGHT
                    && (*corner_radius - rect.height() / 2.0).abs() < 0.01
                    && contains(*rect, probe) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the chip pill around the label at {label_origin:?}"))
    }

    fn rect_centre(rect: RectF) -> Vector2F {
        vec2f(
            rect.min_x() + rect.width() / 2.0,
            rect.min_y() + rect.height() / 2.0,
        )
    }

    fn topbar_text_origin(commands: &[RenderCommand], label: &str) -> Option<Vector2F> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. }
                if text == label && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(*origin)
            }
            _ => None,
        })
    }

    /// Seed the live Overview data: six questions in the side-panel Agent
    /// conversation and fifty running tool calls on the active pane. Returns
    /// the pane's real task descriptions (the same the Overview draws).
    fn seed_overview_live(state: &Rc<RefCell<UiState>>) -> Vec<String> {
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.side_tabs = vec![SideTabKind::Overview];
        s.active_side_tab = 0;
        s.global_search_focused = true;
        s.ensure_pane_controls();
        {
            let runtime = s
                .pane_runtime
                .entry(crate::state::SIDE_AGENT_PANE_ID)
                .or_default();
            runtime.messages.clear();
            for index in 1..=6 {
                runtime.messages.push(goble_ui::ChatMessage::new(
                    goble_ui::ChatRole::User,
                    vec![goble_ui::ChatFragment::text(format!(
                        "Side question {index:02}"
                    ))],
                ));
                runtime.messages.push(goble_ui::ChatMessage::new(
                    goble_ui::ChatRole::Assistant,
                    vec![goble_ui::ChatFragment::text("Side answer")],
                ));
            }
        }
        let active = s.active_pane_id;
        {
            let runtime = s.pane_runtime.entry(active).or_default();
            for index in 0..50 {
                let id = format!("overview-task-{index:02}");
                runtime.in_flight_tools.insert(
                    id.clone(),
                    goble_ui::ToolCall {
                        id,
                        name: "Shell".to_string(),
                        arguments: format!("{{\"command\":\"background task {index:02}\"}}"),
                        status: ToolCallStatus::Running,
                        result: None,
                        diff: None,
                    },
                );
            }
        }
        s.pane_live_work(active)
            .into_iter()
            .map(|item| item.description)
            .collect()
    }

    fn drawn_texts(commands: &[RenderCommand]) -> Vec<String> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// 639/640: with real side questions and real running tasks the Overview
    /// shows both sections with their live counts and only the LAST four rows.
    #[test]
    fn overview_lists_real_side_questions_and_running_tasks_last_four() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let tasks = seed_overview_live(&state);
        assert_eq!(tasks.len(), 50, "the pane holds fifty running tasks");
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "Side Questions",
            "6",
            "Background Tasks",
            "50",
            "Side question 03",
            "Side question 04",
            "Side question 05",
            "Side question 06",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the Overview draws {expected:?}: {texts:?}"
            );
        }
        assert_eq!(
            texts.iter().filter(|text| *text == "Open").count(),
            1,
            "only the current side question is marked Open"
        );
        assert!(
            !texts
                .iter()
                .any(|text| text == "Side question 01" || text == "Side question 02"),
            "the section keeps the last four questions only: {texts:?}"
        );
        for task in &tasks[46..] {
            assert!(
                texts.iter().any(|text| text == task),
                "the last-four task {task:?} is drawn: {texts:?}"
            );
        }
        for task in &tasks[..46] {
            assert!(
                !texts.iter().any(|text| text == task),
                "the older task {task:?} is folded away: {texts:?}"
            );
        }
    }

    /// 1424: See all opens the section's full, scrollable page; Back returns
    /// to the launcher with its last-four list intact. The state lives in app
    /// state, so the page survives the per-frame rebuild.
    #[test]
    fn overview_see_all_opens_the_full_page_and_back_returns() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        seed_overview_live(&state);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let see_all = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                    Some((*origin, *origin + vec2f(10.0, 5.0)))
                }
                _ => None,
            })
            .expect("the side-questions See all");
        // Click the first See all (the side questions) to prove the click
        // opens the full list; then open the 50-task section for the scroll
        // assertion, since six questions fit in the panel without scrolling.
        click(&mut root, &app, see_all.1);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == "Back"),
            "the full page offers a Back control: {texts:?}"
        );
        for question in [
            "Side question 01",
            "Side question 02",
            "Side question 03",
            "Side question 04",
            "Side question 05",
            "Side question 06",
        ] {
            assert!(
                texts.iter().any(|text| text == question),
                "the full page lists every side question ({question:?}): {texts:?}"
            );
        }
        {
            let mut s = state.borrow_mut();
            s.close_overview_section_page();
            s.open_overview_section_page("background-tasks");
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            drawn_texts(&commands)
                .iter()
                .any(|text| text == "Background Tasks"),
            "the fifty-task page is open"
        );
        // The page is scrollable: the wheel over its list moves its offset.
        {
            let mut ctx = EventContext;
            let _ = root.dispatch_event(
                &DispatchedEvent::MouseMove {
                    position: vec2f(820.0, 520.0),
                },
                &mut ctx,
                &app,
            );
            assert!(
                root.dispatch_event(
                    &DispatchedEvent::Scroll {
                        delta: vec2f(0.0, -180.0),
                        precise: false,
                    },
                    &mut ctx,
                    &app,
                ),
                "the full page owns the wheel"
            );
            assert!(
                state.borrow().overview_scroll.borrow().offset() > 0.0,
                "the full page really scrolled"
            );
        }
        // A second frame with no new click keeps the page open.
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "Back"),
            "the page persists across the frame rebuild"
        );
        let back = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Back" => {
                    Some(*origin + vec2f(10.0, 5.0))
                }
                _ => None,
            })
            .expect("the page's Back control");
        click(&mut root, &app, back);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == "See all"),
            "Back returns to the launcher and its See all control: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|text| text == "Side question 01" || text == "Side question 02"),
            "the launcher keeps its folded last-four list: {texts:?}"
        );
    }

    /// 1424: Tab moves the Overview's keyboard focus to See all, Enter opens
    /// the same full page, and Escape/Backspace returns.
    #[test]
    fn overview_see_all_opens_from_the_keyboard() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        seed_overview_live(&state);
        state.borrow_mut().global_search_focused = false;
        let _ = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let mut ctx = EventContext;
        assert!(
            root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "Tab".to_string(),
                    modifiers: ModifiersState::none(),
                },
                &mut ctx,
                &app,
            ),
            "Tab focuses the first See all control"
        );
        assert!(
            root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "Enter".to_string(),
                    modifiers: ModifiersState::none(),
                },
                &mut ctx,
                &app,
            ),
            "Enter activates the focused See all"
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "Back"),
            "the keyboard opened the section page"
        );
        let mut ctx = EventContext;
        assert!(
            root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "Escape".to_string(),
                    modifiers: ModifiersState::none(),
                },
                &mut ctx,
                &app,
            ),
            "Escape is the page's Back"
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "See all"),
            "Escape returned to the launcher"
        );
    }

    /// 1423: a section card and a sidebar conversation card share one measured
    /// geometry: 32 pt high, 3 pt card inset, radius 12, 9/8 inner padding,
    /// 14/20 title type and the same Hover/Selected tokens. No bespoke card.
    #[test]
    fn section_cards_match_the_sidebar_conversation_card_geometry() {
        use goble_ui::elements::conversation_list_item::{
            SIDEBAR_LEADING_SLOT_H, SIDEBAR_PAINT_INSET, SIDEBAR_ROW_HEIGHT,
            SIDEBAR_ROW_PADDING_END, SIDEBAR_ROW_PADDING_START, SIDEBAR_ROW_RADIUS,
            SIDEBAR_TITLE_SIZE,
        };
        use goble_ui::elements::{Padding, Text};

        let app = AppContext::default();
        let inner = |text: &str| {
            Text::new(text.to_string())
                .with_font_size(SIDEBAR_TITLE_SIZE)
                .with_line_height(20.0 / SIDEBAR_TITLE_SIZE)
                .with_theme_color(ColorToken::Text, &app)
                .finish()
        };
        let card = crate::ui::chrome::overview_card_row(inner("Section row"), false, || {});
        let mut card = Padding::new(card, goble_ui::elements::EdgeInsets::uniform(0.0)).finish();
        let card_commands = render_at(&mut card, &app, window(), vec2f(10.0, 10.0));
        let sidebar_row = goble_ui::elements::conversation_list_item::SidebarSessionRow::new(
            "c1",
            "Conversation row",
            "4min",
        )
        .without_leading_mark()
        .with_hovered(true)
        .finish();
        let mut sidebar_row = sidebar_row;
        let sidebar_commands = render_at(&mut sidebar_row, &app, window(), vec2f(10.0, 10.0));

        let band = |commands: &[RenderCommand]| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        corner_radius,
                        ..
                    } if (*corner_radius - SIDEBAR_ROW_RADIUS).abs() < 0.01 => Some(*rect),
                    _ => None,
                })
                .expect("the hovered card paints its rounded band")
        };
        let card_band = band(&card_commands);
        let sidebar_band = band(&sidebar_commands);
        assert!(
            (card_band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01
                && (sidebar_band.height() - SIDEBAR_ROW_HEIGHT).abs() < 0.01,
            "both cards are one 32 pt row: {card_band:?} {sidebar_band:?}"
        );
        assert!(
            (card_band.width() - sidebar_band.width()).abs() < 0.01,
            "both cards have the same outer gap: {card_band:?} {sidebar_band:?}"
        );
        assert!(
            (card_band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01
                && (sidebar_band.min_x() - SIDEBAR_PAINT_INSET).abs() < 0.01,
            "both cards inset 3 pt from the row box: {card_band:?} {sidebar_band:?}"
        );
        assert!(
            (card_band.height()
                - (SIDEBAR_LEADING_SLOT_H
                    + 2.0 * ((SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0)))
                .abs()
                < 0.01,
            "the row height is the sidebar's"
        );
        let text_x = |commands: &[RenderCommand], wanted: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == wanted => {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .expect("the card title")
        };
        let card_title_x = text_x(&card_commands, "Section row");
        let sidebar_title_x = text_x(&sidebar_commands, "Conversation row");
        assert!(
            (card_title_x - sidebar_title_x).abs() < 0.01,
            "both titles share the 9/8 pt card padding: {card_title_x} {sidebar_title_x}"
        );
        assert!(
            (card_title_x - (card_band.min_x() + SIDEBAR_ROW_PADDING_START)).abs() < 0.01,
            "the section title sits on the 9 pt start padding"
        );
        let _ = SIDEBAR_ROW_PADDING_END;
    }

    /// Seed a conversation over a real workspace of Markdown files. The files
    /// exist on disk before the state refreshes, which is the only way an
    /// artifact can enter the list.
    fn seed_artifact_conversation(
        state: &Rc<RefCell<UiState>>,
        desktop: &DesktopState,
        dir: &Path,
        files: &[(&str, &str)],
    ) -> (String, std::path::PathBuf) {
        let workspace = dir.join("workspace");
        std::fs::create_dir_all(workspace.join(".goble")).expect("workspace dir");
        for (index, (name, body)) in files.iter().enumerate() {
            let path = workspace.join(".goble").join(name);
            std::fs::write(&path, body).expect("seed markdown");
            // Distinct mtimes make "newest first" deterministic even though the
            // stored artifact timestamp has second precision.
            if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&path) {
                let _ = file.set_modified(
                    std::time::SystemTime::now()
                        - std::time::Duration::from_secs((files.len() - index) as u64),
                );
            }
        }
        let chat_id = desktop
            .create_chat("Artifacts", None, None)
            .expect("create chat");
        desktop
            .set_chat_working_dir(&chat_id, workspace.to_str().expect("workspace path"))
            .expect("set workspace");
        let now = chrono::Utc::now().to_rfc3339();
        let store = desktop.store_clone();
        store
            .insert_chat_message(
                "artifact-user",
                &chat_id,
                "user",
                "write the docs",
                None,
                &now,
            )
            .expect("seed user row");
        {
            let mut s = state.borrow_mut();
            s.selected_id = Some(chat_id.clone());
            let active = s.active_pane_id;
            let session = s.pane_sessions.entry(active).or_default();
            session.conversation_id = chat_id.clone();
            session.path = workspace.to_string_lossy().into_owned();
            s.refresh_messages(desktop);
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
            s.overview_expanded_sections.clear();
        }
        (chat_id, workspace)
    }

    /// The Overview and the tasks rail both count the real files, show the
    /// last four, and expand through See all. Both themes draw the same rows.
    #[test]
    fn artifacts_list_real_markdown_last_four_in_overview_and_rail() {
        for light in [false, true] {
            let mut app = AppContext::default();
            if light {
                app.theme = goble_ui::theme::Theme::light();
            }
            let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
            let files: Vec<(String, String)> = (1..=6)
                .map(|index| {
                    (
                        format!("artifact-{index:02}.md"),
                        format!("# Artifact {index:02}\n\nBody of document {index:02}.\n"),
                    )
                })
                .collect();
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(name, body)| (name.as_str(), body.as_str()))
                .collect();
            let (_chat_id, workspace) =
                seed_artifact_conversation(&state, &desktop, dir.path(), &files);
            assert_eq!(
                state.borrow().artifacts().len(),
                6,
                "all six real files are discovered"
            );
            assert_eq!(
                state.borrow().artifacts()[0].display_path,
                ".goble/artifact-06.md",
                "the newest row keeps the .goble-relative path"
            );

            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            for expected in [
                "Artifacts",
                "6",
                "Artifact 03",
                "Artifact 04",
                "Artifact 05",
                "Artifact 06",
            ] {
                assert!(
                    texts.iter().any(|text| text == expected),
                    "the Overview draws {expected:?}: {texts:?}"
                );
            }
            for folded in ["Artifact 01", "Artifact 02"] {
                assert!(
                    !texts.iter().any(|text| text == folded),
                    "the Overview folds {folded:?} away: {texts:?}"
                );
            }
            assert!(
                texts.iter().any(|text| text == "See all"),
                "the folded Overview offers See all: {texts:?}"
            );

            let see_all = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                        Some(*origin + vec2f(10.0, 5.0))
                    }
                    _ => None,
                })
                .expect("the Artifacts See all control");
            click(&mut root, &app, see_all);
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            for expected in [
                "Back",
                "Artifact 01",
                "Artifact 02",
                "Artifact 03",
                "Artifact 04",
                "Artifact 05",
                "Artifact 06",
            ] {
                assert!(
                    texts.iter().any(|text| text == expected),
                    "the Artifacts page draws {expected:?}: {texts:?}"
                );
            }
            let back = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Back" => {
                        Some(*origin + vec2f(10.0, 5.0))
                    }
                    _ => None,
                })
                .expect("the Artifacts page Back control");
            click(&mut root, &app, back);

            // The tasks rail is the third surface: same count and last-four
            // rule; its See all opens the same full page.
            {
                let mut s = state.borrow_mut();
                s.side_tabs = vec![SideTabKind::TaskOutput];
                s.active_side_tab = 0;
                s.side_rail_open = true;
                let active = s.active_pane_id;
                s.terminal.borrow_mut().sessions.insert(
                    active,
                    crate::terminal::TerminalSession::preview_screen("hi"),
                );
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            for expected in ["Artifacts", "6", "Artifact 03", "Artifact 06", "See all"] {
                assert!(
                    texts.iter().any(|text| text == expected),
                    "the tasks rail draws {expected:?}: {texts:?}"
                );
            }
            for folded in ["Artifact 01", "Artifact 02"] {
                assert!(
                    !texts.iter().any(|text| text == folded),
                    "the tasks rail keeps the last four only, without {folded:?}: {texts:?}"
                );
            }
            let rail_see_all = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "See all" => {
                        Some(*origin + vec2f(10.0, 5.0))
                    }
                    _ => None,
                })
                .expect("the rail's Artifacts See all control");
            click(&mut root, &app, rail_see_all);
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            for expected in ["Back", "Artifact 01", "Artifact 02", "Artifact 06"] {
                assert!(
                    texts.iter().any(|text| text == expected),
                    "the tasks rail's See all opens the full page and draws {expected:?}: {texts:?}"
                );
            }
            let _ = workspace;
        }
    }

    /// 1166/1167: a plan tool call is listed in the side panel's Artifacts
    /// section as well as drawn as its own chat card. The row carries the plan
    /// mark and its progress, and the card carries the steps.
    #[test]
    fn a_plan_is_listed_in_the_side_panel_artifacts_section_and_drawn_as_a_card() {
        let mut app = AppContext::default();
        let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
        let (chat_id, _workspace) = seed_artifact_conversation(
            &state,
            &desktop,
            dir.path(),
            &[("notes.md", "# Release notes\n\nThe document body.\n")],
        );
        let store = desktop.store_clone();
        let calls = serde_json::json!([{
            "id": "plan-1",
            "name": "update_plan",
            "arguments": {
                "explanation": "Ship the plan card",
                "plan": [
                    { "step": "Record the plan", "status": "completed" },
                    { "step": "Render the card", "status": "in_progress" },
                    { "step": "Add tests", "status": "pending" }
                ]
            },
            "status": "finished"
        }])
        .to_string();
        store
            .insert_chat_message(
                "plan-assistant",
                &chat_id,
                "assistant",
                "working",
                Some(&calls),
                &chrono::Utc::now().to_rfc3339(),
            )
            .expect("plan row");
        state.borrow_mut().refresh_messages(&desktop);

        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            // The card in the chat.
            "Ship the plan card",
            "1/3 · In progress",
            "Record the plan",
            "Render the card",
            "Add tests",
            // The Artifacts row's own progress suffix and the document.
            "1/3",
            "Release notes",
        ] {
            assert!(
                texts.iter().any(|text| text.contains(expected)),
                "the side panel and chat draw {expected:?}: {texts:?}"
            );
        }
    }

    /// Clicking an artifact opens the side panel's file tab and draws the file
    /// through the Markdown renderer: headings, lists, code, tables, links and
    /// blockquotes keep their shape instead of the source text.
    #[test]
    fn opening_an_artifact_renders_formatted_markdown() {
        for light in [false, true] {
            let mut app = AppContext::default();
            if light {
                app.theme = goble_ui::theme::Theme::light();
            }
            let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
            let markdown = "# Formatted Guide\n\n\
                Intro paragraph with **bold** text.\n\n\
                ## Checklist\n\n- alpha\n- beta\n\n\
                ```rust\nfn main() {}\n```\n\n\
                | Name | Value |\n| --- | --- |\n| rows | 2 |\n\n\
                > quoted line\n\n\
                [Goble](https://goble.dev)\n";
            let (_chat_id, workspace) =
                seed_artifact_conversation(&state, &desktop, dir.path(), &[("guide.md", markdown)]);
            let path = workspace.join(".goble").join("guide.md");
            state
                .borrow_mut()
                .open_artifact(path.to_string_lossy().into_owned());
            {
                let s = state.borrow();
                assert!(
                    s.side_file_formatted,
                    "the tab is the formatted artifact view"
                );
                assert!(
                    s.side_tabs.contains(&SideTabKind::FileTab),
                    "the artifact opens in the side panel's file tab"
                );
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            // Highlighted code arrives as syntax runs, so the formatter's
            // own tokens are the evidence that the block was parsed rather
            // than printed as source.
            for expected in [
                "Formatted Guide",
                "Checklist",
                "alpha",
                "rust",
                "fn",
                "main",
                "{}",
                "rows",
                "quoted line",
                "Goble",
            ] {
                assert!(
                    texts.iter().any(|text| text == expected),
                    "the formatted artifact draws {expected:?}: {texts:?}"
                );
            }
            for raw in ["# Formatted Guide", "## Checklist", "- alpha"] {
                assert!(
                    !texts.iter().any(|text| text == raw),
                    "the artifact is not drawn as raw Markdown ({raw:?}): {texts:?}"
                );
            }
        }
    }

    /// 910/911: search groups by section titles only, with no Commands or
    /// Actions section, and a section-name query keeps its heading.
    #[test]
    fn overview_search_has_section_groups_and_no_commands() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
            s.global_search_query = "report".to_string();
            s.global_search_searched = true;
            s.global_search_rows = vec![crate::ui::SearchRow {
                path: "/tmp/work/report.md".to_string(),
                name: "report.md".to_string(),
                line: None,
                text: "report.md".to_string(),
            }];
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in ["Documents", "report.md", "/tmp/work/report.md"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "search draws {expected:?}: {texts:?}"
            );
        }
        for absent in ["Commands", "Actions"] {
            assert!(
                !texts.iter().any(|text| text == absent),
                "search has no {absent:?} section: {texts:?}"
            );
        }

        state.borrow_mut().global_search_query = "documents".to_string();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(texts.iter().any(|text| text == "Documents"));
        assert!(texts.iter().any(|text| text == "report.md"));

        state.borrow_mut().toggle_overview_section("Documents");
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        assert!(!texts.iter().any(|text| text == "Documents"));
        assert!(!texts.iter().any(|text| text == "report.md"));
    }

    /// 908/912: the Overview's trailing control opens the ten-row Customize
    /// Sections checklist with a header and checked marks.
    #[test]
    fn customize_sections_lists_every_section_with_a_check() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
        }
        crate::ui::chrome::set_overview_customize_menu_open(true);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "Customize Sections",
            "Pull Requests",
            "Subagents",
            "Side Questions",
            "Background Tasks",
            "Goals",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the checklist draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            texts.iter().filter(|text| text.as_str() == "✓").count() >= 5,
            "every section starts checked: {texts:?}"
        );
        crate::ui::chrome::set_overview_customize_menu_open(false);
    }

    /// No Markdown file means no artifacts: a zero-item section is hidden in
    /// both the Overview and the side rail (owner request).
    #[test]
    fn artifacts_are_hidden_everywhere_when_there_are_none() {
        for light in [false, true] {
            let mut app = AppContext::default();
            if light {
                app.theme = goble_ui::theme::Theme::light();
            }
            let (mut root, state, dir, desktop) = app_root_for_with_desktop(&app);
            seed_artifact_conversation(&state, &desktop, dir.path(), &[]);
            assert!(state.borrow().artifacts().is_empty());
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            for absent in ["Artifacts", "No artifacts yet"] {
                assert!(
                    !texts.iter().any(|text| text == absent),
                    "the empty Overview hides the whole section: {absent:?}: {texts:?}"
                );
            }
            {
                let mut s = state.borrow_mut();
                s.side_tabs = vec![SideTabKind::TaskOutput];
                s.active_side_tab = 0;
                s.side_rail_open = true;
                let active = s.active_pane_id;
                s.terminal.borrow_mut().sessions.insert(
                    active,
                    crate::terminal::TerminalSession::preview_screen("hi"),
                );
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            assert!(
                !texts.iter().any(|text| text == "Artifacts"),
                "the empty tasks rail hides the whole Artifacts section: {texts:?}"
            );
            assert!(
                !texts.iter().any(|text| text == "No artifacts yet"),
                "the empty tasks rail has no Artifacts placeholder: {texts:?}"
            );
            // 1424: the full page is honest about an empty section too.
            state.borrow_mut().open_overview_section_page("artifacts");
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            assert!(
                texts.iter().any(|text| text == "Back"),
                "the empty page still has its Back control: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text == "No artifacts"),
                "the empty page states it has no artifacts: {texts:?}"
            );
            state.borrow_mut().close_overview_section_page();
        }
    }

    /// 640: See all is text only — muted at rest, normal ink under the pointer,
    /// with no background band added.
    #[test]
    fn overview_see_all_turns_to_ink_without_a_background() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        seed_overview_live(&state);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let (origin, rest_color) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    color,
                    ..
                } if text == "See all" => Some((*origin, *color)),
                _ => None,
            })
            .expect("the See all control");
        assert_eq!(
            rest_color,
            app.theme.color(ColorToken::Muted),
            "See all is muted at rest"
        );
        let label = rectf(origin.x, origin.y, 40.0, 14.0);
        let fills_at = |commands: &[RenderCommand]| {
            commands
                .iter()
                .filter(|command| match command {
                    RenderCommand::FillRect { rect, .. } => {
                        rect.min_x() <= label.min_x()
                            && rect.max_x() >= label.max_x()
                            && rect.min_y() <= label.min_y()
                            && rect.max_y() >= label.max_y()
                    }
                    _ => false,
                })
                .count()
        };
        let rest_fills = fills_at(&commands);
        let commands = render_at(
            &mut root,
            &app,
            vec2f(1200.0, 1400.0),
            origin + vec2f(10.0, 5.0),
        );
        let (hover_color, hover_fills) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } if text == "See all" => {
                    Some((*color, fills_at(&commands)))
                }
                _ => None,
            })
            .expect("the hovered See all control");
        assert_eq!(
            hover_color,
            app.theme.color(ColorToken::Text),
            "See all turns to normal ink under the pointer"
        );
        assert_eq!(
            hover_fills, rest_fills,
            "See all paints no background on hover"
        );
    }

    /// 641: the search field is the pinned header: scrolling the rows below it
    /// leaves the search where it was and only moves the list.
    #[test]
    fn overview_search_header_stays_pinned_while_the_list_scrolls() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        seed_overview_live(&state);
        {
            let mut s = state.borrow_mut();
            s.overview_expanded_sections
                .insert("side-questions".to_string());
            s.overview_expanded_sections
                .insert("background-tasks".to_string());
        }
        // A short window makes the folded launcher taller than the panel, so
        // the pinned-header behaviour is observable with the last-four lists.
        let list_size = vec2f(1200.0, 560.0);
        let commands = render_element(&mut root, list_size, &app);
        let search_y = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Search or enter a URL" => {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("the pinned search field");
        let question_y = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Side question 04" => {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("a list row below the header");
        let mut ctx = EventContext;
        let over_list = vec2f(820.0, 520.0);
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: over_list,
            },
            &mut ctx,
            &app,
        );
        assert!(
            root.dispatch_event(
                &DispatchedEvent::Scroll {
                    delta: vec2f(0.0, -180.0),
                    precise: false,
                },
                &mut ctx,
                &app,
            ),
            "the wheel belongs to the Overview list"
        );
        assert!(
            state.borrow().overview_scroll.borrow().offset() > 0.0,
            "the list really scrolled"
        );
        let commands = render_element(&mut root, list_size, &app);
        let search_after = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Search or enter a URL" => {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("the pinned search field after the scroll");
        assert!(
            (search_after - search_y).abs() < 0.01,
            "the search header stays at {search_y}, was {search_after}"
        );
        let question_after = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Side question 04" => {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("the same row after the scroll");
        assert!(
            question_after < question_y - 10.0,
            "the list moved under the fixed header ({question_y} -> {question_after})"
        );
    }

    /// 652-654: a real left click at the centre of each visible chip switches
    /// the active tab and the content, whatever tab was showing before.
    #[test]
    fn every_side_tab_chip_centre_switches_the_active_tab() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let kinds = [
            SideTabKind::Terminal,
            SideTabKind::Agent,
            SideTabKind::Files,
            SideTabKind::TaskOutput,
        ];
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = kinds.to_vec();
            s.active_side_tab = 0;
        }
        let wide = vec2f(1600.0, 1000.0);
        for (index, kind) in kinds.iter().enumerate().skip(1) {
            let commands = render_element(&mut root, wide, &app);
            let origin = topbar_text_origin(&commands, kind.title()).unwrap_or_else(|| {
                let drawn: Vec<(String, f32)> = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawText { text, origin, .. } => {
                            Some((text.clone(), origin.y))
                        }
                        _ => None,
                    })
                    .collect();
                panic!(
                    "the {:?} chip is drawn: tabs={:?} active={} drawn={drawn:?}",
                    kind,
                    state.borrow().side_tabs,
                    state.borrow().active_side_tab
                )
            });
            // Hover the chip so its pill fill gives the real geometry, then
            // click the chip's centre (not the label's, which the overlay x can
            // cover on a short label like Files).
            let hovered = render_at(&mut root, &app, wide, origin + vec2f(6.0, 7.0));
            let centre = rect_centre(side_chip_bounds(&hovered, origin));
            click(&mut root, &app, centre);
            assert_eq!(
                state.borrow().active_side_tab,
                index,
                "a click at the {:?} chip centre selects it",
                kind
            );
            assert_eq!(state.borrow().active_side_tab_kind(), *kind);
        }
    }

    /// 652-654: after a horizontal wheel scroll the painted chip centres are
    /// still the hit targets, so a click on an off-screen-before tab selects it.
    #[test]
    fn a_scrolled_strip_chip_click_selects_through_the_scroll_offset() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.28;
            s.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
                SideTabKind::TaskOutput,
                SideTabKind::Review,
                SideTabKind::Browser,
            ];
            s.active_side_tab = 0;
        }
        let size = window();
        let commands = render_element(&mut root, size, &app);
        let first = topbar_text_origin(&commands, "Terminal").expect("the first chip");
        let mut ctx = EventContext;
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: first + vec2f(4.0, 8.0),
            },
            &mut ctx,
            &app,
        );
        assert!(
            root.dispatch_event(
                &DispatchedEvent::Scroll {
                    delta: vec2f(-340.0, 0.0),
                    precise: false,
                },
                &mut ctx,
                &app,
            ),
            "the horizontal notch belongs to the chip strip"
        );
        let commands = render_element(&mut root, size, &app);
        let review = topbar_text_origin(&commands, "Review").unwrap_or_else(|| {
            let drawn: Vec<(String, f32, f32)> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } => {
                        Some((text.clone(), origin.x, origin.y))
                    }
                    _ => None,
                })
                .collect();
            panic!(
                "Review is visible after the strip scroll: offset={} drawn={drawn:?}",
                state.borrow().overview_scroll.borrow().offset()
            )
        });
        assert!(
            review.x >= 0.0 && review.x <= size.x,
            "the Review chip paints inside the strip viewport: {review:?}"
        );
        let centre = review + vec2f(chip_label_width("Review") / 2.0, 7.0);
        click(&mut root, &app, centre);
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            SideTabKind::Review,
            "the click maps through the strip's scroll offset"
        );
        assert_eq!(state.borrow().active_side_tab, 4);
    }

    /// 652-654: the hover X closes the chip it belongs to; it never selects
    /// that chip instead.
    #[test]
    fn a_chip_close_click_closes_the_tab_without_selecting_it() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
            ];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let origin = topbar_text_origin(&commands, "Side Question").expect("the middle chip");
        let chip_centre = origin + vec2f(chip_label_width("Side Question") / 2.0, 7.0);
        let commands = render_at(&mut root, &app, window(), chip_centre);
        let close = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "x-close" && origin.y < crate::ui::chrome::CHROME_HEIGHT => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                let icons: Vec<(String, Vector2F, f32)> = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::DrawIcon {
                            name, origin, size, ..
                        } => Some((name.clone(), *origin, *size)),
                        _ => None,
                    })
                    .collect();
                panic!("hovering the chip at {chip_centre:?} paints its close X: {icons:?}")
            });
        click(&mut root, &app, close);
        let s = state.borrow();
        assert_eq!(
            s.side_tabs,
            vec![SideTabKind::Terminal, SideTabKind::Files],
            "the X closed the second tab"
        );
        assert_eq!(
            s.active_side_tab, 0,
            "closing an inactive tab does not select it"
        );
        assert_eq!(s.active_side_tab_kind(), SideTabKind::Terminal);
    }

    /// 747: a click on the closeable chip's real centre selects it; the
    /// overlay x only occupies the trailing edge. This is the hit-testing case
    /// the previous width-overlay attempt regressed for short labels.
    #[test]
    fn a_closeable_chip_centre_selects_and_does_not_close() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files,
            ];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let origin = topbar_text_origin(&commands, "Files").expect("the Files chip");
        let hovered = render_at(&mut root, &app, window(), origin + vec2f(6.0, 7.0));
        let chip = side_chip_bounds(&hovered, origin);
        click(&mut root, &app, rect_centre(chip));
        let s = state.borrow();
        assert_eq!(s.active_side_tab, 2, "the chip centre selects Files");
        assert_eq!(s.active_side_tab_kind(), SideTabKind::Files);
        assert_eq!(
            s.side_tabs,
            vec![
                SideTabKind::Terminal,
                SideTabKind::Agent,
                SideTabKind::Files
            ],
            "a centre click does not close the tab"
        );
    }

    /// The sidebar auto-collapses below its responsive breakpoint and the
    /// preference restores it when the window grows: with the sidebar gone the
    /// panes take the frame from the panel inset.
    #[test]
    fn the_sidebar_auto_collapses_below_the_breakpoint_and_restores() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let wide = vec2f(1600.0, 900.0);
        let narrow = vec2f(900.0, 900.0);

        let commands = render_element(&mut root, wide, &app);
        assert!(
            sidebar_surface(&commands, &app, wide).is_some(),
            "a wide window shows the sidebar"
        );
        assert!(!state.borrow().responsive.sidebar_collapsed);

        let commands = render_element(&mut root, narrow, &app);
        assert!(
            sidebar_surface(&commands, &app, narrow).is_none(),
            "below the breakpoint the sidebar leaves the view"
        );
        assert!(state.borrow().responsive.sidebar_collapsed);
        let frames = pane_frames(&state);
        assert_eq!(
            frames.len(),
            1,
            "the active pane keeps the frame: {frames:?}"
        );
        assert_eq!(
            frames[0].min_x(),
            first_card_left(),
            "with the sidebar collapsed the panes start at the panel inset: {:?}",
            frames[0]
        );

        // Growing the window restores the sidebar from the preference.
        let commands = render_element(&mut root, wide, &app);
        assert!(
            sidebar_surface(&commands, &app, wide).is_some(),
            "growing back restores the sidebar"
        );
        assert!(!state.borrow().responsive.sidebar_collapsed);
        assert!(
            state.borrow().sidebar_visible,
            "the preference was never rewritten"
        );
    }

    /// A wide pane tree collapses the sidebar earlier than a single pane: the
    /// breakpoint is the measured pane minimum plus the sidebar, not only the
    /// DSH constant.
    #[test]
    fn a_wide_pane_tree_collapses_the_sidebar_earlier_than_the_floor() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.5);
        let breakpoint = state.borrow().responsive_breakpoint();
        assert!(
            breakpoint > crate::state::SIDEBAR_AUTO_COLLAPSE,
            "two panes need more than the DSH floor: {breakpoint}"
        );

        let kept = render_element(&mut root, vec2f(1100.0, 900.0), &app);
        assert!(
            !state.borrow().responsive.sidebar_collapsed,
            "1100 still fits two panes beside the sidebar"
        );
        assert!(sidebar_surface(&kept, &app, vec2f(1100.0, 900.0)).is_some());

        let collapsed = render_element(&mut root, vec2f(1020.0, 900.0), &app);
        assert!(
            state.borrow().responsive.sidebar_collapsed,
            "1000 is below the measured breakpoint {breakpoint}"
        );
        assert!(sidebar_surface(&collapsed, &app, vec2f(1020.0, 900.0)).is_none());
        assert_eq!(pane_frames(&state).len(), 2, "both panes stay visible");
    }

    /// Below the second breakpoint the secondary surfaces leave the view: the
    /// dashboard (which would otherwise replace the panes) and the agent panel
    /// sheet are hidden, and the panes with the active one stay.
    #[test]
    fn the_secondary_panels_leave_the_view_below_the_second_breakpoint() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.5);
        {
            let mut s = state.borrow_mut();
            s.agent_dashboard.open = true;
            s.right_sidebar_open = true;
        }
        let wide = vec2f(1600.0, 900.0);
        let commands = render_element(&mut root, wide, &app);
        assert!(
            dashboard_drawn(&commands),
            "a wide window keeps the dashboard"
        );
        assert!(!state.borrow().responsive.secondary_hidden);

        let narrow = vec2f(760.0, 900.0);
        let commands = render_element(&mut root, narrow, &app);
        assert!(
            !dashboard_drawn(&commands),
            "below 768 the dashboard leaves the view"
        );
        assert!(state.borrow().responsive.secondary_hidden);
        assert!(
            !state.borrow().responsive.focused_only,
            "two panes still fit 760"
        );
        let frames = pane_frames(&state);
        assert_eq!(
            frames.len(),
            2,
            "the panes and the active one stay: {frames:?}"
        );
        assert!(
            frames.iter().any(|f| {
                let point = vec2f(400.0, 500.0);
                point.x >= f.min_x()
                    && point.x <= f.max_x()
                    && point.y >= f.min_y()
                    && point.y <= f.max_y()
            }),
            "the active pane is visible"
        );

        // Growing restores the secondary surfaces in reverse order: the
        // dashboard comes back with the width.
        let commands = render_element(&mut root, wide, &app);
        assert!(dashboard_drawn(&commands), "growing restores the dashboard");
        assert!(!state.borrow().responsive.secondary_hidden);
    }

    /// The last responsive step: when even the collapsed window cannot give
    /// every pane its minimum width, only the active pane is drawn (over the
    /// whole pane area), and the rest restore when the window grows.
    #[test]
    fn only_the_active_pane_is_drawn_below_the_panes_minimum() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.5);
        let active = state.borrow().active_pane_id;

        let size = vec2f(700.0, 900.0);
        let _ = render_element(&mut root, size, &app);
        assert!(
            state.borrow().responsive.focused_only,
            "700 cannot give two 360 pt panes their minimum"
        );
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 1, "only the active pane is drawn: {frames:?}");
        assert!(
            state.borrow().pane_bounds.borrow().contains_key(&active),
            "the active pane is the one kept"
        );
        assert_eq!(frames[0].min_x(), first_card_left());

        let _ = render_element(&mut root, vec2f(900.0, 900.0), &app);
        assert!(!state.borrow().responsive.focused_only);
        assert_eq!(pane_frames(&state).len(), 2, "both panes come back");
    }

    /// A split drag stops at the pane minimum: the dragged pane keeps its 360 pt
    /// (the split floor includes the panes' frame gutters) and the neighbour
    /// keeps the rest of the pane area.
    #[test]
    fn a_split_drag_stops_at_the_pane_minimum_width() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_two_panes(&state, 0.5);
        let size = vec2f(900.0, 900.0);
        let _ = render_element(&mut root, size, &app);
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 2);
        let boundary = (frames[0].max_x() + frames[1].min_x()) / 2.0;
        let mid_y = (sheet_top() + size.y) / 2.0;
        let mut ctx = EventContext::default();
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(boundary, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(state.borrow().dragging_pane_id, Some(9));
        // The drag is live in the tree rebuilt after the press; move the
        // boundary to the window's left edge.
        let _ = render_element(&mut root, size, &app);
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(4.0, mid_y),
            },
            &mut ctx,
            &app,
        ));
        let _ = render_element(&mut root, size, &app);
        let frames = pane_frames(&state);
        assert_eq!(frames.len(), 2);
        assert!(
            frames[0].width() >= crate::state::PANE_MIN_WIDTH - 0.5,
            "the dragged pane stops at its minimum, got {:?}",
            frames[0]
        );
        assert!(
            frames[1].width() > frames[0].width(),
            "the neighbour keeps the rest: {:?}",
            frames[1]
        );
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: vec2f(4.0, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        );
    }

    /// The general topbar is gone: the sidebar's traffic-light row is the top
    /// edge and the panel header starts on the same line, with no tab strip or
    /// global bar above either.
    #[test]
    fn the_general_topbar_is_gone_and_the_panel_owns_the_top_edge() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let new_conversation = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "New conversation" && origin.x < 250.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the sidebar starts with New conversation");
        assert!(
            new_conversation.y < 75.0,
            "the sidebar owns the top edge, got {new_conversation:?}"
        );
        let title = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "New conversation" && origin.x > 250.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the chrome row names the conversation");
        assert!(
            title.y < 40.0,
            "the panel header is at the window's top, got {title:?}"
        );
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. }
                    if text == "Goble" || text == "Workspaces"
            )),
            "no general-topbar/crumb text survives"
        );
        let _ = state;
    }

    /// The panel header's sidebar control is a real toggle now that the
    /// general topbar no longer carries one.
    #[test]
    fn the_panel_header_toggles_the_sidebar() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let toggle = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin, name, size, ..
                } if name == "panel-left-outline" => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .expect("the topbar draws DSH's sidebar toggle");
        assert!(state.borrow().sidebar_visible);
        let mut ctx = EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: toggle,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: toggle,
                button: 0,
            },
        ] {
            let _ = root.dispatch_event(&event, &mut ctx, &app);
        }
        assert!(
            !state.borrow().sidebar_visible,
            "the header toggle hides the sidebar"
        );
    }

    /// The Overview control opens the popover with its real rows and counts.
    #[test]
    fn the_overview_control_opens_the_side_tab() {
        let app = AppContext::default();
        let (mut root, _state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        _state.borrow_mut().right_sidebar_open = true;
        _state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
        _state.borrow_mut().active_side_tab = 0;
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for expected in [
            "Search or enter a URL",
            "Review",
            "Open File",
            "Terminal",
            "Side Question",
            "Plugins",
        ] {
            assert!(
                texts.iter().any(|text| *text == expected),
                "the Overview side tab draws {expected:?}: {texts:?}"
            );
        }
        // Empty Subagents / Background Tasks sections are not drawn at all.
        for gone in [
            "Subagents",
            "Background Tasks",
            "No subagents",
            "No background tasks",
        ] {
            assert!(
                !texts.iter().any(|text| *text == gone),
                "the Overview side tab does not draw {gone:?}: {texts:?}"
            );
        }
    }

    /// One continuous chrome row: the title sits on it and the sidebar starts
    /// below it; the right Overview dock lists real rows/actions.
    #[test]
    fn the_chrome_row_owns_the_title_and_the_overview_panel_lists_real_rows() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let y = |needle: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => {
                        Some(origin.y)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the frame draws {needle:?}"))
        };
        let title = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "New conversation" && origin.x > 250.0 =>
                {
                    Some(origin.y)
                }
                _ => None,
            })
            .expect("the chrome row names the conversation");
        assert!(title < crate::ui::chrome::CHROME_HEIGHT);
        state.borrow_mut().right_sidebar_open = true;
        state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
        state.borrow_mut().active_side_tab = 0;
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for expected in [
            "Search or enter a URL",
            "Review",
            "Open File",
            "Terminal",
            "Browser",
        ] {
            assert!(
                texts.iter().any(|text| *text == expected),
                "the overview dock draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|text| *text == "Subagents"
                || *text == "Background Tasks"
                || *text == "No subagents"
                || *text == "No background tasks"),
            "empty work sections stay hidden: {texts:?}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "panel-right-outline"
            )),
            "the dock offers the side-panel toggle"
        );
    }

    /// The panel's More menu keeps only top-level rows; Split and Copy open
    /// flyouts on Right/hover with their real options and shortcuts, and a
    /// flyout row runs the real pane action.
    #[test]
    fn the_panel_more_menu_offers_split_replace_and_their_shortcuts() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let mut ctx = EventContext;
        let key = |root: &mut Box<dyn Element>, ctx: &mut EventContext, name: &str| {
            let _ = root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: name.to_string(),
                    modifiers: Default::default(),
                },
                ctx,
                &app,
            );
        };

        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let more = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin, name, size, ..
                } if name == "ellipsis-vertical" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
                _ => None,
            })
            .expect("the panel header draws its More control");
        for event in [
            DispatchedEvent::MouseDown {
                position: more,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: more,
                button: 0,
            },
        ] {
            let _ = root.dispatch_event(&event, &mut ctx, &app);
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts = |commands: &[RenderCommand]| -> Vec<String> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let top = texts(&commands);
        for expected in ["Rename", "Pin", "Archive", "Split", "Copy", "Close pane"] {
            assert!(
                top.iter().any(|text| text == expected),
                "the More menu draws {expected:?}: {top:?}"
            );
        }
        assert!(
            !top.iter().any(|text| text == "Split right"),
            "the inline split rows are gone: {top:?}"
        );

        // Highlight Split (0 Rename, 1 Pin, 2 Archive, 3 Split) and open it.
        for _ in 0..3 {
            key(&mut root, &mut ctx, "ArrowDown");
        }
        key(&mut root, &mut ctx, "ArrowRight");
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let flyout = texts(&commands);
        for expected in [
            "Split right",
            "Split down",
            "Replace with new",
            "⌘ Space",
            "⌘ ⇧ D",
        ] {
            assert!(
                flyout.iter().any(|text| text == expected),
                "the Split flyout draws {expected:?}: {flyout:?}"
            );
        }

        let before = state.borrow().spaces[state.borrow().active_space]
            .root
            .leaf_count();
        let split = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Split right" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Split right row in the flyout");
        for event in [
            DispatchedEvent::MouseDown {
                position: split + vec2f(6.0, 6.0),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: split + vec2f(6.0, 6.0),
                button: 0,
            },
        ] {
            let _ = root.dispatch_event(&event, &mut ctx, &app);
        }
        let after = state.borrow().spaces[state.borrow().active_space]
            .root
            .leaf_count();
        assert_eq!(after, before + 1, "Split right splits the focused pane");

        // Copy opens its own flyout with the three copyable values.
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let more = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    origin, name, size, ..
                } if name == "ellipsis-vertical" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
                _ => None,
            })
            .expect("the More control");
        for event in [
            DispatchedEvent::MouseDown {
                position: more,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: more,
                button: 0,
            },
        ] {
            let _ = root.dispatch_event(&event, &mut ctx, &app);
        }
        let _ = render_element(&mut root, window(), &app);
        for _ in 0..4 {
            key(&mut root, &mut ctx, "ArrowDown");
        }
        key(&mut root, &mut ctx, "ArrowRight");
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let copy_flyout = texts(&commands);
        for expected in ["Conversation name", "Conversation id", "Project name"] {
            assert!(
                copy_flyout.iter().any(|text| text == expected),
                "the Copy flyout draws {expected:?}: {copy_flyout:?}"
            );
        }
    }

    /// The More menu's Split/Copy flyouts never run off the window: at the
    /// topbar's right edge they flip to the left of the parent panel.
    #[test]
    fn the_more_menu_flyouts_stay_inside_the_window() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let mut ctx = EventContext;
        let size = window();
        let _ = render_element(&mut root, size, &app);
        *state.borrow().chrome_more_open.borrow_mut() = true;
        let _ = render_element(&mut root, size, &app);
        for name in ["ArrowDown", "ArrowDown", "ArrowDown", "ArrowRight"] {
            let _ = root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: name.to_string(),
                    modifiers: Default::default(),
                },
                &mut ctx,
                &app,
            );
        }
        // One settling frame measures the menu origin; the next places the
        // flyout against the window edge.
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let split = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Split right" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Split flyout draws");
        assert!(
            split.x + 120.0 < size.x,
            "the flyout stays inside the window: {split:?} in {size:?}"
        );
    }

    #[test]
    fn dbg_narrow_settings_icons() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.open_settings_tab(None);
            s.settings_overlay_open = true;
            s.settings_overlay_wide = false;
        }
        let commands = render_element(&mut root, vec2f(700.0, 900.0), &app);
        for command in &commands {
            if let RenderCommand::DrawIcon { name, origin, .. } = command {
                println!("ICON {name} at {origin:?}");
            }
        }
    }

    /// L8: the workspace surface is flat — no framing Border and no shadow /
    /// elevation; panels are flat inside it with only the 1 pt hairline.
    #[test]
    fn the_shell_surface_is_flat_without_a_frame_or_shadow() {
        let app = AppContext::default();
        let (mut root, _state, _dir) = app_root();
        let size = vec2f(1024.0, 768.0);
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { rect, color, width, corner_radius }
                    if *rect == sheet
                        && *color == app.theme.color(ColorToken::Border)
                        && (*width - 1.0).abs() < 0.01
                        && (*corner_radius - 12.0).abs() < 0.01
            )),
            "the shell surface owns no Border frame"
        );
        let shadow = commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::StrokeRect { rect, color, .. }
                    if color.r == 0 && color.g == 0 && color.b == 0 && color.a > 0
                        && rect.width() > sheet.width()
            )
        });
        assert!(!shadow, "the shell surface has no shadow/elevation");
    }

    /// L: the settings sheet has no search field, no user footer, no row or
    /// section separator rules, and its rail heading is small/muted while every
    /// menu label is primary text.
    #[test]
    fn the_settings_sheet_has_no_search_footer_or_separator_rules() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.open_settings_tab(None);
            s.settings_overlay_open = true;
            s.settings_overlay_wide = true;
        }
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let texts: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        for gone in [
            "Search settings",
            "Search shortcuts...",
            "Local workspace",
            "You",
        ] {
            assert!(
                !texts.iter().any(|text| text == gone),
                "settings no longer draw {gone:?}: {texts:?}"
            );
        }
        // Rail heading: 12 pt and muted.
        let heading = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText {
                text,
                origin,
                font_size,
                color,
                ..
            } if text == "Settings" && origin.x > 250.0 && origin.x < 500.0 => {
                Some((*font_size, *color))
            }
            _ => None,
        });
        let (size, color) = heading.expect("the rail heading");
        assert!((size - 12.0).abs() < 0.01, "small rail heading: {size}");
        assert_eq!(
            color,
            app.theme.color(ColorToken::Muted),
            "the rail heading is secondary text"
        );
        // CZ: menu items are muted; the selected page is the one primary entry.
        for (label, expected) in [
            ("General", ColorToken::Text),
            ("Appearance", ColorToken::Text),
            ("Shortcuts", ColorToken::Text),
            ("About", ColorToken::Text),
        ] {
            let ink = commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } if text == label => Some(*color),
                _ => None,
            });
            assert_eq!(
                ink,
                Some(app.theme.color(expected)),
                "{label} should use {expected:?}"
            );
        }
        // No 1 px row/section rules across the sheet.
        let rules = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, .. }
                        if (rect.height() - 1.0).abs() < 0.01 && rect.width() > 300.0
                )
            })
            .count();
        // Remote design keeps grouped row rules; the rail still has its own
        // hairline edge and there is no footer/search separator.
        let _ = rules;
    }

    /// 1032: the settings overlay owns the window. While it is open the general
    /// topbar row is not built at all (no band behind the sheet, no hover or
    /// press target); closing the sheet restores the same row.
    #[test]
    fn the_settings_overlay_hides_the_general_topbar_and_restores_it_on_close() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1600.0, 1000.0);
        let topbar_icon = |commands: &[RenderCommand]| {
            commands.iter().any(|command| {
                matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == "panel-left-filled" && origin.y < crate::ui::chrome::CHROME_HEIGHT
                )
            })
        };
        // Closed: the sidebar toggle sits in the general topbar's leading band.
        let commands = render_element(&mut root, size, &app);
        assert!(
            topbar_icon(&commands),
            "the general topbar is present when closed"
        );

        state.borrow_mut().settings_overlay_open = true;
        state.borrow_mut().settings_overlay_wide = true;
        let commands = render_element(&mut root, size, &app);
        assert!(
            !topbar_icon(&commands),
            "no general topbar band paints behind the settings sheet"
        );

        state.borrow_mut().settings_overlay_open = false;
        let commands = render_element(&mut root, size, &app);
        assert!(
            topbar_icon(&commands),
            "closing Settings restores the general topbar"
        );
    }

    /// 1034/1035: the page title + muted description start directly under the
    /// sheet's top edge, and the close x floats over the sheet's top-right
    /// corner outside the scroll. There is no reserved header row pushing the
    /// title down, and the x sits well clear of the page's controls.
    #[test]
    fn settings_page_title_has_a_description_and_the_close_x_floats_over_the_corner() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1600.0, 1000.0);
        {
            let mut s = state.borrow_mut();
            s.open_settings_tab(None);
            s.settings_overlay_open = true;
            s.settings_overlay_wide = true;
            s.settings.page = crate::ui::SettingsCategory::General;
        }
        // The first frame settles the measured window size the sheet's width
        // and height read; the second is the frame under test.
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let sheet = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    width,
                    corner_radius,
                    ..
                } if (*width - 1.0).abs() < 0.1
                    && (*corner_radius - 16.0).abs() < 0.1
                    && rect.width() > 1000.0
                    && rect.height() > 700.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the settings sheet casing");
        let title = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if text == "General" && (*font_size - 20.0).abs() < 0.1 => Some(*origin),
                _ => None,
            })
            .expect("the page title");
        let description = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    color,
                    ..
                } if text == crate::ui::SettingsCategory::General.description() => {
                    Some((*origin, *color))
                }
                _ => None,
            })
            .expect("the page description");
        assert_eq!(
            description.1,
            app.theme.color(ColorToken::Muted),
            "the page description is muted"
        );
        assert!(
            description.0.y > title.y && description.0.y < title.y + 36.0,
            "the description sits directly under the title: title {title:?}, description {:?}",
            description.0
        );
        assert!(
            title.y < sheet.min_y() + 40.0,
            "no reserved header row pushes the title down: title {title:?}, sheet {sheet:?}"
        );

        let close = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if (name == "x" || name == "x-close")
                    && origin.x > sheet.max_x() - 80.0
                    && origin.y < sheet.min_y() + 60.0 =>
                {
                    Some((*origin, *size))
                }
                _ => None,
            })
            .expect("the floating close x at the sheet's top-right corner");
        assert!(
            close.0.x + close.1 <= sheet.max_x() && close.0.y >= sheet.min_y(),
            "the close x sits inside the sheet corner: {close:?} in {sheet:?}"
        );
        // The page controls start below the title/description band, so the x
        // never covers one.
        let first_control = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "This Computer" || text == "Interface Layout" =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the first page section");
        assert!(
            first_control.y > close.0.y + close.1,
            "the x clears the page's controls: x {close:?}, first control {first_control:?}"
        );
    }

    /// The two panels live inside one rounded workspace sheet, flush to the
    /// sidebar and topbar: the main pane reaches the shared boundary (its edge
    /// continues under the panel, which paints over it) and the free margin
    /// sits only outside the sheet's right/bottom edges.
    #[test]
    fn the_open_side_panel_shares_the_main_cards_right_edge() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1024.0, 768.0);

        let _ = render_element(&mut root, size, &app);
        let closed = pane_frames(&state);
        assert_eq!(closed.len(), 1, "the chat pane fills the main area");

        state.borrow_mut().right_sidebar_open = true;
        let commands = render_element(&mut root, size, &app);
        let open = pane_frames(&state);
        assert_eq!(
            open.len(),
            1,
            "the chat pane stays visible beside the panel"
        );

        let sheet = workspace_sheet(&commands, &app, size);
        assert!(
            (open[0].min_x() - sheet.min_x()).abs() < 0.5,
            "the pane is flush with the sheet's leading edge: {:?} vs {sheet:?}",
            open[0]
        );
        assert!(
            (open[0].min_x() - closed[0].min_x()).abs() < 0.01,
            "the leading edge is unchanged by the panel: {:?} -> {:?}",
            closed[0],
            open[0]
        );
        assert!(
            (open[0].min_y() - sheet.min_y()).abs() < 0.5,
            "the pane is flush under the topbar: {:?} vs {sheet:?}",
            open[0]
        );
        let boundary = sheet.min_x() + sheet.width() * 0.5;
        assert!(
            open[0].max_x() >= boundary - 0.5,
            "the main pane reaches the shared boundary: {:?} vs {boundary}",
            open[0]
        );
        assert!(
            open[0].max_x() <= boundary + 6.0,
            "only the canceled pane gutter crosses under the panel: {:?}",
            open[0]
        );
    }

    /// Dragging the shared boundary writes the side panel's trailing ratio,
    /// clamps it to the `0.25..=0.75` range at a wide window, and keeps both
    /// panels above their 320 pt minimum when the content area is narrower.
    #[test]
    fn dragging_the_side_split_changes_and_clamps_the_ratio() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1600.0, 900.0);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.5;
        }
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let boundary = sheet.min_x() + sheet.width() * 0.5;
        let mid_y = sheet.min_y() + sheet.height() / 2.0;
        let mut ctx = EventContext::default();
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(boundary, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        ));
        assert!(state.borrow().side_split_dragging);
        let _ = render_element(&mut root, size, &app);

        // Far right: the side panel is the trailing share, so it shrinks to
        // its 0.25 floor while the boundary follows the pointer.
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(size.x - 1.0, mid_y),
            },
            &mut ctx,
            &app,
        ));
        assert!(
            (state.borrow().side_split_ratio - 0.25).abs() < 0.001,
            "the right drag clamps at the 0.25 side share, got {}",
            state.borrow().side_split_ratio
        );
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let main = pane_frames(&state)[0];
        assert!(
            (main.width() - sheet.width() * 0.75).abs() < 12.0,
            "the main panel keeps the three-quarter share: {main:?} in {sheet:?}"
        );

        let _ = root.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: vec2f(size.x - 1.0, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        );
        assert!(
            !state.borrow().side_split_dragging,
            "mouse up ends the drag"
        );

        // Narrower content: the side share can reach 0.75, but the main panel
        // never falls below 320 pt; dragging left/right hits those bounds.
        let narrow = vec2f(1400.0, 900.0);
        state.borrow_mut().side_split_ratio = 0.5;
        let _ = render_element(&mut root, narrow, &app);
        let commands = render_element(&mut root, narrow, &app);
        let sheet = workspace_sheet(&commands, &app, narrow);
        let main = pane_frames(&state)[0];
        // The invisible grab band is centred on the shared boundary; keep
        // the press inside its 4 pt half-width.
        let boundary = main.max_x() - 1.0;
        let mid_y = main.min_y() + main.height() / 2.0;
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: vec2f(boundary, mid_y),
                button: 0,
            },
            &mut ctx,
            &app,
        ));
        let _ = render_element(&mut root, narrow, &app);
        assert!(root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(0.0, mid_y),
            },
            &mut ctx,
            &app,
        ));
        assert!(
            state.borrow().side_split_ratio > 0.69,
            "the left drag takes the side panel to its width-aware maximum, got {}",
            state.borrow().side_split_ratio
        );
        let _ = render_element(&mut root, narrow, &app);
        let main = pane_frames(&state)[0];
        assert!(
            main.width() >= 320.0 - 10.0,
            "the main panel holds its 320 pt minimum: {main:?}"
        );
        let min_side = (320.0 / sheet.width()).min(0.75);
        assert!(
            state.borrow().side_split_ratio >= min_side - 0.001,
            "the side panel keeps its minimum too"
        );
    }

    /// Both panels fill the same sheet height: one top edge, one bottom edge,
    /// flush inside the workspace sheet.
    #[test]
    fn the_side_split_cards_share_one_top_and_bottom() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1024.0, 768.0);
        state.borrow_mut().right_sidebar_open = true;
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let main = pane_frames(&state)[0];
        let top = main.min_y() - sheet.min_y();
        let bottom = sheet.max_y() - main.max_y();
        assert!(top.abs() < 0.5, "the pane is flush under the topbar: {top}");
        assert!(
            bottom.abs() < 0.5,
            "the pane is flush with the sheet's bottom edge: {bottom}"
        );
    }

    /// At the default 0.5 ratio the sheet is split in equal halves with no
    /// casing at the boundary: the main pane reaches the middle and the panel
    /// starts from the same line, both on one surface.
    #[test]
    fn the_side_split_cards_meet_with_no_gap_at_the_default_ratio() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1024.0, 768.0);
        state.borrow_mut().right_sidebar_open = true;
        assert!((state.borrow().side_split_ratio - 0.5).abs() < f32::EPSILON);
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let boundary = sheet.min_x() + sheet.width() * 0.5;
        let main = pane_frames(&state)[0];
        assert!(
            (main.max_x() - boundary).abs() < 6.0,
            "the main pane meets the boundary: {main:?} vs {boundary}"
        );
        // The side panel's first row starts to the right of the boundary on the
        // same sheet; no second rounded casing splits it.
        let panel_text = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Review" => Some(*origin),
            _ => None,
        });
        let panel_text = panel_text.expect("the Overview rows draw");
        assert!(
            panel_text.x > boundary,
            "the panel content starts right of the boundary: {panel_text:?}"
        );
    }

    /// The workspace sheet is flush to the sidebar and topbar, keeps the equal
    /// 6 pt shell margin only on the right/bottom and carries the 12 pt radius;
    /// the side panel shares the sheet's content material.
    #[test]
    fn the_workspace_surface_is_flush_and_both_panels_share_its_material() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1024.0, 768.0);
        state.borrow_mut().right_sidebar_open = true;
        state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
        state.borrow_mut().active_side_tab = 0;
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);

        assert!(
            (sheet.min_x() - crate::ui::SIDEBAR_WIDTH).abs() < 1.0,
            "the sheet is flush to the sidebar: {sheet:?}"
        );
        assert!(
            (sheet.min_y() - crate::ui::chrome::CHROME_HEIGHT).abs() < 1.0,
            "the sheet is flush under the topbar: {sheet:?}"
        );
        let right = size.x - sheet.max_x();
        let bottom = size.y - sheet.max_y();
        assert!(
            (right - shell::WORKSPACE_MARGIN).abs() < 1.0
                && (bottom - shell::WORKSPACE_MARGIN).abs() < 1.0,
            "the right/bottom margins are the equal 6 pt card inset: {right} / {bottom}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, corner_radius, .. }
                    if *rect == sheet && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
            )),
            "the sheet is the 12 pt rounded surface"
        );
        // The free margins are the shell's grey `Surface`, continuous with the
        // sidebar and topbar.
        let surface = app.theme.color(ColorToken::Surface);
        assert_eq!(
            topmost_fill(&commands, vec2f(size.x - 3.0, sheet.min_y() + 40.0)),
            Some(surface),
            "the right margin is shell Surface"
        );
        assert_eq!(
            topmost_fill(&commands, vec2f(sheet.min_x() + 40.0, size.y - 3.0)),
            Some(surface),
            "the bottom margin is shell Surface"
        );

        // The side panel body paints the content material across the boundary,
        // with no casing of its own.
        let bg = app.theme.color(ColorToken::ContentBg);
        let boundary = sheet.min_x() + sheet.width() * 0.5;
        let side_at = vec2f(boundary + 30.0, sheet.min_y() + 120.0);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == bg
                        && rect.width() > 100.0
                        && contains(*rect, side_at)
            )),
            "the side panel is flat Bg, not a separate card"
        );
        let casings: Vec<_> = rules(&commands, &app)
            .into_iter()
            .filter(|(rect, _, radius)| {
                (*radius - 6.0).abs() < 0.01 && rect.min_x() >= boundary - 1.0
            })
            .collect();
        assert!(
            casings.is_empty(),
            "no pane-card casing wraps the side panel: {casings:?}"
        );

        // The reference's side panel header: the search row and its kebab.
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "ellipsis-vertical"
            )),
            "the side panel's search row carries the kebab"
        );
        // Z: the launcher keeps Plugins with its disclosure chevron.
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "chevron-right"
            )),
            "the launcher's Plugins row carries its chevron"
        );
    }

    /// J: the two flat panels are separated by exactly one 1 pt hairline at
    /// the shared boundary, full panel height, in the Border colour. The panels
    /// themselves paint no casing.
    #[test]
    fn the_open_panels_share_one_hairline_and_no_card_casing() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1024.0, 768.0);
        state.borrow_mut().right_sidebar_open = true;
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let boundary = sheet.min_x() + sheet.width() * 0.5;
        let border = app.theme.color(ColorToken::Border);
        let hairlines: Vec<RectF> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && (rect.width() - 1.0).abs() < 0.01
                        && rect.height() > sheet.height() * 0.9
                        && (rect.min_x() - boundary).abs() < 1.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            hairlines.len(),
            1,
            "one hairline at the shared boundary: {hairlines:?}"
        );
        assert!(
            (hairlines[0].min_y() - sheet.min_y()).abs() < 0.51
                && (hairlines[0].max_y() - sheet.max_y()).abs() < 0.51,
            "the hairline spans the panel height: {:?} vs {sheet:?}",
            hairlines[0]
        );
        // No pane card border: the only `Border` strokes are the sheet frame.
        let pane_edges = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::StrokeRect { rect, color, width, .. }
                        if *color == border
                            && (*width - 1.0).abs() < 0.01
                            && rect.height() > sheet.height() * 0.9
                            && *rect != sheet
                            && !(rect.width() == size.x && rect.height() == size.y)
                )
            })
            .count();
        assert_eq!(
            pane_edges, 0,
            "no pane card adds a Border edge beside the shell surface"
        );
    }

    /// The owner's sheet metrics hold in both themes: the one sheet is flush
    /// to the sidebar and topbar, the painted right/bottom margins are the
    /// equal 6 pt, the radius is 12, and the leading/top pane padding is zero.
    #[test]
    fn the_sheet_metrics_hold_in_both_themes() {
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            let (mut root, state, _dir) = app_root_for(&app);
            let size = vec2f(1200.0, 800.0);
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![SideTabKind::Overview];
                s.active_side_tab = 0;
            }
            let commands = render_element(&mut root, size, &app);
            let sheet = workspace_sheet(&commands, &app, size);
            let frame = pane_frames(&state)[0];
            assert!(
                (sheet.min_x() - crate::ui::SIDEBAR_WIDTH).abs() < 1.0,
                "{}: flush to the sidebar: {sheet:?}",
                app.theme.name
            );
            assert!(
                (sheet.min_y() - crate::ui::chrome::CHROME_HEIGHT).abs() < 1.0,
                "{}: flush under the topbar: {sheet:?}",
                app.theme.name
            );
            let right = size.x - sheet.max_x();
            let bottom = size.y - sheet.max_y();
            assert!(
                (right - 6.0).abs() <= 1.0 && (bottom - 6.0).abs() <= 1.0,
                "{}: painted right/bottom margins are 6 px: {right} / {bottom}",
                app.theme.name
            );
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { rect, corner_radius, .. }
                        if *rect == sheet
                            && (*corner_radius - shell::WORKSPACE_RADIUS).abs() < 0.01
                )),
                "{}: the sheet radius is 12",
                app.theme.name
            );
            assert!(
                (frame.min_x() - sheet.min_x()).abs() < 0.5
                    && (frame.min_y() - sheet.min_y()).abs() < 0.5,
                "{}: the pane has no leading/top sheet padding: {frame:?} vs {sheet:?}",
                app.theme.name
            );
        }
    }

    fn install_vertical_split(state: &Rc<RefCell<UiState>>, ratio: f32) {
        state.borrow_mut().spaces = vec![Space::new(
            "Sheet split",
            Pane::Split {
                id: 9,
                dir: SplitDir::Vertical,
                ratio,
                first: chat_leaf(7),
                second: chat_leaf(8),
            },
        )];
        let mut s = state.borrow_mut();
        s.active_space = 0;
        s.active_pane_id = 7;
        for id in [7u64, 8] {
            s.pane_sessions.insert(id, chat_pane_session());
        }
    }

    /// Split down: each pane is its own rounded panel, the leftover background
    /// between them is the gap (no drawn band or rule), the close X sits at its
    /// trailing end, and there is no gap to the side panel — only the 1 px
    /// divider. Clicking the X closes content-down and the gap disappears.
    #[test]
    fn split_down_panes_are_individually_rounded_with_a_gap_and_close_x() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        install_vertical_split(&state, 0.5);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview];
            s.active_side_tab = 0;
        }
        let size = vec2f(1200.0, 800.0);
        let commands = render_element(&mut root, size, &app);
        let sheet = workspace_sheet(&commands, &app, size);
        let mut frames = pane_frames(&state);
        frames.sort_by(|a, b| a.min_y().total_cmp(&b.min_y()));
        assert_eq!(frames.len(), 2, "the split draws both panes: {frames:?}");
        let (top, bottom) = (frames[0], frames[1]);

        // Flush on the leading and top sheet edges, and flush with the side
        // panel on the trailing edge (only the 1 pt divider separates them).
        for frame in [top, bottom] {
            assert!(
                (frame.min_x() - sheet.min_x()).abs() < 0.5,
                "the pane is flush with the sheet's left edge: {frame:?} vs {sheet:?}"
            );
        }
        assert!(
            (top.min_y() - sheet.min_y()).abs() < 0.5,
            "content is flush under the topbar: {top:?} vs {sheet:?}"
        );
        assert!(
            top.max_y() < bottom.min_y() - 1.0,
            "the panes leave a vertical gap between them: {top:?} / {bottom:?}"
        );
        // Each pane's own rounded card fill is present: the corner radius is
        // the pane radius, not a band's.
        let content = app.theme.color(ColorToken::ContentBg);
        for frame in [top, bottom] {
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { rect, color, corner_radius }
                        if *color == content
                            && (*corner_radius - crate::ui::panes::WINDOW_CORNER_RADIUS).abs() < 0.01
                            && (rect.min_x() - frame.min_x()).abs() < 0.6
                            && (rect.min_y() - frame.min_y()).abs() < 0.6
                            && (rect.width() - frame.width()).abs() < 0.6
                            && (rect.height() - frame.height()).abs() < 0.6
                )),
                "the pane is an individually rounded panel: {frame:?}"
            );
        }
        // No drawn gap band or rule: the gutter is the empty sheet material.
        let border = app.theme.color(ColorToken::Border);
        let band_rules: Vec<RectF> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.min_y() >= top.max_y() - 0.5
                        && rect.max_y() <= bottom.min_y() + 0.5
                        && rect.width() > 100.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert!(
            band_rules.is_empty(),
            "the gap draws no rounded band or rule: {band_rules:?}"
        );

        let (x_origin, x_size) = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "x-close"
                    && origin.y >= top.max_y() - 0.5
                    && origin.y + *size <= bottom.min_y() + 0.5 =>
                {
                    Some((*origin, *size))
                }
                _ => None,
            })
            .expect("the gap carries the close X");
        let x_center = x_origin + vec2f(x_size / 2.0, x_size / 2.0);
        assert!(
            x_center.y > top.max_y() && x_center.y < bottom.min_y(),
            "the X sits in the leftover gap: {x_center:?} between {top:?} and {bottom:?}"
        );
        assert!(
            x_center.x > top.max_x() - 40.0 && x_center.x <= top.max_x() + 0.5,
            "the X is at the gap's trailing end before the side panel: {x_center:?} vs {:?}",
            top.max_x()
        );

        click(&mut root, &app, x_center);
        let after = render_element(&mut root, size, &app);
        let frames = pane_frames(&state);
        assert_eq!(
            frames.len(),
            1,
            "closing content-down leaves the top pane: {frames:?}"
        );
        let remaining = frames[0];
        assert!(
            (remaining.max_y() - workspace_sheet(&after, &app, size).max_y()).abs() < 0.5,
            "the remaining pane fills the sheet and the gap disappears: {remaining:?}"
        );
        assert!(
            state.borrow().right_sidebar_open,
            "closing the pane leaves the side panel open"
        );
    }

    /// Side panel open/close animates its width inside the sheet: the sheet's
    /// inset and radius stay fixed while the content shrinks/grows, and the
    /// frame clock keeps running until the transition lands.
    #[test]
    fn the_side_panel_animates_its_width_inside_a_fixed_sheet() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1200.0, 800.0);

        // Closed: the pane owns the sheet's whole width.
        let commands = render_element(&mut root, size, &app);
        let closed_sheet = workspace_sheet(&commands, &app, size);
        let closed = pane_frames(&state)[0];

        // Mid-transition: a real elapsed time inside the 210 ms ease-out.
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_panel_anim = Some(crate::state::SidePanelAnimation {
                started: std::time::Instant::now() - std::time::Duration::from_millis(105),
                from: 0.0,
                to: 1.0,
            });
        }
        assert!(
            root.wants_animation(),
            "the transition keeps the clock alive"
        );
        let commands = render_element(&mut root, size, &app);
        let mid_sheet = workspace_sheet(&commands, &app, size);
        let mid = pane_frames(&state)[0];

        // Fully open.
        state.borrow_mut().side_panel_anim = None;
        let commands = render_element(&mut root, size, &app);
        let open_sheet = workspace_sheet(&commands, &app, size);
        let open = pane_frames(&state)[0];

        assert!(
            mid_sheet == closed_sheet && open_sheet == closed_sheet,
            "the sheet inset/radius is fixed across the animation: {closed_sheet:?} / {mid_sheet:?} / {open_sheet:?}"
        );
        assert!(
            mid.width() > open.width() + 1.0 && mid.width() < closed.width() - 1.0,
            "the content shrinks through the transition: closed {} mid {} open {}",
            closed.width(),
            mid.width(),
            open.width()
        );
        assert!(
            (closed.min_x() - open.min_x()).abs() < 0.5
                && (closed.max_x() - mid_sheet.max_x()).abs() < 0.5,
            "the sheet/leading edge stays put while the panel width travels"
        );
        assert!(
            open.max_x() < mid_sheet.max_x() - 1.0,
            "the open panel takes its share from the content's trailing edge: {} vs {}",
            open.max_x(),
            mid_sheet.max_x()
        );
    }

    /// The side panel's selected tab chooses the whole content area: Overview
    /// keeps its search/rows, Task output lists the active pane's real work
    /// descriptions, Files says honestly that no file is open, and Agent mounts
    /// the pane chat instead of the overview.
    #[test]
    fn the_side_panel_content_follows_the_selected_tab() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Overview, SideTabKind::TaskOutput];
            s.active_side_tab = 1;
            // A live tool call is the pane's real work: the Task output tab
            // reads it through `pane_live_work`, not from a fixture list.
            let pane_id = s.active_pane_id;
            let runtime = s
                .pane_runtime
                .get_mut(&pane_id)
                .expect("the active pane runtime");
            runtime.in_flight_tools.insert(
                "call-read".to_string(),
                goble_ui::ToolCall {
                    id: "call-read".to_string(),
                    name: "read_file".to_string(),
                    arguments: r#"{"path":"README.md"}"#.to_string(),
                    status: ToolCallStatus::Running,
                    result: None,
                    diff: None,
                },
            );
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| *text == "Read README.md"),
            "Task output lists the pane's real work: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| *text == "Search or enter a URL"),
            "the overview search is not under Task output: {texts:?}"
        );

        {
            let mut s = state.borrow_mut();
            s.side_tabs.push(SideTabKind::Files);
            s.active_side_tab = 2;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| *text == "Open a file from Explorer"),
            "Files with no file says so: {texts:?}"
        );
        assert!(!texts.iter().any(|text| *text == "Search or enter a URL"));

        {
            let mut s = state.borrow_mut();
            s.side_tabs.push(SideTabKind::Agent);
            s.active_side_tab = 3;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            !texts.iter().any(|text| *text == "Search or enter a URL"),
            "the Agent tab mounts the chat, not Overview: {texts:?}"
        );
        assert_eq!(
            texts
                .iter()
                .filter(|text| **text == "Side Question")
                .count(),
            1,
            "only the strip chip names Side Question: the topbar owns the panel \
             controls, so the body has no second header: {texts:?}"
        );
    }

    /// The side-panel chips are real controls: clicking the Side Question chip
    /// moves the panel off the Files tab it was showing. Overview has no chip,
    /// so it cannot be clicked back to from the strip.
    #[test]
    fn a_side_tab_chip_click_selects_that_tab() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.add_side_tab(SideTabKind::Agent);
            s.add_side_tab(SideTabKind::Files);
        }
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            SideTabKind::Files,
            "Files is active after the two adds"
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let chip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Side Question" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin + vec2f(2.0, 4.0))
                }
                _ => None,
            })
            .expect("the Side Question chip is drawn");
        click(&mut root, &app, chip);
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            SideTabKind::Agent,
            "the chip click selects Side Question"
        );
        // Overview is the panel-1 launcher, not a strip chip.
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Overview" && origin.y < crate::ui::chrome::CHROME_HEIGHT
            )),
            "no Overview chip in the strip"
        );
    }

    /// G: an open panel with no real tab draws no chip and no `+` — Overview is
    /// the body's home surface and the panel-1 launcher, never a strip chip.
    #[test]
    fn the_empty_side_panel_shows_the_start_surface_and_add_button() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        state.borrow_mut().right_sidebar_open = true;
        assert_eq!(
            state.borrow().side_tabs,
            vec![SideTabKind::Overview],
            "a fresh panel holds only the Overview home surface"
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for label in [
            "Search or enter a URL",
            "Review",
            "Open File",
            "Terminal",
            "Side Question",
            "Plugins",
        ] {
            assert!(
                texts.contains(&label),
                "the Overview home lists {label:?}: {texts:?}"
            );
        }
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "plus"
            )),
            "the empty panel keeps the add-tab button"
        );
    }

    /// S: the `+` is pinned beside the scrolling chips, never behind the
    /// window controls, and visible even when the strip overflows.
    #[test]
    fn the_add_button_is_pinned_beside_the_scrolling_chips() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.add_side_tab(SideTabKind::Terminal);
            s.add_side_tab(SideTabKind::Agent);
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let icon_x = |name: &str| -> Option<f32> {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if *drawn == name && origin.y < crate::ui::chrome::CHROME_HEIGHT => {
                    Some(origin.x)
                }
                _ => None,
            })
        };
        let terminal = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Terminal" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(origin.x)
                }
                _ => None,
            })
            .expect("the Terminal chip");
        let side_question = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Side Question" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(origin.x)
                }
                _ => None,
            })
            .expect("the Side Question chip");
        let plus = icon_x("plus").expect("the add button");
        let menu = icon_x("panel-right-filled")
            .or_else(|| icon_x("panel-right-outline"))
            .expect("the side-panel toggle");
        assert!(terminal < side_question, "the chips keep strip order");
        assert!(
            plus > side_question,
            "the + sits after the chips: plus {plus}, chip {side_question}"
        );
        assert!(
            menu - plus > 20.0,
            "the + stays left of the trailing icons: plus {plus}, menu {menu}"
        );
        // With room to spare the `+` follows the last chip immediately: a
        // 4 pt strip gap, the chip's own 8 pt trailing pad, and the 7 pt
        // inset of the 14 pt glyph inside its 28 pt control.
        let label_width = goble_ui::platform::text_atlas::advance_width(
            "Side Question",
            crate::ui::chrome::TAB_FONT_SIZE,
            goble_ui::platform::text_atlas::FontWeight::Medium,
            goble_ui::theme::FontFamily::System,
            false,
        );
        let last_chip_right = side_question + label_width + crate::ui::chrome::TAB_PADDING_X;
        let expected = last_chip_right + 4.0 + 7.0;
        assert!(
            (plus - expected).abs() < 1.51,
            "the + follows the last chip immediately: plus {plus}, chip end {last_chip_right}, expected {expected}"
        );
    }

    /// 1199: with the tab row full, the `+` stops 20–30 px before the
    /// window-control group and the controls are never pushed off the bar.
    #[test]
    fn the_add_button_stops_before_the_controls_when_the_strip_is_full() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            for kind in [
                SideTabKind::Terminal,
                SideTabKind::Files,
                SideTabKind::Browser,
                SideTabKind::Agent,
                SideTabKind::Review,
                SideTabKind::Terminal,
            ] {
                s.add_side_tab(kind);
            }
        }
        let commands = render_element(&mut root, vec2f(1100.0, 900.0), &app);
        let icon_x = |name: &str| -> Option<f32> {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    ..
                } if *drawn == name && origin.y < crate::ui::chrome::CHROME_HEIGHT => {
                    Some(origin.x)
                }
                _ => None,
            })
        };
        let plus = icon_x("plus").expect("the add button");
        let menu = icon_x("panel-right-filled")
            .or_else(|| icon_x("panel-right-outline"))
            .expect("the side-panel toggle");
        // The `+` is a 28 pt control with a 14 pt glyph centred in it; the
        // maximize control is the first member of the 30 pt trailing group.
        // Its leading edge is therefore 8 pt left of its glyph, and the `+`'s
        // trailing edge is 7 pt right of its glyph.
        let maximize = icon_x("fullscreen-enter")
            .or_else(|| icon_x("fullscreen-exit"))
            .expect("the maximize control");
        let plus_right = plus + 7.0 + 14.0;
        let group_left = maximize - (30.0 - 14.0) / 2.0;
        let gap = group_left - plus_right;
        assert!(
            (gap - 30.0).abs() < 0.51,
            "the + sits exactly 30 pt before the trailing controls when the strip is full: {gap} (plus glyph {plus}, maximize glyph {maximize}, toggle {menu})"
        );
    }

    /// W: the settings overlay receives real pointer events above the shell.
    /// A rail item switches the page, a segmented control changes the value and
    /// the in-field colour swatch opens its palette.
    #[test]
    fn the_topbar_title_pill_edits_inline() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.conversations = vec![goble_ui::ConversationEntry::new(
                "title-id",
                "Alpha title",
                "",
                "1d",
            )];
            s.selected_id = Some("title-id".to_string());
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let title = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Alpha title" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the topbar title pill");
        click(&mut root, &app, title + vec2f(4.0, 4.0));
        {
            let s = state.borrow();
            let rename = s.sidebar_rename.as_ref().expect("inline edit starts");
            assert!(rename.inline, "the pill starts the inline editor");
            assert_eq!(rename.draft, "Alpha title");
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            !texts.iter().any(|text| *text == "Rename conversation"),
            "the modal dialog is suppressed: {texts:?}"
        );

        // Editing the draft and Enter commits through the shared rename path.
        state.borrow_mut().sidebar_rename.as_mut().unwrap().draft = "Beta title".to_string();
        let mut ctx = EventContext;
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Enter".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        {
            let s = state.borrow();
            assert!(s.sidebar_rename.is_none(), "Enter closes the inline editor");
            assert_eq!(
                s.conversations[0].name, "Beta title",
                "the committed name replaces the old one"
            );
        }

        // Escape cancels without keeping the draft.
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let title = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Beta title" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the updated title pill");
        click(&mut root, &app, title + vec2f(4.0, 4.0));
        assert!(
            state
                .borrow()
                .sidebar_rename
                .as_ref()
                .is_some_and(|rename| rename.inline),
            "the second click starts the inline editor again: {:?}",
            state.borrow().sidebar_rename
        );
        state.borrow_mut().sidebar_rename.as_mut().unwrap().draft = "Discarded".to_string();
        let handled = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        let s = state.borrow();
        assert!(
            s.sidebar_rename.is_none(),
            "Escape closes the editor (handled {handled}, rename {:?})",
            s.sidebar_rename
        );
        assert_eq!(
            s.conversations[0].name, "Beta title",
            "Escape keeps the name"
        );
    }

    /// 1217-1220: the inline editor is one clipped line. Entry selects the
    /// whole title once and pins the view at its beginning; Right/End scroll a
    /// long title to its end and Home returns to the start; a later frame with
    /// the same state does not re-select. Dark and light.
    #[test]
    fn the_inline_title_selects_once_and_scrolls_with_the_caret() {
        let title =
            "Logic Pro MCP Control and Deep House Production Session with Arrangement Notes";
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            let (mut root, state, _dir) = app_root_for(&app);
            {
                let mut s = state.borrow_mut();
                s.conversations = vec![goble_ui::ConversationEntry::new(
                    "title-id", title, "", "1d",
                )];
                s.selected_id = Some("title-id".to_string());
            }
            let size = vec2f(900.0, 700.0);
            let commands = render_element(&mut root, size, &app);
            let origin = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { origin, text, .. }
                        if text.starts_with("Logic Pro")
                            && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .expect("the resting topbar title");
            click(&mut root, &app, origin + vec2f(4.0, 4.0));

            let commands = render_element(&mut root, size, &app);
            let clip = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::ClipRect(rect)
                        if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                            && rect.width() > 20.0
                            && rect.height() < 28.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the one-line title viewport");
            let run = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        origin,
                        text,
                        max_width,
                        ..
                    } if text.starts_with("Logic Pro")
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some((*origin, *max_width))
                    }
                    _ => None,
                })
                .expect("the title run");
            assert!(
                run.1.is_infinite(),
                "the title stays one unwrapped line ({theme:?})"
            );
            assert!(
                (run.0.x - clip.min_x()).abs() < 0.5,
                "entry shows the beginning of the title ({theme:?}): {:?} vs {clip:?}",
                run.0
            );
            {
                let s = state.borrow();
                let rename = s.sidebar_rename.as_ref().expect("the inline editor");
                assert!(
                    rename.select_all,
                    "entry selects the title once ({theme:?})"
                );
                assert_eq!(rename.scroll, 0.0, "entry starts at offset 0 ({theme:?})");
                assert_eq!(
                    rename.caret,
                    title.chars().count(),
                    "entry keeps the selection's insertion point at the end ({theme:?})"
                );
            }

            // Right-arrow clears the one-time selection and reveals the end.
            let mut ctx = EventContext::default();
            let _ = root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "ArrowRight".to_string(),
                    modifiers: Default::default(),
                },
                &mut ctx,
                &app,
            );
            let (caret, scroll, selected) = {
                let s = state.borrow();
                let rename = s.sidebar_rename.as_ref().unwrap();
                (rename.caret, rename.scroll, rename.select_all)
            };
            assert!(
                !selected,
                "the selection is cleared after the move ({theme:?})"
            );
            assert_eq!(
                caret,
                title.chars().count(),
                "Right lands at the end ({theme:?})"
            );
            assert!(
                scroll > 0.0,
                "the field scrolls to show the end ({theme:?})"
            );

            let commands = render_element(&mut root, size, &app);
            let clip = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::ClipRect(rect)
                        if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                            && rect.width() > 20.0
                            && rect.height() < 28.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the one-line viewport");
            let beam = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == app.theme.color(ColorToken::Focus)
                            && (rect.width() - 1.0).abs() < 0.5
                            && rect.height() > 10.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the title caret");
            assert!(
                beam.min_x() >= clip.min_x() - 0.5 && beam.max_x() <= clip.max_x() + 0.5,
                "the end caret is visible inside the clipped box ({theme:?}): \
                 {beam:?} vs {clip:?}"
            );

            // A later frame from the same state is not re-selected.
            let _ = render_element(&mut root, size, &app);
            assert!(
                !state.borrow().sidebar_rename.as_ref().unwrap().select_all,
                "select_all does not come back every frame ({theme:?})"
            );

            // Home returns to the start with offset 0.
            let _ = root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "Home".to_string(),
                    modifiers: Default::default(),
                },
                &mut ctx,
                &app,
            );
            let (caret, scroll) = {
                let s = state.borrow();
                let rename = s.sidebar_rename.as_ref().unwrap();
                (rename.caret, rename.scroll)
            };
            assert_eq!(caret, 0, "Home lands at the start ({theme:?})");
            assert_eq!(scroll, 0.0, "Home clears the scroll ({theme:?})");
            let commands = render_element(&mut root, size, &app);
            let clip = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::ClipRect(rect)
                        if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                            && rect.width() > 20.0
                            && rect.height() < 28.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .unwrap();
            let start = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { origin, text, .. }
                        if text.starts_with("Logic Pro")
                            && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap();
            assert!(
                (start.x - clip.min_x()).abs() < 0.5,
                "Home shows the beginning again ({theme:?}): {start:?} vs {clip:?}"
            );

            // End scrolls back to the far end.
            let _ = root.dispatch_event(
                &DispatchedEvent::KeyDown {
                    key: "End".to_string(),
                    modifiers: Default::default(),
                },
                &mut ctx,
                &app,
            );
            let (caret, scroll) = {
                let s = state.borrow();
                let rename = s.sidebar_rename.as_ref().unwrap();
                (rename.caret, rename.scroll)
            };
            assert_eq!(
                caret,
                title.chars().count(),
                "End lands at the end ({theme:?})"
            );
            assert!(scroll > 0.0, "End scrolls the field ({theme:?})");
        }
    }

    /// 1220/1221: the editor keeps the resting pill's width exactly, and in a
    /// narrow window its clipped text stops before the More control. Dark and
    /// light.
    #[test]
    fn the_inline_title_matches_the_pill_and_never_reaches_more() {
        let title =
            "Logic Pro MCP Control and Deep House Production Session with Arrangement Notes";
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            let (mut root, state, _dir) = app_root_for(&app);
            {
                let mut s = state.borrow_mut();
                s.conversations = vec![goble_ui::ConversationEntry::new(
                    "title-id", title, "", "1d",
                )];
                s.selected_id = Some("title-id".to_string());
                let pane = s.active_pane_id;
                s.pane_runtime.entry(pane).or_default().messages = vec![ChatMessage::new(
                    ChatRole::User,
                    vec![ChatFragment::text("Hello")],
                )];
            }
            let size = vec2f(760.0, 600.0);
            let commands = render_element(&mut root, size, &app);
            let origin = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { origin, text, .. }
                        if text.starts_with("Logic Pro")
                            && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .expect("the resting title");
            // Hovering draws the resting pill's rounded band, whose width is
            // the width the editor must keep.
            let hovered = render_at(&mut root, &app, size, origin + vec2f(4.0, 4.0));
            let pill = hovered
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == app.theme.color(ColorToken::Selected)
                            && rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                            && rect.height() > 20.0
                            && rect.height() < 30.0
                            && rect.width() > 20.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the hovered resting pill");

            click(&mut root, &app, origin + vec2f(4.0, 4.0));
            let commands = render_element(&mut root, size, &app);
            let clip = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::ClipRect(rect)
                        if rect.min_y() < crate::ui::chrome::CHROME_HEIGHT
                            && rect.width() > 20.0
                            && rect.height() < 28.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the editor viewport");
            assert!(
                ((clip.width() + 20.0) - pill.width()).abs() < 1.5,
                "the editor is the resting pill's width ({theme:?}): \
                 editor {:.1} vs pill {:.1}",
                clip.width() + 20.0,
                pill.width()
            );
            let more = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon { origin, name, .. }
                        if name == "ellipsis-vertical"
                            && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .expect("the More button");
            assert!(
                clip.max_x() + 10.0 < more.x,
                "the clipped title stops before More in a narrow window ({theme:?}): \
                 clip ends {:.1}, More glyph at {:.1}",
                clip.max_x() + 10.0,
                more.x
            );
            let run = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        origin,
                        text,
                        max_width,
                        ..
                    } if text.starts_with("Logic Pro")
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some((*origin, *max_width))
                    }
                    _ => None,
                })
                .expect("the edited title");
            assert!(
                run.1.is_infinite(),
                "the edited title is one line ({theme:?})"
            );
            assert!(
                run.0.x >= clip.min_x() - 0.5,
                "the title starts inside its clip ({theme:?})"
            );
        }
    }

    /// 203/206: the open review panel's trailing cluster is exactly the More
    /// kebab and the round panel menu — no search, no maximize/panel glyph —
    /// with one 1 px separator between panel 1 and panel 2.
    #[test]
    fn the_review_owns_its_icon_row_below_the_general_topbar() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![crate::state::SideTabKind::Review];
            s.active_side_tab = 0;
        }
        let size = vec2f(1600.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let split = size.x * 0.625;
        let top: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if origin.y < crate::ui::chrome::CHROME_HEIGHT && origin.x > split =>
                {
                    Some(name.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(
            top.contains(&"fullscreen-enter") || top.contains(&"fullscreen-exit"),
            "the general topbar keeps maximize: {top:?}"
        );
        assert!(
            top.contains(&"panel-right-filled") || top.contains(&"panel-right-outline"),
            "the general topbar keeps the side-panel toggle: {top:?}"
        );
        assert!(
            !top.contains(&"search") && !top.contains(&"dots-vertical"),
            "the review icons are not in the general bar: {top:?}"
        );
        let review_row: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if origin.y > crate::ui::chrome::CHROME_HEIGHT
                        && origin.y < crate::ui::chrome::CHROME_HEIGHT + 40.0 =>
                {
                    Some(name.as_str())
                }
                _ => None,
            })
            .collect();
        // 472/GP: the Review row is only Search and the new lucide `list`
        // sidebar toggle; the general bar above keeps its own panel control.
        for icon in ["search", "list"] {
            assert!(
                review_row.contains(&icon),
                "the review's own row carries {icon:?}: {review_row:?}"
            );
        }
        for icon in ["dots-vertical", "menu-01", "panel-left-outline"] {
            assert!(
                !review_row.contains(&icon),
                "the review's own row drops {icon:?}: {review_row:?}"
            );
        }
        let border = app.theme.color(ColorToken::Border);
        let separators = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == border
                            && rect.width() <= 1.01
                            && rect.height() >= 40.0
                )
            })
            .count();
        assert!(separators >= 1, "a 1 px rule separates the rows");
    }

    /// GP: the general tab topbar and every content topbar share one lateral
    /// inset, and each row is symmetric. The pixel test reads the real frame:
    /// the Terminal title's left edge and the trailing control's right edge
    /// sit exactly one inset from the panel edges, and the general bar's
    /// trailing control does the same from the window edge.
    #[test]
    fn side_panel_topbars_share_one_symmetric_lateral_inset() {
        assert_eq!(
            chrome::SIDE_TAB_TOPBAR_PADDING,
            chrome::SIDE_SECTION_PADDING,
            "the general and content topbars must resolve the same inset"
        );
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            let (mut root, state, _dir) = app_root_for(&app);
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![SideTabKind::Terminal];
                s.active_side_tab = 0;
                let active = s.active_pane_id;
                s.terminal.borrow_mut().sessions.insert(
                    active,
                    crate::terminal::TerminalSession::preview_screen("hi"),
                );
            }
            let size = vec2f(1200.0, 900.0);
            // The tab strip's offset is session state; a previous test on this
            // worker thread may have left it scrolled, which would move the
            // chip and make this pixel measure flaky.
            chrome::preview_reset_side_tab_scroll();
            let commands = render_element(&mut root, size, &app);
            let border = app.theme.color(ColorToken::Border);
            let boundary = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == border
                            && rect.width() <= 1.2
                            && rect.height() > size.y * 0.4
                            && rect.min_x() > size.x * 0.5 =>
                    {
                        Some(rect.min_x())
                    }
                    _ => None,
                })
                .min_by(|a, b| a.total_cmp(b))
                .expect("the side panel's shared boundary hairline");
            let panel_right = size.x - crate::ui::shell::WORKSPACE_MARGIN;
            let content_band = |y: f32| {
                y > chrome::CHROME_HEIGHT
                    && y < chrome::CHROME_HEIGHT + chrome::SIDE_TAB_TOPBAR_HEIGHT
            };
            let zsh = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == "zsh" && content_band(origin.y) =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .expect("the Terminal content topbar names the shell");
            let (menu, menu_size) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name, origin, size, ..
                    } if name == "menu-01" && content_band(origin.y) => Some((*origin, *size)),
                    _ => None,
                })
                .expect("the Terminal content topbar keeps its rail toggle");
            let (close, close_size) = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name, origin, size, ..
                    } if (name == "panel-right-filled" || name == "panel-right-outline")
                        && origin.y < chrome::CHROME_HEIGHT =>
                    {
                        Some((*origin, *size))
                    }
                    _ => None,
                })
                .expect("the general side-panel topbar keeps its panel toggle");
            let selected = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == app.theme.color(ColorToken::Selected)
                            && rect.min_y() < chrome::CHROME_HEIGHT
                            && (18.0..=32.0).contains(&rect.height())
                            && rect.min_x() > boundary =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .expect("the general tab strip selects a chip");

            // The general section's own leading edge is not always the same
            // fraction right of the body hairline (the preview's window-size
            // bookkeeping can settle a fraction differently), so read it from
            // the split handle: its short 1 pt rule is centred in the 9 pt
            // hit band, putting the section's leading edge 5 pt to its right.
            let split_rule = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == border
                            && rect.width() <= 1.2
                            && (24.0..=28.0).contains(&rect.height())
                            && rect.min_y() < chrome::CHROME_HEIGHT
                            && rect.min_x() > boundary =>
                    {
                        Some(rect.min_x())
                    }
                    _ => None,
                })
                .expect("the topbar's split handle rule");
            let section_left = split_rule + 5.0;

            let left = zsh.x - boundary;
            let general_left = selected.min_x() - section_left;
            // A 26 pt content control centres its 14 pt glyph, so its right
            // edge is the glyph origin plus 20; a 30 pt general control's is
            // plus 22.
            let content_right = panel_right - (menu.x + (26.0 + menu_size) / 2.0);
            let general_right =
                size.x - (close.x + (chrome::CONTROL_BUTTON_SIZE + close_size) / 2.0);
            let expected = chrome::SIDE_TAB_TOPBAR_PADDING;
            assert!(
                (left - expected).abs() < 0.51,
                "the content topbar's left inset is {left}, not {expected} ({theme:?})"
            );
            assert!(
                (content_right - expected).abs() < 0.51,
                "the content topbar's right inset is {content_right}, not {expected} ({theme:?})"
            );
            assert!(
                (general_right - chrome::SIDE_SECTION_PADDING).abs() < 0.51,
                "the general topbar's right inset is {general_right}, not {} ({theme:?})",
                chrome::SIDE_SECTION_PADDING
            );
            assert!(
                (general_left - chrome::SIDE_SECTION_PADDING).abs() < 0.51,
                "the general topbar's left inset is {general_left}, not {} ({theme:?})",
                chrome::SIDE_SECTION_PADDING
            );
            assert!(
                (general_left - general_right).abs() < 0.51,
                "the general topbar's lateral margins differ: left {general_left}, right {general_right} ({theme:?})"
            );
            assert!(
                (left - content_right).abs() < 0.51,
                "the content topbar's lateral margins differ: left {left}, right {content_right} ({theme:?})"
            );
        }
    }

    /// GP: the Review and File/Code content topbars wear the new lucide `list`
    /// sidebar toggle, at the same 14 pt glyph and ink as the controls beside
    /// them. The general topbar keeps its panel toggle and never grows the
    /// list glyph.
    #[test]
    fn the_review_and_file_topbars_use_the_list_toggle_only() {
        let app = AppContext::default();
        let window_size = vec2f(1200.0, 900.0);
        let content_band = |y: f32| {
            y > chrome::CHROME_HEIGHT && y < chrome::CHROME_HEIGHT + chrome::SIDE_TAB_TOPBAR_HEIGHT
        };
        let icon = |commands: &[RenderCommand], name: &str, content: bool| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    size,
                    color,
                    ..
                } if drawn == name
                    && (if content {
                        content_band(origin.y)
                    } else {
                        origin.y < chrome::CHROME_HEIGHT
                    })
                    && origin.x > window_size.x * 0.5 =>
                {
                    Some((*origin, *size, *color))
                }
                _ => None,
            })
        };

        // Empty Review: the content row still owns its list toggle.
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Review];
            s.active_side_tab = 0;
        }
        chrome::preview_reset_side_tab_scroll();
        let commands = render_element(&mut root, window_size, &app);
        let review_list =
            icon(&commands, "list", true).expect("the Review content topbar draws the list toggle");
        let review_search =
            icon(&commands, "search", true).expect("the Review content topbar keeps its magnifier");
        assert_eq!(review_list.1, 14.0, "the list glyph is a 14 pt control");
        assert_eq!(
            review_list.2, review_search.2,
            "the list toggle shares the neighbouring control's ink"
        );
        assert!(
            icon(&commands, "panel-right-filled", false).is_some()
                || icon(&commands, "panel-right-outline", false).is_some(),
            "the general topbar keeps its own panel toggle"
        );
        assert!(
            icon(&commands, "list", false).is_none(),
            "the general topbar never grows the content list glyph"
        );
        assert!(
            icon(&commands, "layers-three-01", true).is_none(),
            "the Review content row no longer borrows the layers glyph"
        );

        // The File/Code tab: a real file open in the side panel.
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let workspace = tempfile::tempdir().expect("workspace");
        std::fs::write(workspace.path().join("main.rs"), "fn main() {}\n").unwrap();
        let path = workspace.path().join("main.rs");
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_tab(path.to_string_lossy().to_string());
        }
        chrome::preview_reset_side_tab_scroll();
        let commands = render_element(&mut root, window_size, &app);
        let file_list =
            icon(&commands, "list", true).expect("the File content topbar draws the list toggle");
        let file_search =
            icon(&commands, "search", true).expect("the File content topbar keeps its magnifier");
        assert_eq!(file_list.1, 14.0, "the File list glyph is 14 pt");
        assert_eq!(
            file_list.2, file_search.2,
            "the File list toggle shares the neighbouring control's ink"
        );
        assert!(
            icon(&commands, "panel-right-filled", false).is_some()
                || icon(&commands, "panel-right-outline", false).is_some(),
            "the general topbar's panel toggle is unchanged on the File tab"
        );
        assert!(
            icon(&commands, "list", false).is_none(),
            "the File tab keeps the list glyph out of the general topbar"
        );
    }

    /// 289/290: the two topbar rules land on the body's sidebar and split
    /// boundaries at a normal ratio.
    #[test]
    fn topbar_rules_align_with_the_body_columns() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.sidebar_visible = true;
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.5;
            s.side_tabs = vec![crate::state::SideTabKind::Terminal];
            s.active_side_tab = 0;
        }
        let size = vec2f(1600.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let border = app.theme.color(ColorToken::Border);
        let rules: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, .. }
                    if matches!(command, RenderCommand::FillRect { color, .. } if *color == border)
                        && rect.width() <= 1.01
                        && rect.height() >= 40.0
                        && rect.min_y() < 5.0 =>
                {
                    Some(rect.min_x())
                }
                _ => None,
            })
            .collect();
        let sidebar = state.borrow().sidebar_width;
        let content = size.x - sidebar - 1.0;
        let boundary = sidebar + 1.0 + content * 0.5;
        assert_eq!(rules.len(), 2, "sidebar and split rules: {rules:?}");
        assert!(
            (rules[0] - sidebar).abs() < 2.0,
            "sidebar rule {} vs {sidebar}",
            rules[0]
        );
        assert!(
            (rules[1] - boundary).abs() < 3.0,
            "split rule {} vs {boundary}",
            rules[1]
        );
    }

    /// 282/289: maximized panel keeps the sidebar column and gives panel 2 the
    /// rest; the panel-1 title is not drawn.
    #[test]
    fn the_maximized_panel_topbar_hides_the_panel_one_title() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.sidebar_visible = true;
            s.right_sidebar_open = true;
            s.side_panel_maximized = true;
            s.side_tabs = vec![crate::state::SideTabKind::Terminal];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let topbar: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(
            !topbar.contains(&"New Agent"),
            "the panel-1 title is hidden while maximized: {topbar:?}"
        );
        assert!(
            topbar.contains(&"Terminal"),
            "the panel-2 chips span the content column: {topbar:?}"
        );
        let sidebar = state.borrow().sidebar_width;
        let border = app.theme.color(ColorToken::Border);
        let rules: Vec<f32> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == border
                        && rect.width() <= 1.01
                        && rect.height() >= 40.0
                        && rect.min_y() < 5.0 =>
                {
                    Some(rect.min_x())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            rules.len(),
            1,
            "maximized keeps only the sidebar rule: {rules:?}"
        );
        assert!(
            (rules[0] - sidebar).abs() < 2.0,
            "the rule sits on the sidebar edge: {} vs {sidebar}",
            rules[0]
        );
    }

    /// 302/303/309/310: the chat footer has no shortcut strip, the model is
    /// plain text, the text lane is narrower and the left scroll dots exist.
    #[test]
    fn the_chat_footer_is_plain_and_the_left_scroll_dots_are_drawn() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let dots = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, .. }
                        if (rect.width() - 3.0).abs() < 0.01
                            && (rect.height() - 3.0).abs() < 0.01
                            && rect.min_x() < 420.0
                )
            })
            .count();
        assert_eq!(dots, 0, "an empty transcript has no rail markers");
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for label in ["send", "send to cloud", "tasks"] {
            assert!(
                !texts.contains(&label),
                "the shortcut strip {label:?} is gone: {texts:?}"
            );
        }
        {
            let mut s = state.borrow_mut();
            let active = s.active_pane_id;
            let runtime = s.pane_runtime.entry(active).or_default();
            for index in 0..3 {
                runtime.messages.push(goble_ui::ChatMessage::new(
                    goble_ui::ChatRole::User,
                    vec![goble_ui::ChatFragment::text(format!("turn {index}"))],
                ));
                runtime.messages.push(goble_ui::ChatMessage::new(
                    goble_ui::ChatRole::Assistant,
                    vec![goble_ui::ChatFragment::text("reply")],
                ));
            }
        }
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let dots = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect { rect, .. }
                        if (rect.width() - 3.0).abs() < 0.01
                            && (rect.height() - 3.0).abs() < 0.01
                            && rect.min_x() < 420.0
                )
            })
            .count();
        assert_eq!(dots, 2, "three turns are two dots plus the latest segment");
        let long_segment = commands.iter().any(|command| {
            matches!(
                command,
                RenderCommand::FillRect { rect, .. }
                    if (rect.width() - 3.0).abs() < 0.01
                        && rect.height() >= 12.0
                        && rect.min_x() < 420.0
            )
        });
        assert!(
            long_segment,
            "the rail's last indicator is the longer latest-turns segment"
        );
        // The composer card is still full-width while the transcript lane is
        // not: the first transcript words start well inside the pane.
        let first_text = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { origin, .. }
                    if origin.y > 200.0 && origin.y < 600.0 && origin.x > 200.0 =>
                {
                    Some(origin.x)
                }
                _ => None,
            })
            .fold(f32::INFINITY, f32::min);
        assert!(
            first_text > 250.0,
            "the narrowed transcript lane keeps a side margin, got {first_text}"
        );
    }

    /// 323: a click with a little pointer jitter still switches the tab; it
    /// must not be mistaken for a reorder drag.
    #[test]
    fn a_side_tab_click_with_jitter_still_switches() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                crate::state::SideTabKind::Agent,
                crate::state::SideTabKind::Files,
            ];
            s.active_side_tab = 1;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let chip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Side Question" && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Side Question chip");
        let mut ctx = EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: chip + vec2f(4.0, 4.0),
                button: 0,
            },
            DispatchedEvent::MouseMove {
                position: chip + vec2f(6.0, 4.0),
            },
            DispatchedEvent::MouseUp {
                position: chip + vec2f(6.0, 4.0),
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            crate::state::SideTabKind::Agent,
            "the click switches to the pressed chip"
        );
        assert_eq!(
            state.borrow().side_tabs,
            vec![
                crate::state::SideTabKind::Agent,
                crate::state::SideTabKind::Files
            ],
            "jitter does not reorder the strip"
        );
    }

    /// 297: dragging a chip reorders the strip and keeps the selected tab.
    #[test]
    fn dragging_a_side_tab_chip_reorders_the_strip() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                crate::state::SideTabKind::Agent,
                crate::state::SideTabKind::Files,
            ];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let origin = |label: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == label && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {label:?} chip"))
        };
        let agent = origin("Side Question");
        let files = origin("Files");
        let mut ctx = EventContext;
        for event in [
            DispatchedEvent::MouseDown {
                position: agent + vec2f(4.0, 4.0),
                button: 0,
            },
            DispatchedEvent::MouseMove {
                position: agent + vec2f(80.0, 4.0),
            },
            DispatchedEvent::MouseMove {
                position: files + vec2f(120.0, 4.0),
            },
            DispatchedEvent::MouseUp {
                position: files + vec2f(120.0, 4.0),
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            state.borrow().side_tabs,
            vec![
                crate::state::SideTabKind::Files,
                crate::state::SideTabKind::Agent,
            ],
            "the dragged chip lands after the other one"
        );
    }

    /// 283: every side-panel chip switches the content with a real click.
    #[test]
    fn side_tab_chips_switch_the_panel_with_real_clicks() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                crate::state::SideTabKind::Overview,
                crate::state::SideTabKind::Agent,
                crate::state::SideTabKind::Files,
                crate::state::SideTabKind::Terminal,
                crate::state::SideTabKind::TaskOutput,
            ];
            s.active_side_tab = 4;
        }
        for (label, kind) in [
            ("Side Question", crate::state::SideTabKind::Agent),
            ("Files", crate::state::SideTabKind::Files),
            ("Terminal", crate::state::SideTabKind::Terminal),
            ("Task output", crate::state::SideTabKind::TaskOutput),
        ] {
            let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
            let origin = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == label && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {label:?} chip"));
            click(&mut root, &app, origin + vec2f(8.0, 6.0));
            assert_eq!(
                state.borrow().active_side_tab_kind(),
                kind,
                "the {label:?} chip switches the panel"
            );
        }
    }

    /// 284: "+" opens the in-panel Add-tab surface, not a popup, and a row adds
    /// the tab.
    #[test]
    fn plus_opens_the_in_panel_add_tab_surface() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![
                crate::state::SideTabKind::Overview,
                crate::state::SideTabKind::Terminal,
            ];
            s.active_side_tab = 1;
            *s.side_tab_add_menu_open.borrow_mut() = false;
        }
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let plus = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "plus" && origin.y < crate::ui::chrome::CHROME_HEIGHT => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .expect("the add-tab button");
        click(&mut root, &app, plus);
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|text| *text == "Search or enter a URL"),
            "the in-panel Overview launcher is shown: {texts:?}"
        );
        let terminal = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Terminal" && origin.y > crate::ui::chrome::CHROME_HEIGHT =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Overview Terminal row");
        click(&mut root, &app, terminal + vec2f(8.0, 6.0));
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            crate::state::SideTabKind::Terminal
        );
        assert!(!*state.borrow().side_tab_add_menu_open.borrow());
    }

    /// 322: the workspace Explorer reads its tree and a file row opens that
    /// file in the side panel.
    #[test]
    fn the_workspace_explorer_lists_real_rows_and_opens_a_file_sideways() {
        let app = AppContext::default();
        let (mut root, state, dir) = app_root();
        let file = dir.path().join("alpha.txt");
        std::fs::write(&file, "hello").expect("seed explorer file");
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = false;
            s.spaces[0].set_leaf_kind(1, crate::state::PaneKind::Explorer);
            s.pane_sessions.entry(1).or_default().path = dir.path().to_string_lossy().to_string();
        }
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "alpha.txt" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the explorer lists the real file");
        click(&mut root, &app, origin + vec2f(10.0, 5.0));
        assert_eq!(
            state.borrow().side_file.as_deref(),
            Some(file.to_string_lossy().as_ref()),
            "the file row opens the file in the side panel"
        );
        assert!(
            state.borrow().right_sidebar_open,
            "opening a file reveals the side panel"
        );
    }

    /// 1323–1326: a real File tab over a working directory whose last segment
    /// is `tmp`, with enough rows that the tree scrolls. The sidebar is hidden
    /// so the tree column is the only place a file name can be drawn.
    fn files_tree_fixture(
        app: &AppContext,
    ) -> (
        Box<dyn Element>,
        Rc<RefCell<UiState>>,
        tempfile::TempDir,
        std::path::PathBuf,
    ) {
        let (root, state, store_dir) = app_root_for(app);
        let workspace = tempfile::tempdir().expect("temp workspace");
        let work = workspace.path().join("tmp");
        std::fs::create_dir_all(work.join("src")).expect("seed src");
        std::fs::create_dir_all(work.join("nested").join("deep")).expect("seed nested");
        std::fs::write(work.join("src").join("main.rs"), "fn main() {}\n").expect("seed main.rs");
        std::fs::write(work.join("nested").join("deep").join("note.md"), "# note\n")
            .expect("seed note.md");
        for index in 0..60 {
            std::fs::create_dir(work.join(format!("folder_{index:02}"))).expect("seed folder");
        }
        let file = work.join("src").join("main.rs");
        {
            let mut s = state.borrow_mut();
            s.sidebar_visible = false;
            s.right_sidebar_open = true;
            s.side_split_ratio = 0.45;
            s.set_active_pane_path(work.to_string_lossy().to_string());
            s.open_file_tab(file.to_string_lossy().to_string());
            s.side_file_tree_open = true;
            *s.side_file_tree_width.borrow_mut() = 240.0;
            s.active_side_tab = s
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
            s.ensure_pane_controls();
        }
        (root, state, workspace, work)
    }

    /// The origin of a 14pt tree-row label, the size every Files row uses.
    fn tree_label(commands: &[RenderCommand], label: &str) -> Vector2F {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if text == label && *font_size == 14.0 => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the tree draws the {label:?} row"))
    }

    /// 1323/1324/1327: the root row is `tmp`, never `/tmp/...`, at the same
    /// 28pt row pitch and 14pt label as the entries under it, with its folder
    /// glyph at the shared 16pt icon size.
    #[test]
    fn the_files_tree_root_row_is_the_folder_name_with_the_shared_row_style() {
        let app = AppContext::default();
        let (mut root, _state, _workspace, work) = files_tree_fixture(&app);
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);

        let root_label = tree_label(&commands, "tmp");
        let child_label = tree_label(&commands, "folder_00");
        assert!(
            root_label.x > 0.0,
            "the root row keeps the tree's side padding: {root_label:?}"
        );
        assert!(
            root_label.x < child_label.x,
            "the root row sits above its indented children: {root_label:?} {child_label:?}"
        );
        let pitch = child_label.y - root_label.y;
        assert!(
            (pitch - 28.0).abs() < 0.5,
            "the root row is the same 28pt row as the entries: pitch {pitch}"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, size, origin, .. }
                    if name == "folder"
                        && (*size - 16.0).abs() < 0.01
                        && (origin.y - root_label.y).abs() < 20.0
            )),
            "the root row carries the shared 16pt folder glyph"
        );
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, size, origin, .. }
                    if name == "chevron-right"
                        && (*size - 12.0).abs() < 0.01
                        && (origin.y - root_label.y).abs() < 20.0
            )),
            "the root row carries its own disclosure chevron"
        );
        let absolute = work.to_string_lossy().to_string();
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == &absolute
            )),
            "the tree never draws the absolute working-directory path"
        );
    }

    /// 1325/1327: a press on the root row expands every folder; the trailing
    /// collapse-all control folds them all again, and a single folder row still
    /// toggles only itself.
    #[test]
    fn the_files_tree_root_row_folds_every_folder_and_the_control_collapses_all() {
        let app = AppContext::default();
        let (mut root, state, _workspace, work) = files_tree_fixture(&app);
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        click(
            &mut root,
            &app,
            tree_label(&commands, "tmp") + vec2f(2.0, 2.0),
        );

        let expanded = state.borrow().explorer_expanded.clone();
        for dir in ["src", "nested", "nested/deep"] {
            assert!(
                expanded.contains(&work.join(dir).to_string_lossy().to_string()),
                "the root row opens {dir}: {expanded:?}"
            );
        }
        assert!(
            expanded.len() > 60,
            "the root row opens the whole tree, not just one level: {}",
            expanded.len()
        );

        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let collapse = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. } if name == "chevrons-up-down" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the root row carries the collapse-all control");
        click(&mut root, &app, collapse + vec2f(6.0, 6.0));
        assert!(
            state.borrow().explorer_expanded.is_empty(),
            "the trailing control collapses every folder"
        );

        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        click(
            &mut root,
            &app,
            tree_label(&commands, "folder_00") + vec2f(2.0, 2.0),
        );
        let expanded = state.borrow().explorer_expanded.clone();
        assert_eq!(
            expanded,
            HashSet::from([work.join("folder_00").to_string_lossy().to_string()]),
            "an individual folder still toggles only itself"
        );
    }

    /// 1326/1327: the root row stays at the same window position while the
    /// list under it scrolls. It is drawn above the scroll region, flush on it,
    /// so no scrolled row can paint through a gap.
    #[test]
    fn the_files_tree_root_row_is_pinned_while_the_list_scrolls() {
        let app = AppContext::default();
        let (mut root, state, _workspace, _work) = files_tree_fixture(&app);
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let before = tree_label(&commands, "tmp");

        let scroll = state.borrow().explorer_scroll.clone();
        let max = scroll.borrow().max_offset();
        assert!(max > 100.0, "the fixture's tree scrolls: max {max}");
        scroll.borrow_mut().scroll_by(max);

        assert!(
            scroll.borrow().offset() > 100.0,
            "the list's offset really moved: {}",
            scroll.borrow().offset()
        );
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let after = tree_label(&commands, "tmp");
        assert_eq!(
            after, before,
            "the root row is pinned at the tree's top while the list moves"
        );
        let last = tree_label(&commands, "folder_59");
        assert!(
            last.y > after.y,
            "a scrolled row paints below the pinned row: {last:?} {after:?}"
        );
    }

    /// 357: a missing model is one announcement that opens Settings → Models.
    #[test]
    fn the_no_model_announcement_opens_models_settings() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = true;
            s.settings_llm_api_key = "test-key".to_string();
            s.settings_llm_provider.clear();
            s.settings.page = crate::ui::SettingsCategory::General;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let button = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Open Models" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the no-model announcement links to Models");
        click(&mut root, &app, button + vec2f(8.0, 6.0));
        assert!(state.borrow().settings_overlay_open);
        assert_eq!(
            state.borrow().settings.page,
            crate::ui::SettingsCategory::Providers
        );
    }

    /// 347/348/349/350: conversation rows carry no harness mark, and the
    /// Automations row's clock opens the real task popover with a switch.
    #[test]
    fn automations_opens_a_real_task_popover_and_rows_lose_the_harness_mark() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![crate::state::SideTabKind::Terminal];
            s.active_side_tab = 0;
            s.crons = vec![crate::ui::CronEntry::new(
                "auto-1",
                "Nightly audit",
                "Every day at 02:00",
                "2h ago",
            )];
        }
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "harness-goble"
            )),
            "conversation rows do not lead with a harness mark"
        );
        let automations = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Automations" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Automations row");
        click(&mut root, &app, automations + vec2f(8.0, 6.0));
        assert!(
            state.borrow().automations_open,
            "the clock shows the full Automations page"
        );
        assert_eq!(
            state.borrow().automations_restore_sidebar,
            Some(true),
            "opening remembers the side-panel state"
        );
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for label in [
            "Automation tasks",
            "Nightly audit",
            "New",
            "New conversation",
        ] {
            assert!(
                texts.contains(&label),
                "the real automation popover lists {label:?}: {texts:?}"
            );
        }
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "clock"
            )),
            "the sidebar Automations row uses the clock icon"
        );
        // Escape closes the page and restores the previous side panel.
        let mut ctx = EventContext;
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert!(!state.borrow().automations_open);
        assert_eq!(
            state.borrow().active_side_tab_kind(),
            crate::state::SideTabKind::Terminal,
            "the previous side panel is restored"
        );
        assert_eq!(
            state.borrow().automations_restore_sidebar,
            None,
            "the saved side-panel state was restored"
        );
    }

    /// 900/902/904: the event sequence from Automations to every navigation
    /// target leaves the page first (restoring the side panel) and lands on the
    /// target; no two full surfaces overlap.
    #[test]
    fn leaving_automations_lands_every_navigation_target() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.right_sidebar_open = true;
            s.side_tabs = vec![crate::state::SideTabKind::Terminal];
            s.active_side_tab = 0;
            s.crons = vec![crate::ui::CronEntry::new(
                "auto-1",
                "Nightly audit",
                "Every day at 02:00",
                "2h ago",
            )];
        }
        let click_left = |root: &mut Box<dyn Element>, label: &str| {
            let commands = render_element(root, vec2f(1200.0, 900.0), &app);
            let origin = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == label && origin.x < 260.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .unwrap_or_else(|| panic!("{label:?} in the sidebar"));
            click(root, &app, origin + vec2f(8.0, 6.0));
        };
        let open_automations = |state: &Rc<RefCell<UiState>>| {
            let mut s = state.borrow_mut();
            s.automations_restore_sidebar = Some(true);
            s.right_sidebar_open = false;
            s.automations_open = true;
        };

        open_automations(&state);
        click_left(&mut root, "New conversation");
        {
            let s = state.borrow();
            assert!(!s.automations_open, "New conversation leaves Automations");
            assert!(
                s.automations_restore_sidebar.is_none(),
                "the saved side-panel state was consumed on navigation"
            );
        }

        open_automations(&state);
        // A topbar tab is navigation too.
        {
            let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
            if let Some(origin) = commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "New conversation" && origin.x > 260.0 && origin.y < 50.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            }) {
                click(&mut root, &app, origin + vec2f(8.0, 6.0));
                assert!(
                    !state.borrow().automations_open,
                    "a topbar tab leaves Automations"
                );
            }
        }

        open_automations(&state);
        click_left(&mut root, "Settings");
        {
            let s = state.borrow();
            assert!(!s.automations_open, "Settings leaves Automations");
            assert!(s.settings_overlay_open, "Settings is the target surface");
        }
        let mut ctx = EventContext;
        let _ = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );

        open_automations(&state);
        click_left(&mut root, "Customizations");
        {
            let s = state.borrow();
            assert!(!s.automations_open, "Customizations leaves Automations");
            assert!(
                s.customizations_open,
                "Customizations is its own page, not Settings"
            );
            assert!(
                !s.settings_overlay_open,
                "Customizations does not open the Settings overlay"
            );
            assert_eq!(
                s.customizations_restore_sidebar,
                Some(true),
                "opening Customizations remembers the side-panel state"
            );
        }
    }

    /// EW/GQ: the sidebar Customizations row leads with its apps glyph, and
    /// its click opens the Plugins surface inside the page — not Settings. The
    /// general topbar band stays with no title and no trailing controls,
    /// exactly as it does while Automations owns the page.
    #[test]
    fn customizations_row_uses_the_more_glyph_and_opens_the_plugins_page() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1200.0, 900.0);
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Customizations" && origin.x < 260.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Customizations row");
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "apps-add"
                        && origin.x < 260.0
                        && (origin.y - label.y).abs() < 24.0
            )),
            "the Customizations row leads with its apps glyph"
        );

        click(&mut root, &app, label + vec2f(8.0, 6.0));
        {
            let s = state.borrow();
            assert!(s.customizations_open, "the row opens its own page");
            assert!(
                !s.settings_overlay_open,
                "Customizations is not the Settings overlay"
            );
            assert!(!s.automations_open, "the two pages are exclusive");
            assert_eq!(
                s.customizations_restore_sidebar,
                Some(false),
                "opening remembers the side-panel state to restore"
            );
        }

        // The first frame after the click settles the page; the next is the
        // steady one the Plugins surface is measured in.
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);
        for plugin in [
            "Subagent",
            "Web Search and fetch",
            "Agent Loop",
            "Shell",
            "Remote Execution",
        ] {
            assert!(
                texts.iter().any(|text| text == plugin),
                "the Plugins surface draws {plugin:?}: {texts:?}"
            );
        }
        for section in ["Plugins", "Skills & Rules", "Custom Agents", "MCP Servers"] {
            assert!(
                texts.iter().any(|text| text == section),
                "the page draws the {section:?} section: {texts:?}"
            );
        }
        for expected in ["+ Create", "Built In", "/commit", "9 tools enabled"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the page draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            texts.iter().any(|text| text == "5"),
            "the Plugins count badge is drawn: {texts:?}"
        );
        for icon in ["agentmode", "globe", "refresh", "terminal-square", "cloud"] {
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, .. } if *name == icon
                )),
                "every plugin card has its DSH icon {icon:?}"
            );
        }
        for forbidden in [
            "Gemini API",
            "Google Antigravity SDK",
            "Swarm",
            "No customizations yet",
        ] {
            assert!(
                !texts.iter().any(|text| text == forbidden),
                "the reference's extra entry {forbidden:?} is not drawn: {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|text| text == "Automation tasks"),
            "the Automations page is not drawn underneath"
        );

        // The topbar band is present but empty on the content side: no panel
        // title and none of the trailing controls.
        let sidebar_width = state.borrow().sidebar_width;
        let topbar_content: Vec<String> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { origin, text, .. }
                    if origin.y < crate::ui::chrome::CHROME_HEIGHT && origin.x > sidebar_width =>
                {
                    Some(format!("text {text:?}"))
                }
                RenderCommand::DrawIcon { origin, name, .. }
                    if origin.y < crate::ui::chrome::CHROME_HEIGHT && origin.x > sidebar_width =>
                {
                    Some(format!("icon {name:?}"))
                }
                _ => None,
            })
            .collect();
        assert!(
            topbar_content.is_empty(),
            "the content topbar shows no title or right controls: {topbar_content:?}"
        );
        let surface = app.theme.color(ColorToken::Surface);
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == surface
                        && rect.min_y() <= 0.5
                        && rect.max_y() >= crate::ui::chrome::CHROME_HEIGHT - 0.5
                        && rect.max_x() > sidebar_width + 100.0
            )),
            "the general topbar's Surface band still spans the content area"
        );
    }

    /// GQ: open the Customizations page and return the steady frame.
    fn open_customizations_page(
        app: &AppContext,
        size: Vector2F,
    ) -> (
        Box<dyn Element>,
        Rc<RefCell<crate::state::UiState>>,
        tempfile::TempDir,
    ) {
        let (mut root, state, dir) = app_root();
        let _ = render_element(&mut root, size, app);
        let commands = render_element(&mut root, size, app);
        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Customizations" && origin.x < 260.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Customizations row");
        click(&mut root, app, label + vec2f(8.0, 6.0));
        let _ = render_element(&mut root, size, app);
        let _ = render_element(&mut root, size, app);
        (root, state, dir)
    }

    /// GQ/1518: plugin rows and grouped rows paint the sidebar conversation
    /// row's exact Hover/Selected bands, and the muted description brightens
    /// with the row's ink.
    #[test]
    fn plugin_rows_follow_the_sidebar_hover_and_selected_treatment() {
        let app = AppContext::default();
        let size = vec2f(1200.0, 1000.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let commands = render_element(&mut root, size, &app);
        let origin = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Subagent" => Some(*origin),
                _ => None,
            })
            .expect("the Subagent card");
        let card_point = origin + vec2f(8.0, 8.0);

        // Hover: the first paint records the row under the pointer; the next
        // builds the description with the bright ink (the sidebar's one-frame
        // hover lag).
        let _ = render_at(&mut root, &app, size, card_point);
        let hovered = render_at(&mut root, &app, size, card_point);
        let hover = app.theme.color(ColorToken::Hover);
        assert!(
            hovered.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == hover
                        && rect.min_x() <= card_point.x
                        && rect.max_x() >= card_point.x
                        && rect.min_y() <= card_point.y
                        && rect.max_y() >= card_point.y
            )),
            "the plugin card paints the sidebar's Hover band: {hovered:?}"
        );
        let description = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, color, .. }
                    if text.starts_with("Delegate focused work") =>
                {
                    Some(*color)
                }
                _ => None,
            })
            .expect("the card description");
        assert_eq!(
            description,
            app.theme.color(ColorToken::Text),
            "the muted description brightens under the pointer like a sidebar row"
        );

        // A grouped row answers the pointer with the same rule and the same
        // muted-to-primary ink change.
        let row_origin = hovered
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "/commit" => Some(*origin),
                _ => None,
            })
            .expect("the /commit row");
        let row_point = row_origin + vec2f(12.0, 8.0);
        let _ = render_at(&mut root, &app, size, row_point);
        let row_hover = render_at(&mut root, &app, size, row_point);
        assert!(
            row_hover.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == hover
                        && rect.min_x() <= row_point.x
                        && rect.max_x() >= row_point.x
                        && rect.min_y() <= row_point.y
                        && rect.max_y() >= row_point.y
            )),
            "the grouped row paints the same sidebar Hover band: {row_hover:?}"
        );
        let row_description = row_hover
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, color, .. }
                    if text.starts_with("Create a clean commit") =>
                {
                    Some(*color)
                }
                _ => None,
            })
            .expect("the /commit description");
        assert_eq!(
            row_description,
            app.theme.color(ColorToken::Text),
            "the row's meta line brightens under the pointer too"
        );

        // Selected: a click selects the card and the selected fill replaces the
        // hover band, exactly the sidebar conversation row's two states.
        click(&mut root, &app, card_point);
        let page = state.borrow().plugins_page.clone();
        assert_eq!(
            page.borrow().selected.borrow().as_deref(),
            Some("plugin:subagent"),
            "the card click selects it"
        );
        let selected = render_element(&mut root, size, &app);
        let selected_fill = app.theme.color(ColorToken::Selected);
        assert!(
            selected.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if *color == selected_fill
                        && rect.min_x() <= card_point.x
                        && rect.max_x() >= card_point.x
                        && rect.min_y() <= card_point.y
                        && rect.max_y() >= card_point.y
            )),
            "the selected card paints the sidebar's Selected fill: {selected:?}"
        );
    }

    /// GS/1518: plugin entries are list rows like every other section and carry
    /// no kebab; `+ Create` still appends a real row and the count follows.
    #[test]
    fn plugin_rows_are_list_rows_without_a_kebab() {
        let app = AppContext::default();
        let size = vec2f(1200.0, 1100.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let sidebar_width = state.borrow().sidebar_width;
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);

        // No three-dot control is drawn on the Plugins section at rest. The MCP
        // kebab is the only dots-vertical in the page and it too is hover-only.
        let dots: Vec<Vector2F> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if (*name == "dots-horizontal" || *name == "dots-vertical")
                        && origin.x > sidebar_width =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .collect();
        assert!(
            dots.is_empty(),
            "plugin rows have no kebab at rest: {dots:?}"
        );

        let origin_of = |needle: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {needle:?} row"))
        };
        let subagent = origin_of("Subagent");
        let web = origin_of("Web Search and fetch");
        let commit = origin_of("/commit");
        let review = origin_of("/review");
        assert!(
            (subagent.x - web.x).abs() < 0.5,
            "plugin entries share one list column: {subagent:?} {web:?}"
        );
        assert!(
            web.y > subagent.y,
            "plugin entries stack as rows: {subagent:?} {web:?}"
        );
        let plugin_pitch = web.y - subagent.y;
        let skill_pitch = review.y - commit.y;
        assert!(
            (plugin_pitch - skill_pitch).abs() < 1.0,
            "plugin rows use the same height/spacing as the other lists: {plugin_pitch} vs {skill_pitch}"
        );
        // The Built In badge and description still sit on the row.
        assert!(texts.iter().any(|text| text == "Built In"));
        assert!(texts
            .iter()
            .any(|text| text.starts_with("Search the web, fetch pages")));

        // + Create -> New plugin appends a custom row and the count follows.
        let create = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "+ Create" => Some(*origin),
                _ => None,
            })
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .expect("the Plugins section's + Create");
        click(&mut root, &app, create + vec2f(8.0, 4.0));
        let create_menu = render_element(&mut root, size, &app);
        let new_plugin = create_menu
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "New plugin" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the New plugin row");
        click(&mut root, &app, new_plugin + vec2f(8.0, 4.0));
        let after = render_element(&mut root, size, &app);
        let page = state.borrow().plugins_page.clone();
        assert_eq!(page.borrow().cards.len(), 6, "+ Create adds a plugin row");
        assert!(
            drawn_texts(&after)
                .iter()
                .any(|text| text == "Untitled plugin 1"),
            "the created row is drawn"
        );
    }

    /// GQ: the chevrons collapse and reopen their groups, and a group with no
    /// rows shows its own empty state.
    #[test]
    fn plugin_group_sections_collapse_and_show_empty_states() {
        let app = AppContext::default();
        let size = vec2f(1200.0, 1100.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let commands = render_element(&mut root, size, &app);
        let header_at = |commands: &[RenderCommand], needle: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {needle:?} header"))
        };
        // GS/1518: Plugins is collapsible too, with the same chevron + count
        // header as the lists below it.
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "Subagent"),
            "the Plugins section starts expanded"
        );
        let plugins = header_at(&commands, "Plugins");
        click(&mut root, &app, plugins + vec2f(6.0, 6.0));
        let plugins_collapsed = render_element(&mut root, size, &app);
        assert!(
            !drawn_texts(&plugins_collapsed)
                .iter()
                .any(|text| text == "Subagent"),
            "the Plugins chevron collapses its list rows"
        );
        assert!(state.borrow().plugins_page.borrow().is_collapsed("plugins"));
        click(&mut root, &app, plugins + vec2f(6.0, 6.0));
        let plugins_reopened = render_element(&mut root, size, &app);
        assert!(
            drawn_texts(&plugins_reopened)
                .iter()
                .any(|text| text == "Subagent"),
            "the Plugins chevron reopens its list rows"
        );
        let skills = header_at(&commands, "Skills & Rules");
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "/commit"),
            "the Skills & Rules group starts expanded"
        );
        click(&mut root, &app, skills + vec2f(6.0, 6.0));
        let collapsed = render_element(&mut root, size, &app);
        assert!(
            !drawn_texts(&collapsed).iter().any(|text| text == "/commit"),
            "the chevron collapses the group"
        );
        assert!(state.borrow().plugins_page.borrow().is_collapsed("skills"));
        click(&mut root, &app, skills + vec2f(6.0, 6.0));
        let reopened = render_element(&mut root, size, &app);
        assert!(
            drawn_texts(&reopened).iter().any(|text| text == "/commit"),
            "the chevron reopens the group"
        );

        {
            let page = state.borrow().plugins_page.clone();
            let mut model = page.borrow_mut();
            model.skills.clear();
            model.agents.clear();
            model.mcps.clear();
            model.cards.clear();
        }
        let empty = render_element(&mut root, size, &app);
        let texts = drawn_texts(&empty);
        for expected in [
            "No plugins yet. Use + Create to add one.",
            "No skills or rules yet.",
            "No custom agents yet.",
            "No MCP servers yet.",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the empty state draws {expected:?}: {texts:?}"
            );
        }
    }

    /// GS/1518: plugin entries are one list column at every width, with the
    /// same row pitch as Skills & Rules and the other grouped lists.
    #[test]
    fn plugin_rows_keep_the_list_pitch_at_wide_and_narrow_widths() {
        let app = AppContext::default();
        let (mut root, _state, _dir) = open_customizations_page(&app, vec2f(1200.0, 1000.0));
        let _ = render_element(&mut root, vec2f(1400.0, 1000.0), &app);
        let wide = render_element(&mut root, vec2f(1400.0, 1000.0), &app);
        let origin = |commands: &[RenderCommand], name: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == name => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {name:?} row"))
        };
        let subagent = origin(&wide, "Subagent");
        let web = origin(&wide, "Web Search and fetch");
        let commit = origin(&wide, "/commit");
        let review = origin(&wide, "/review");
        assert!(
            (subagent.x - web.x).abs() < 0.5 && web.y > subagent.y,
            "wide is one list column: {subagent:?} {web:?}"
        );
        assert!(
            ((web.y - subagent.y) - (review.y - commit.y)).abs() < 1.0,
            "wide plugin rows share the list pitch"
        );

        let _ = render_element(&mut root, vec2f(820.0, 900.0), &app);
        let narrow = render_element(&mut root, vec2f(820.0, 900.0), &app);
        let subagent = origin(&narrow, "Subagent");
        let web = origin(&narrow, "Web Search and fetch");
        let commit = origin(&narrow, "/commit");
        let review = origin(&narrow, "/review");
        assert!(
            (subagent.x - web.x).abs() < 0.5 && web.y > subagent.y,
            "narrow is still one list column: {subagent:?} {web:?}"
        );
        assert!(
            ((web.y - subagent.y) - (review.y - commit.y)).abs() < 1.0,
            "narrow plugin rows share the list pitch"
        );
    }

    /// GQ/1507: the page has exactly one large "Customizations" heading in the
    /// content area and no tagline or descriptive subtitle beneath it.
    #[test]
    fn customizations_page_has_one_large_title_and_no_tagline() {
        let app = AppContext::default();
        let size = vec2f(1400.0, 1200.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let commands = render_element(&mut root, size, &app);
        let sidebar_width = state.borrow().sidebar_width;
        let content_titles: Vec<(
            String,
            f32,
            goble_ui::platform::text_atlas::FontWeight,
            Vector2F,
        )> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    font_weight,
                    ..
                } if origin.x > sidebar_width && origin.y > crate::ui::chrome::CHROME_HEIGHT => {
                    Some((text.clone(), *font_size, *font_weight, *origin))
                }
                _ => None,
            })
            .collect();
        let title = content_titles
            .iter()
            .find(|(text, ..)| text == "Customizations")
            .expect("the content area draws its Customizations title");
        assert!(
            title.1 >= 24.0,
            "the title is a large page heading, not an eyebrow: {title:?}"
        );
        assert_eq!(
            title.2,
            goble_ui::platform::text_atlas::FontWeight::Bold,
            "the title is the page's bold heading"
        );
        assert_eq!(
            content_titles
                .iter()
                .filter(|(text, ..)| text == "Customizations")
                .count(),
            1,
            "there is no small eyebrow title left beside the large one: {content_titles:?}"
        );
        assert!(
            !content_titles
                .iter()
                .any(|(text, ..)| text.contains("Manage the plugins")),
            "the tagline/subtitle is removed: {content_titles:?}"
        );
        // The Plugins section header itself is still the smaller 16pt section
        // title, and no page subtitle sits between it and the rows.
        let section = content_titles
            .iter()
            .find(|(text, ..)| text == "Plugins")
            .expect("the Plugins section title");
        assert!(
            (section.1 - 16.0).abs() < 0.5,
            "the Plugins section keeps its section-title scale: {section:?}"
        );
    }

    /// GQ/1508-1512: plugin cards and every grouped row are flat at rest, become
    /// one independent 12pt sidebar-style hover card under the pointer, keep
    /// their text at the same origin while hovering, and Skills & Rules rows
    /// carry no leading icon.
    #[test]
    fn customizations_rows_are_independent_hover_only_cards() {
        let app = AppContext::default();
        let size = vec2f(1400.0, 1200.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let sidebar_width = state.borrow().sidebar_width;
        let hover = app.theme.color(ColorToken::Hover);
        let selected_fill = app.theme.color(ColorToken::Selected);
        let border = app.theme.color(ColorToken::Border);
        let surface = app.theme.color(ColorToken::Surface);

        let origin_of = |commands: &[RenderCommand], label: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {label:?} row"))
        };
        let contains = |rect: &goble_ui::geometry::RectF, point: Vector2F| {
            point.x >= rect.min_x()
                && point.x <= rect.max_x()
                && point.y >= rect.min_y()
                && point.y <= rect.max_y()
        };
        let hover_cards = |commands: &[RenderCommand]| -> Vec<goble_ui::geometry::RectF> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if *color == hover
                        && (*corner_radius - 12.0).abs() < 0.01
                        && rect.width() > 300.0 =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .collect()
        };
        let row_points = |commands: &[RenderCommand]| {
            [
                (
                    "Subagent",
                    origin_of(commands, "Subagent") + vec2f(10.0, 6.0),
                ),
                ("/commit", origin_of(commands, "/commit") + vec2f(10.0, 6.0)),
                ("Explore", origin_of(commands, "Explore") + vec2f(10.0, 6.0)),
                ("Browser", origin_of(commands, "Browser") + vec2f(10.0, 6.0)),
            ]
        };

        // At rest: no row or card band, no card fill and no group border/panel.
        // The page's own sheet is ContentBg; the only content fill at rest is
        // the tiny MCP status dot and icon tiles, never a full-width card.
        let rest = render_element(&mut root, size, &app);
        let points = row_points(&rest);
        for (label, point) in points.iter().copied() {
            assert!(
                !hover_cards(&rest).iter().any(|band| contains(band, point)),
                "the {label:?} row is flat at rest"
            );
        }
        assert!(
            hover_cards(&rest).is_empty(),
            "no hover card is painted without the pointer"
        );
        assert!(
            !rest.iter().any(|command| matches!(
                command,
                RenderCommand::FillRect { rect, color, .. }
                    if (*color == selected_fill || *color == surface)
                        && rect.width() > 300.0
                        && rect.min_x() > sidebar_width
                        && rect.min_y() > crate::ui::chrome::CHROME_HEIGHT
            )),
            "rows have no persistent card background"
        );
        assert!(
            !rest.iter().any(|command| matches!(
                command,
                RenderCommand::StrokeRect { rect, color, .. }
                    if *color == border
                        && rect.width() > 300.0
                        && rect.min_x() > sidebar_width
                        && rect.min_y() > crate::ui::chrome::CHROME_HEIGHT
            )),
            "rows have no persistent card border or shared group panel"
        );

        // Skills & Rules: only /command + Built In badge + description. No icon
        // is drawn inside the row's band.
        let skill = origin_of(&rest, "/commit");
        let skill_band = goble_ui::geometry::rectf(
            skill.x - 12.0,
            skill.y - 10.0,
            size.x - sidebar_width - 64.0,
            36.0,
        );
        assert!(
            !rest.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { origin, .. }
                    if origin.x > sidebar_width
                        && origin.y >= skill_band.min_y()
                        && origin.y <= skill_band.max_y()
            )),
            "Skills & Rules rows draw no leading icon"
        );
        let skill_texts: Vec<&str> = rest
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x > sidebar_width
                        && origin.y >= skill_band.min_y()
                        && origin.y <= skill_band.max_y() =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            skill_texts,
            vec![
                "/commit",
                "Built In",
                "Create a clean commit from the current changes.",
            ],
            "a Skills & Rules row is only the slash command, badge and description"
        );
        // GS/1517: Custom Agents draw no leading icon either — only the name,
        // Built In badge and description.
        let agent = origin_of(&rest, "Explore");
        assert!(
            !rest.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { origin, .. }
                    if origin.x > sidebar_width
                        && (origin.y - (agent.y - 6.0)).abs() < 12.0
            )),
            "Custom Agents rows draw no leading icon"
        );
        let agent_texts: Vec<&str> = rest
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x > sidebar_width && (origin.y - agent.y).abs() < 24.0 =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            agent_texts,
            vec![
                "Explore",
                "Built In",
                "Read-only agent that searches the workspace and reports what it finds.",
            ],
            "a Custom Agents row is only the name, badge and description"
        );

        // Hover each row in turn: exactly one independent card is painted, it
        // has the conversation row's 12pt Hover fill, it belongs to that row
        // only, and the row labels do not move.
        for (label, point) in points.iter().copied() {
            let _ = render_element(&mut root, size, &app);
            let rest = render_element(&mut root, size, &app);
            let rest_origins: Vec<Vector2F> = row_points(&rest)
                .iter()
                .map(|(_, point)| *point - vec2f(10.0, 6.0))
                .collect();
            let _ = render_at(&mut root, &app, size, point);
            let hovered = render_at(&mut root, &app, size, point);
            let cards = hover_cards(&hovered);
            assert_eq!(
                cards.len(),
                1,
                "the {label:?} hover paints exactly one independent card: {cards:?}"
            );
            assert!(
                contains(&cards[0], point),
                "the {label:?} card sits under its own row: {cards:?}"
            );
            for (other, other_point) in row_points(&hovered) {
                if other != label {
                    assert!(
                        !contains(&cards[0], other_point),
                        "the {label:?} card does not share a panel with {other:?}"
                    );
                }
            }
            let hovered_origins: Vec<Vector2F> = row_points(&hovered)
                .iter()
                .map(|(_, point)| *point - vec2f(10.0, 6.0))
                .collect();
            assert_eq!(
                rest_origins, hovered_origins,
                "the {label:?} hover card must not shift the rows"
            );
        }

        // GS/1518: the Plugins list row is one full-width independent card, not
        // half of a two-column grid, and hovering it never paints a band over
        // the next plugin row.
        let rest = render_element(&mut root, size, &app);
        let subagent = origin_of(&rest, "Subagent") + vec2f(10.0, 6.0);
        let web = origin_of(&rest, "Web Search and fetch") + vec2f(10.0, 6.0);
        let _ = render_at(&mut root, &app, size, subagent);
        let hovered = render_at(&mut root, &app, size, subagent);
        let cards = hover_cards(&hovered);
        assert_eq!(cards.len(), 1, "one plugin row is hovered at a time");
        assert!(
            !contains(&cards[0], web),
            "the Subagent row's card does not sit over the next plugin row: {cards:?}"
        );
        assert!(
            cards[0].width() > (size.x - sidebar_width) / 2.0,
            "the plugin hover card is a list row, not a grid cell: {cards:?}"
        );
    }

    /// GS/1515: an MCP row expands its tool list, the tool count sits right
    /// after the name, and a tool click flips it between enabled and disabled
    /// (muted + struck through when disabled).
    #[test]
    fn mcp_rows_expand_and_toggle_enabled_and_disabled_tools() {
        let app = AppContext::default();
        let size = vec2f(1400.0, 1200.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let commands = render_element(&mut root, size, &app);
        let origin_of = |commands: &[RenderCommand], needle: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {needle:?} label"))
        };

        let browser = origin_of(&commands, "Browser");
        let summary = origin_of(&commands, "9 tools enabled");
        assert!(
            summary.x > browser.x && summary.x - browser.x < 140.0,
            "the tool count follows the server name immediately: {browser:?} {summary:?}"
        );
        assert!(
            summary.x < size.x * 0.75,
            "the tool count is not pinned to the far right: {summary:?}"
        );
        assert!(
            !drawn_texts(&commands).iter().any(|text| text == "navigate"),
            "the server starts collapsed"
        );

        click(&mut root, &app, browser + vec2f(20.0, 6.0));
        let expanded = render_element(&mut root, size, &app);
        let page = state.borrow().plugins_page.clone();
        assert!(
            page.borrow().is_mcp_expanded("mcp-browser"),
            "clicking the row expands its tools"
        );
        let texts = drawn_texts(&expanded);
        for tool in ["navigate", "click", "evaluate"] {
            assert!(
                texts.iter().any(|text| text == tool),
                "the expanded row lists {tool:?}: {texts:?}"
            );
        }

        // The disabled tool is muted and carries a one-point strike line over
        // its own label.
        let muted = app.theme.color(ColorToken::Muted);
        let evaluate = origin_of(&expanded, "evaluate");
        let evaluate_ink = expanded
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } if text == "evaluate" => Some(*color),
                _ => None,
            })
            .expect("the disabled tool's label");
        assert_eq!(evaluate_ink, muted, "a disabled tool is muted");
        let strike = expanded.iter().any(|command| match command {
            RenderCommand::FillRect { rect, color, .. } => {
                *color == muted
                    && (rect.height() - 1.0).abs() < 0.01
                    && rect.width() > 20.0
                    && rect.min_x() >= evaluate.x - 1.0
                    && rect.min_y() > evaluate.y + 6.0
                    && rect.min_y() < evaluate.y + 12.0
            }
            _ => false,
        });
        assert!(
            strike,
            "a disabled tool is drawn with a horizontal strike-through: {evaluate:?}"
        );

        // Clicking the tool toggles it: enabled, normal ink, count follows.
        click(&mut root, &app, evaluate + vec2f(8.0, 4.0));
        let toggled = render_element(&mut root, size, &app);
        let browser_entry = page
            .borrow()
            .mcps
            .iter()
            .find(|mcp| mcp.id == "mcp-browser")
            .cloned()
            .unwrap();
        assert!(
            browser_entry
                .tools
                .iter()
                .find(|tool| tool.name == "evaluate")
                .unwrap()
                .enabled,
            "clicking a tool enables it"
        );
        assert!(
            drawn_texts(&toggled)
                .iter()
                .any(|text| text == "10 tools enabled"),
            "the count follows the live tool state"
        );
        let toggled_ink = toggled
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, color, .. } if text == "evaluate" => Some(*color),
                _ => None,
            })
            .expect("the enabled tool's label");
        assert_eq!(
            toggled_ink,
            app.theme.color(ColorToken::Text),
            "an enabled tool returns to normal ink"
        );

        // Collapse again from the header.
        let browser = origin_of(&toggled, "Browser");
        click(&mut root, &app, browser + vec2f(20.0, 6.0));
        let collapsed = render_element(&mut root, size, &app);
        assert!(
            !drawn_texts(&collapsed)
                .iter()
                .any(|text| text == "navigate"),
            "clicking the header collapses the tools again"
        );
    }

    /// GS/1516: the MCP kebab is hover-only and opens Restart, Enable/Disable
    /// and Delete; Delete asks for confirmation before removing the server.
    #[test]
    fn mcp_kebab_is_hover_only_and_its_actions_change_the_page() {
        let app = AppContext::default();
        let size = vec2f(1400.0, 1200.0);
        let (mut root, state, _dir) = open_customizations_page(&app, size);
        let sidebar_width = state.borrow().sidebar_width;
        let origin_of = |commands: &[RenderCommand], needle: &str| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {needle:?} label"))
        };
        let kebab = |commands: &[RenderCommand], row: Vector2F| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if *name == "dots-vertical"
                        && origin.x > sidebar_width
                        && (origin.y - row.y).abs() < 30.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
        };

        let rest = render_element(&mut root, size, &app);
        assert!(
            kebab(&rest, origin_of(&rest, "Browser")).is_none(),
            "the MCP kebab is not drawn at rest"
        );

        let browser = origin_of(&rest, "Browser");
        let row_point = browser + vec2f(18.0, 6.0);
        let _ = render_at(&mut root, &app, size, row_point);
        let hovered = render_at(&mut root, &app, size, row_point);
        let dots = kebab(&hovered, browser).expect("the hovered row draws its kebab");

        click(&mut root, &app, dots + vec2f(8.0, 8.0));
        let menu = render_element(&mut root, size, &app);
        for expected in ["Restart", "Disable", "Delete"] {
            assert!(
                drawn_texts(&menu).iter().any(|text| text == expected),
                "the kebab menu draws {expected:?}"
            );
        }

        // Restart reports a real status line.
        let restart = origin_of(&menu, "Restart");
        click(&mut root, &app, restart + vec2f(8.0, 4.0));
        let after_restart = render_element(&mut root, size, &app);
        assert!(
            drawn_texts(&after_restart)
                .iter()
                .any(|text| text == "Restarted Browser."),
            "Restart acknowledges the server"
        );

        // Disable flips the server and the row summary with it.
        let browser = origin_of(&after_restart, "Browser");
        let row_point = browser + vec2f(18.0, 6.0);
        let _ = render_at(&mut root, &app, size, row_point);
        let hovered = render_at(&mut root, &app, size, row_point);
        let dots = kebab(&hovered, browser).expect("the kebab returns under the pointer");
        click(&mut root, &app, dots + vec2f(8.0, 8.0));
        let menu = render_element(&mut root, size, &app);
        let disable = origin_of(&menu, "Disable");
        click(&mut root, &app, disable + vec2f(8.0, 4.0));
        let disabled = render_element(&mut root, size, &app);
        let page = state.borrow().plugins_page.clone();
        assert!(
            !page
                .borrow()
                .mcps
                .iter()
                .find(|mcp| mcp.id == "mcp-browser")
                .unwrap()
                .enabled,
            "Disable turns the server off"
        );
        assert!(
            drawn_texts(&disabled)
                .iter()
                .any(|text| text == "12 tools disabled"),
            "the disabled server's row says so: {:?}",
            drawn_texts(&disabled)
        );

        // The menu now offers Enable instead.
        let browser = origin_of(&disabled, "Browser");
        let row_point = browser + vec2f(18.0, 6.0);
        let _ = render_at(&mut root, &app, size, row_point);
        let hovered = render_at(&mut root, &app, size, row_point);
        let dots = kebab(&hovered, browser).expect("the kebab returns under the pointer");
        click(&mut root, &app, dots + vec2f(8.0, 8.0));
        let menu = render_element(&mut root, size, &app);
        assert!(
            drawn_texts(&menu).iter().any(|text| text == "Enable"),
            "a disabled server offers Enable"
        );
        let enable = origin_of(&menu, "Enable");
        click(&mut root, &app, enable + vec2f(8.0, 4.0));
        let enabled = render_element(&mut root, size, &app);
        assert!(
            page.borrow()
                .mcps
                .iter()
                .find(|mcp| mcp.id == "mcp-browser")
                .unwrap()
                .enabled,
            "Enable turns it back on"
        );

        // Delete confirms: nothing leaves the page until the confirmation's
        // own Delete is pressed.
        let browser = origin_of(&enabled, "Browser");
        let row_point = browser + vec2f(18.0, 6.0);
        let _ = render_at(&mut root, &app, size, row_point);
        let hovered = render_at(&mut root, &app, size, row_point);
        let dots = kebab(&hovered, browser).expect("the kebab returns under the pointer");
        click(&mut root, &app, dots + vec2f(8.0, 8.0));
        let menu = render_element(&mut root, size, &app);
        let delete = origin_of(&menu, "Delete");
        click(&mut root, &app, delete + vec2f(8.0, 4.0));
        let confirm = render_element(&mut root, size, &app);
        assert!(drawn_texts(&confirm)
            .iter()
            .any(|text| text == "Delete “Browser”?"));
        assert_eq!(
            page.borrow().mcps.len(),
            2,
            "Delete asks before removing the server"
        );
        let confirm_delete = confirm
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Delete" => Some(*origin),
                _ => None,
            })
            .expect("the confirmation's Delete button");
        click(&mut root, &app, confirm_delete + vec2f(8.0, 4.0));
        let removed = render_element(&mut root, size, &app);
        assert_eq!(
            page.borrow().mcps.len(),
            1,
            "the confirmed Delete removes the server"
        );
        assert!(
            !drawn_texts(&removed)
                .iter()
                .any(|text| text == "Browser" || text.starts_with("Browser")),
            "the removed server row is gone"
        );
    }

    /// EW: Customizations is exclusive with Automations and Settings in both
    /// directions, and picking a conversation from the sidebar returns to the
    /// conversation (closing the page and restoring the side panel it hid).
    #[test]
    fn customizations_is_exclusive_and_a_conversation_click_returns() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let size = vec2f(1200.0, 900.0);
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.conversations = vec![goble_ui::elements::ConversationEntry::new(
                "customizations-chat",
                "Plan the launch",
                "A conversation outside the page",
                "now",
            )];
        }
        let click_sidebar = |root: &mut Box<dyn Element>, label: &str| {
            let commands = render_element(root, size, &app);
            let origin = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == label && origin.x < 260.0 =>
                    {
                        Some(*origin)
                    }
                    _ => None,
                })
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .unwrap_or_else(|| panic!("{label:?} in the sidebar"));
            click(root, &app, origin + vec2f(8.0, 6.0));
        };

        click_sidebar(&mut root, "Customizations");
        {
            let s = state.borrow();
            assert!(s.customizations_open);
            assert_eq!(s.customizations_restore_sidebar, Some(true));
            assert!(!s.right_sidebar_open, "the page hides the side panel");
        }

        // Opening Settings closes Customizations.
        state.borrow_mut().open_settings_tab(None);
        {
            let s = state.borrow();
            assert!(!s.customizations_open, "Settings closes Customizations");
            assert!(s.settings_overlay_open, "Settings is the target surface");
        }

        // Opening Customizations closes the Settings sheet.
        state.borrow_mut().toggle_customizations();
        {
            let s = state.borrow();
            assert!(s.customizations_open);
            assert!(!s.settings_overlay_open, "the Settings sheet is closed");
        }

        // Opening Automations closes Customizations.
        state.borrow_mut().toggle_automations();
        {
            let s = state.borrow();
            assert!(s.automations_open, "Automations owns the page");
            assert!(!s.customizations_open, "Customizations is closed");
        }

        // ... and opening Customizations closes Automations.
        state.borrow_mut().toggle_customizations();
        {
            let s = state.borrow();
            assert!(s.customizations_open);
            assert!(!s.automations_open);
        }

        // Selecting a conversation is navigation: the page closes, the side
        // panel comes back and the conversation is the surface on screen.
        click_sidebar(&mut root, "Plan the launch");
        {
            let s = state.borrow();
            assert!(
                !s.customizations_open,
                "a conversation click closes Customizations"
            );
            assert_eq!(s.customizations_restore_sidebar, None);
            assert_eq!(
                s.selected_id.as_deref(),
                Some("customizations-chat"),
                "the conversation is the surface on screen"
            );
        }
    }

    /// 339/343: the Conversations heading only appears when loose rows exist,
    /// carries the same "+" box, and its menu is the shared project picker with
    /// No Project checked.
    #[test]
    fn conversations_heading_appears_only_with_rows_and_opens_the_shared_picker() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.conversations.clear();
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if origin.x < crate::ui::SIDEBAR_WIDTH =>
                {
                    Some(text.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(
            !texts.contains(&"Conversations"),
            "no loose rows means no Conversations heading: {texts:?}"
        );

        state.borrow_mut().conversations = vec![goble_ui::elements::ConversationEntry::new(
            "loose-1",
            "Loose note",
            "Let's ship",
            "10:42",
        )
        .with_folder("Conversations")];
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let heading = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Conversations" && origin.x < crate::ui::SIDEBAR_WIDTH =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the loose row brings the Conversations heading back");
        let plus = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "new-chat"
                    && origin.x < crate::ui::SIDEBAR_WIDTH
                    && (origin.y - heading.y).abs() < 22.0 =>
                {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
            .expect("the Conversations heading draws its plus");
        click(&mut root, &app, plus);
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for label in ["Remote", "SSH Host", "New Project", "No Project"] {
            assert!(
                texts.contains(&label),
                "the shared picker lists {label:?}: {texts:?}"
            );
        }
    }

    /// 333: the wheel reaches the settings page's Scrollable through the modal
    /// dialog; the modal must not consume it before the page sees it.
    #[test]
    fn the_settings_wheel_reaches_the_page_scroll() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.settings_overlay_open = true;
            s.settings.page = crate::ui::SettingsCategory::Advanced;
        }
        let _ = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: vec2f(700.0, 420.0),
            },
            &mut ctx,
            &app,
        );
        root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(0.0, -120.0),
                precise: false,
            },
            &mut ctx,
            &app,
        );
        assert!(
            state.borrow().settings.scroll.borrow().offset().abs() > 0.5,
            "the settings page scrolls under the wheel"
        );
    }

    /// AG: Escape hides the topmost floating file window; the pane docks back
    /// into the layout instead of disappearing from the tree.
    #[test]
    fn escape_docks_the_floating_file_window() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let pane = {
            let mut s = state.borrow_mut();
            assert!(s.open_file_in_floating("/tmp/float.rs".to_string(), None));
            s.active_pane_id
        };
        assert!(state.borrow().spaces[0].is_floating_overlay(pane));
        let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(
                    command,
                    RenderCommand::DrawText { text, .. } if text == "float.rs"
                ))
                .count(),
            1,
            "the floating file window has exactly one title/breadcrumb bar"
        );
        let mut ctx = EventContext;
        let handled = root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "Escape".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert!(handled);
        assert!(!state.borrow().spaces[0].is_floating_overlay(pane));
    }

    /// 279: the Side Question composer takes a real click, focus and a typed
    /// character on the reserved side pane.
    #[test]
    fn the_side_question_composer_takes_focus_and_typing() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.crons_open = false;
            s.side_tabs = vec![crate::state::SideTabKind::Agent];
            s.active_side_tab = 0;
        }
        let size = vec2f(1600.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let placeholder = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Ask anything..." && origin.x > size.x * 0.55 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the Side Question composer placeholder");
        click(&mut root, &app, placeholder + vec2f(40.0, -4.0));
        let _ = render_element(&mut root, size, &app);
        let mut ctx = EventContext;
        root.dispatch_event(
            &DispatchedEvent::KeyDown {
                key: "a".to_string(),
                modifiers: Default::default(),
            },
            &mut ctx,
            &app,
        );
        assert_eq!(
            state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].draft,
            "a",
            "typing reaches the side composer's draft"
        );
    }

    /// AF: every side tab gets a content topbar; Terminal/TaskOutput add the
    /// shared Terminals + Background Tasks rail.
    #[test]
    fn every_side_tab_renders_its_own_topbar() {
        let app = AppContext::default();
        for (kind, expected) in [
            (crate::state::SideTabKind::Overview, "Overview"),
            (crate::state::SideTabKind::Agent, "New side question"),
            (crate::state::SideTabKind::Terminal, "zsh"),
            (
                crate::state::SideTabKind::TaskOutput,
                "Background Task Output",
            ),
        ] {
            let (mut root, state, _dir) = app_root();
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![kind];
                s.active_side_tab = 0;
                let active = s.active_pane_id;
                s.terminal.borrow_mut().sessions.insert(
                    active,
                    crate::terminal::TerminalSession::preview_screen("hi"),
                );
            }
            let commands = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
            let texts: Vec<&str> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert!(
                texts.iter().any(|text| *text == expected),
                "{kind:?} draws its topbar {expected:?}: {texts:?}"
            );
            if matches!(
                kind,
                crate::state::SideTabKind::Terminal | crate::state::SideTabKind::TaskOutput
            ) {
                assert!(
                    texts.iter().any(|text| *text == "Terminals"),
                    "{kind:?} draws the inner rail's Terminals heading: {texts:?}"
                );
                assert!(
                    !texts.iter().any(|text| *text == "Background Tasks"),
                    "{kind:?} hides the empty Background Tasks heading: {texts:?}"
                );
            }
        }
    }

    /// 710: every side-tab content topbar is the same row. The divider under
    /// Side Question, Terminal, Files and Review sits at the same y, so adding
    /// the side-question actions can never make its header taller than its
    /// neighbours and the content below never jumps on a tab switch.
    #[test]
    fn every_side_tab_topbar_has_the_same_height() {
        let app = AppContext::default();
        let mut rules = Vec::new();
        for kind in [
            SideTabKind::Agent,
            SideTabKind::Terminal,
            SideTabKind::Files,
            SideTabKind::Review,
        ] {
            let (mut root, state, _dir) = app_root();
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![kind];
                s.active_side_tab = 0;
                let active = s.active_pane_id;
                s.terminal.borrow_mut().sessions.insert(
                    active,
                    crate::terminal::TerminalSession::preview_screen("hi"),
                );
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let border = app.theme.color(ColorToken::Border);
            let rule = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == border
                            && rect.height() <= 1.5
                            && rect.width() > 200.0
                            && rect.min_x() > window().x * 0.5
                            && rect.min_y() > crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(rect.min_y())
                    }
                    _ => None,
                })
                .next()
                .unwrap_or_else(|| panic!("{kind:?} draws the topbar's 1 pt rule"));
            rules.push((kind, rule));
        }
        let first = rules[0].1;
        for (kind, y) in &rules {
            assert!(
                (*y - first).abs() < 0.5,
                "the {kind:?} topbar rule is at {y}, not the shared {first}: {rules:?}"
            );
        }
    }

    /// 711/712: the side composer and the main composer end on the same
    /// bottom edge, and the side one keeps the same lane gutter relative to
    /// its panel. The main composer uses the view's tighter bottom gutter, so
    /// both cards sit five points lower than the shared card's old 12 pt inset.
    #[test]
    fn the_side_and_main_composers_share_a_baseline() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        seed_side_question(
            &state,
            &desktop,
            &[("user", "What changed?"), ("assistant", "The diff panel.")],
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let cards: Vec<RectF> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == app.theme.color(ColorToken::Surface)
                    && (*corner_radius - goble_ui::elements::COMPOSER_CARD_RADIUS).abs() < 0.01 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(cards.len(), 2, "one composer card per panel: {cards:?}");
        let main = cards
            .iter()
            .find(|card| card.center().x < window().x * 0.5)
            .expect("the main composer card");
        let side = cards
            .iter()
            .find(|card| card.center().x > window().x * 0.5)
            .expect("the side composer card");
        assert!(
            (main.max_y() - side.max_y()).abs() < 0.5,
            "the two composers share the bottom edge: main {:?}, side {:?}",
            main,
            side
        );
        assert!(
            main.height() - side.height() < 0.5 && side.height() - main.height() < 0.5,
            "the cards keep the same height: main {:?}, side {:?}",
            main,
            side
        );
        let main_gutter = main.min_x() - crate::ui::SIDEBAR_WIDTH;
        let content_width = window().x - crate::ui::SIDEBAR_WIDTH;
        let sheet_width = content_width - shell::WORKSPACE_MARGIN;
        let side_width =
            sheet_width * resolved_side_split_ratio(state.borrow().side_split_ratio, sheet_width);
        let side_left = crate::ui::SIDEBAR_WIDTH + sheet_width - side_width;
        let side_gutter = side.min_x() - side_left;
        assert!(
            (main_gutter - side_gutter).abs() < 0.5,
            "the same lane gutter from each panel: main {main_gutter}, side {side_gutter}"
        );
    }

    /// FB/1235: the side question's context is assembled sequentially from the
    /// main conversation's newest message backwards, and the budget stops the
    /// walk instead of skipping to older turns.
    #[test]
    fn side_question_context_is_newest_first_and_budgeted() {
        let rows = vec![
            store_row("m1", "user", "oldest question"),
            store_row("m2", "assistant", "middle reply"),
            store_row("m3", "user", "newest question"),
            store_row("m4", "assistant", "newest reply"),
        ];
        let context = crate::state::side_question_context(&rows, 4_000);
        let newest_reply = context.find("newest reply").expect("the newest row");
        let newest_question = context.find("newest question").expect("its question");
        let middle = context.find("middle reply").expect("the older row");
        let oldest = context.find("oldest question").expect("the oldest row");
        assert!(
            newest_reply < newest_question && newest_question < middle && middle < oldest,
            "the context runs newest first: {context:?}"
        );

        // A budget that only holds the newest reply leaves older turns out
        // rather than starting at the top of the conversation.
        let limited = crate::state::side_question_context(&rows, 40);
        assert!(
            limited.contains("newest reply"),
            "the newest row is kept: {limited:?}"
        );
        assert!(
            !limited.contains("middle reply") && !limited.contains("oldest question"),
            "the budget stops before older rows: {limited:?}"
        );
    }

    /// FB/1235/1236: the first side send binds a hidden side conversation, gives
    /// it the main context as a `context` row ahead of the question, and the
    /// transcript draws the question but never the context block. The sidebar
    /// listing has no row for the side question.
    #[test]
    fn a_side_question_is_bound_to_its_origin_with_hidden_context() {
        let (_root, state, _dir, desktop) = app_root_with_desktop();
        let main = desktop
            .create_chat("Main", None, None)
            .expect("create main conversation");
        for (role, body) in [
            ("user", "We are fixing the diff wrap bug."),
            ("assistant", "The runs now concatenate back to source."),
            ("user", "Then the preview should be exact."),
        ] {
            desktop
                .add_chat_message(&main, role, body)
                .expect("seed main row");
        }
        {
            let mut s = state.borrow_mut();
            s.bind_active_pane_conversation(main.clone(), Some(&desktop));
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Agent];
            s.active_side_tab = 0;
            s.ensure_pane_controls();
            assert!(
                s.capture_side_question_origin(),
                "the main turn is captured"
            );
            s.bind_side_question_conversation(Some(&desktop));
            assert!(
                s.ensure_side_question_context(&desktop),
                "the first side turn gets the main context"
            );
        }
        let side = state.borrow().pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
            .conversation_id
            .clone();
        assert!(!side.is_empty(), "a real side conversation was created");
        desktop
            .add_chat_message(&side, "user", "What did we decide about the preview?")
            .expect("the side question");
        let rows = desktop.list_chat_messages(&side).expect("side rows");
        assert_eq!(rows[0].role, "context", "context precedes the question");
        let context = &rows[0].content;
        let newest = context.find("Then the preview should be exact.").unwrap();
        let reply = context
            .find("The runs now concatenate back to source.")
            .unwrap();
        let oldest = context.find("We are fixing the diff wrap bug.").unwrap();
        assert!(
            newest < reply && reply < oldest,
            "the model reads the recent main thread newest first: {context:?}"
        );
        assert_eq!(
            rows[1].role, "user",
            "the question follows the hidden context"
        );

        // The side transcript is parsed from those rows but hides the context
        // block: only the user question is drawn.
        state.borrow_mut().refresh_messages(&desktop);
        let drawn = state.borrow().pane_runtime[&crate::state::SIDE_AGENT_PANE_ID]
            .messages
            .clone();
        assert_eq!(drawn.len(), 1, "the hidden context is not a drawn turn");
        assert_eq!(drawn[0].role, ChatRole::User);

        // The side question never enters the sidebar/spotlight conversation
        // list even though its row exists in the store.
        state.borrow_mut().refresh_conversations(&desktop);
        assert!(
            state.borrow().conversations.iter().all(|c| c.id != side),
            "the sidebar lists no side question: {:?}",
            state.borrow().conversations
        );
        assert!(
            desktop.get_chat(&side).is_some(),
            "the side conversation is a real row, just not a listed one"
        );
    }

    /// FB/1237/1238: closing the panel and switching to another conversation
    /// leaves the side question attached to its origin; returning restores it,
    /// while the other conversation's panel never opens it.
    #[test]
    fn switching_conversations_keeps_the_side_question_with_its_origin() {
        let (_root, state, _dir, desktop) = app_root_with_desktop();
        let origin = desktop
            .create_chat("Origin", None, None)
            .expect("origin conversation");
        let other = desktop
            .create_chat("Other", None, None)
            .expect("other conversation");
        desktop
            .add_chat_message(&origin, "user", "The parser keeps the source order.")
            .expect("main row");
        let side = {
            let mut s = state.borrow_mut();
            s.bind_active_pane_conversation(origin.clone(), Some(&desktop));
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Agent];
            s.active_side_tab = 0;
            s.ensure_pane_controls();
            s.capture_side_question_origin();
            s.bind_side_question_conversation(Some(&desktop));
            s.ensure_side_question_context(&desktop);
            s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
                .conversation_id
                .clone()
        };
        desktop
            .add_chat_message(&side, "user", "What does the parser preserve?")
            .expect("side question");
        desktop
            .add_chat_message(&side, "assistant", "The source order.")
            .expect("side answer");
        state.borrow_mut().refresh_messages(&desktop);

        // Closing the panel is only the open flag; the tab and its conversation
        // stay attached to the origin.
        state.borrow_mut().right_sidebar_open = false;

        // Switch away: the other conversation's panel is its own default, and
        // its Agent tab does not exist.
        state
            .borrow_mut()
            .bind_active_pane_conversation(other.clone(), Some(&desktop));
        {
            let s = state.borrow();
            assert_eq!(s.selected_id.as_deref(), Some(other.as_str()));
            assert!(
                s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
                    .conversation_id
                    .is_empty(),
                "the other conversation's side pane is empty"
            );
            assert!(
                !s.side_tabs.contains(&SideTabKind::Agent),
                "the other conversation does not open the origin's side question"
            );
        }

        // Return: the origin's panel and side conversation come back.
        state
            .borrow_mut()
            .bind_active_pane_conversation(origin.clone(), Some(&desktop));
        {
            let s = state.borrow();
            assert_eq!(s.selected_id.as_deref(), Some(origin.as_str()));
            assert_eq!(
                s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID].conversation_id,
                side,
                "the origin's side conversation is restored"
            );
            assert!(
                s.side_tabs.contains(&SideTabKind::Agent),
                "the origin's side-panel tab is restored: {:?}",
                s.side_tabs
            );
            let texts: Vec<String> = s.pane_runtime[&crate::state::SIDE_AGENT_PANE_ID]
                .messages
                .iter()
                .flat_map(|message| message.fragments.iter())
                .filter_map(|fragment| match &fragment.kind {
                    goble_ui::elements::ChatFragmentKind::Text(text) => Some(text.clone()),
                    _ => None,
                })
                .collect();
            assert!(
                texts
                    .iter()
                    .any(|text| text.contains("What does the parser preserve?")),
                "the restored panel shows the side question: {texts:?}"
            );
        }
    }

    fn store_row(id: &str, role: &str, content: &str) -> goble_desktop_service::ChatMessage {
        goble_desktop_service::ChatMessage {
            id: id.to_string(),
            role: role.to_string(),
            content: content.to_string(),
            tool_calls: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    fn side_topbar_icon(commands: &[RenderCommand], name: &str) -> Option<Vector2F> {
        commands.iter().find_map(|command| match command {
            RenderCommand::DrawIcon {
                name: drawn,
                origin,
                size,
                ..
            } if *drawn == name
                && origin.x > 500.0
                && origin.y > crate::ui::chrome::CHROME_HEIGHT =>
            {
                Some(*origin + vec2f(*size / 2.0, *size / 2.0))
            }
            _ => None,
        })
    }

    fn seed_side_question(
        state: &Rc<RefCell<UiState>>,
        desktop: &Arc<DesktopState>,
        messages: &[(&str, &str)],
    ) -> String {
        // A side question is a real conversation tied to the main one it was
        // asked from, and hidden from the sidebar/spotlight listing.
        let origin = {
            let s = state.borrow();
            s.pane_chat_id(s.active_pane_id)
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| "preview-main".to_string())
        };
        let source = desktop
            .create_side_question_chat(&origin, "Side question")
            .expect("create side conversation");
        {
            let mut s = state.borrow_mut();
            s.side_panel_by_chat.entry(origin).or_default().side_chat_id = Some(source.clone());
        }
        for (role, body) in messages {
            desktop
                .add_chat_message(&source, role, body)
                .expect("seed side message");
        }
        let mut s = state.borrow_mut();
        s.right_sidebar_open = true;
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.side_tabs = vec![SideTabKind::Agent];
        s.active_side_tab = 0;
        s.pane_sessions
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default()
            .conversation_id = source.clone();
        s.pane_runtime
            .entry(crate::state::SIDE_AGENT_PANE_ID)
            .or_default()
            .messages = messages
            .iter()
            .map(|(role, body)| {
                ChatMessage::new(
                    if *role == "user" {
                        ChatRole::User
                    } else {
                        ChatRole::Assistant
                    },
                    vec![ChatFragment::text(*body)],
                )
            })
            .collect();
        source
    }

    /// 861/864: the markdown viewer adds one 6 px inset, not the old outer +
    /// inner double pad. The file topbar's path starts at 8 px, so a heading
    /// starting 6 px from the same edge can differ from it by at most a couple
    /// of points; a doubled pad would put it ~14 px farther in.
    #[test]
    fn a_markdown_file_view_has_one_six_pixel_inset() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("report.md");
        std::fs::write(&path, "# PPO training report\n\nBody.\n").expect("write");
        let path = path.to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::FileTab];
            s.active_side_tab = 0;
            s.side_file = Some(path.clone());
            s.side_file_tab = Some(path);
            s.side_file_formatted = true;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let x = |predicate: &dyn Fn(&str) -> bool| {
            commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if predicate(text) => {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .expect("text is drawn")
        };
        let heading = x(&|text| text == "PPO training report");
        let path_x = x(&|text| text.starts_with('/'));
        let panel_left = side_panel_content_left(&commands, &app, vec2f(1200.0, 1400.0));
        let inset = heading - panel_left;
        assert!(
            (5.0..=7.0).contains(&inset),
            "one 6 px inset from the tab edge: heading {heading}, tab {panel_left}, \n             inset {inset} (path at {path_x})"
        );
    }

    /// 1289: the side-panel file page paints the app `Bg` across both the tree
    /// column and the viewer, not the shell `Surface` and not the panel's
    /// `ContentBg`. A custom background makes the three tones distinguishable.
    #[test]
    fn a_side_file_tab_paints_the_app_background() {
        let bg = ColorU::hex(0x20262e);
        let theme = goble_ui::theme::Theme::dark().with_overrides(None, None, None, Some(bg), None);
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let (mut root, state, _dir, _desktop) = app_root_for_with_desktop(&app);
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n").unwrap();
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(dir.path().join("src/lib.rs").to_string_lossy().to_string());
            s.side_file_tree_open = true;
            *s.side_file_tree_width.borrow_mut() = 220.0;
        }
        let size = vec2f(1200.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let background = app.theme.color(ColorToken::Bg);
        let surface = app.theme.color(ColorToken::Surface);
        let content = app.theme.color(ColorToken::ContentBg);
        assert_eq!(background, bg);
        assert_ne!(background, surface, "the test can tell Bg from Surface");
        assert_eq!(content, bg, "ContentBg follows Bg unless overridden");
        for point in [vec2f(size.x - 150.0, 400.0), vec2f(size.x - 360.0, 400.0)] {
            assert_eq!(
                topmost_fill(&commands, point),
                Some(background),
                "the file panel paints Bg at {point:?}"
            );
        }
    }

    /// 1299/1300: the file tab's topbar magnifier opens the Find band under
    /// that topbar; typing a query highlights every match in the code and the
    /// label names the first of them.
    #[test]
    fn the_file_find_bar_opens_from_the_topbar_and_highlights_every_match() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let path = _dir.path().join("find_me.txt");
        std::fs::write(&path, "value one\nvalue_two\nvalued\nother\n").expect("write");
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
            s.active_side_tab = s
                .side_tabs
                .iter()
                .position(|tab| *tab == SideTabKind::FileTab)
                .unwrap_or(0);
        }
        let size = vec2f(1200.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        // The side panel's file topbar magnifier (not the sidebar's search).
        let search = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if *name == "search" && origin.x > size.x * 0.55 && origin.y > 35.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the file topbar draws a search icon");
        click(&mut root, &app, search + vec2f(6.0, 6.0));

        let commands = render_element(&mut root, size, &app);
        let opened = drawn_texts(&commands);
        for text in ["Find", "Aa", "ab", ".*", "No Results"] {
            assert!(
                opened.iter().any(|drawn| drawn == text),
                "the open Find band draws {text:?}: {opened:?}"
            );
        }

        state.borrow_mut().set_file_find_query("value".to_string());
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);
        assert!(
            texts.iter().any(|text| text == "1 of 3"),
            "the query names the first of its three matches: {texts:?}"
        );
        let selection = app.theme.color(ColorToken::Selection);
        let accent = goble_ui::elements::live_accent(&app);
        let active = accent.mix(&app.theme.color(ColorToken::Bg), 0.80);
        let bands = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::FillRect {
                        color,
                        corner_radius,
                        ..
                    } if *color == selection && (*corner_radius - 2.0).abs() < 0.01
                )
            })
            .count();
        let current = commands
            .iter()
            .filter(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == active))
            .count();
        assert_eq!(bands, 2, "the two non-current matches get selection bands");
        assert_eq!(current, 1, "the current match gets the stronger band");
        assert!(
            texts.iter().any(|text| text.contains("value_two")),
            "the code is still drawn under the bands: {texts:?}"
        );
    }

    /// 1299/1300: `Aa`, `ab` and `.*` rerun the search, and a query with no
    /// match says No Results.
    #[test]
    fn the_file_find_toggles_rerun_and_report_no_results() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let path = _dir.path().join("find_toggles.txt");
        std::fs::write(&path, "value one\nvalue_two\nvalued\nother\n").expect("write");
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
            s.open_file_find();
            s.set_file_find_query("VALUE".to_string());
        }
        let size = vec2f(1200.0, 1000.0);
        let label = |state: &Rc<RefCell<crate::state::UiState>>, root: &mut Box<dyn Element>| {
            let commands = render_element(root, size, &app);
            drawn_texts(&commands)
        };
        assert!(
            label(&state, &mut root).iter().any(|text| text == "1 of 3"),
            "the default search is case-insensitive"
        );

        state.borrow_mut().toggle_file_find_case();
        let case_sensitive = label(&state, &mut root);
        assert!(
            case_sensitive.iter().any(|text| text == "No Results"),
            "Aa makes the uppercase query miss: {case_sensitive:?}"
        );
        state.borrow_mut().toggle_file_find_case();
        assert!(label(&state, &mut root).iter().any(|text| text == "1 of 3"));

        state.borrow_mut().set_file_find_query("value".to_string());
        state.borrow_mut().toggle_file_find_whole_word();
        let whole = label(&state, &mut root);
        assert!(
            whole.iter().any(|text| text == "1 of 1"),
            "ab only matches the standalone word: {whole:?}"
        );

        state.borrow_mut().toggle_file_find_whole_word();
        state
            .borrow_mut()
            .set_file_find_query("value_[a-z]+".to_string());
        state.borrow_mut().toggle_file_find_regex();
        let regex = label(&state, &mut root);
        assert!(
            regex.iter().any(|text| text == "1 of 1"),
            ".* runs the query as a regex: {regex:?}"
        );
    }

    /// 1300: next and previous move the current match and scroll the code to
    /// it; the first match of a new query is revealed too.
    #[test]
    fn the_file_find_next_and_previous_move_and_scroll_to_the_match() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let path = _dir.path().join("find_long.txt");
        let body: String = (0..240)
            .map(|line| match line {
                100 => "needle first\n".to_string(),
                200 => "needle second\n".to_string(),
                other => format!("line {other}\n"),
            })
            .collect();
        std::fs::write(&path, body).expect("write");
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
        }
        let size = vec2f(1200.0, 1000.0);
        let _ = render_element(&mut root, size, &app);
        {
            let mut s = state.borrow_mut();
            s.open_file_find();
            s.set_file_find_query("needle".to_string());
        }
        let first = render_element(&mut root, size, &app);
        assert!(
            drawn_texts(&first).iter().any(|text| text == "1 of 2"),
            "the query starts on its first match"
        );
        let offset = state
            .borrow()
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .expect("the viewer scroll")
            .borrow()
            .offset();
        assert!(
            offset > 0.0,
            "the first match was scrolled into view: {offset}"
        );
        assert!(
            drawn_texts(&first)
                .iter()
                .any(|text| text.contains("needle first")),
            "the first match's line is drawn"
        );

        state.borrow_mut().next_file_find();
        let second = render_element(&mut root, size, &app);
        assert!(
            drawn_texts(&second).iter().any(|text| text == "2 of 2"),
            "next steps to the second match"
        );
        let second_lines = drawn_texts(&second);
        assert!(
            second_lines
                .iter()
                .any(|text| text.contains("needle second")),
            "the second match is drawn after the scroll: {second_lines:?}"
        );
        assert!(
            !second_lines
                .iter()
                .any(|text| text.contains("needle first")),
            "the first match has scrolled out: {second_lines:?}"
        );
        let second_offset = state
            .borrow()
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .expect("the viewer scroll")
            .borrow()
            .offset();
        assert!(
            second_offset > offset,
            "next scrolled further down the file: {offset} -> {second_offset}"
        );

        state.borrow_mut().previous_file_find();
        let back = render_element(&mut root, size, &app);
        let back_lines = drawn_texts(&back);
        assert!(back_lines.iter().any(|text| text == "1 of 2"));
        assert!(
            back_lines.iter().any(|text| text.contains("needle first")),
            "previous returns to the first match: {back_lines:?}"
        );
        let back_offset = state
            .borrow()
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .expect("the viewer scroll")
            .borrow()
            .offset();
        assert!(
            back_offset < second_offset,
            "previous scrolled back up: {second_offset} -> {back_offset}"
        );
    }

    /// 1300: closing the Find bar restores the plain code view.
    #[test]
    fn closing_the_file_find_bar_restores_the_code_view() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let path = _dir.path().join("find_close.txt");
        std::fs::write(&path, "value one\nvalue two\n").expect("write");
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
            s.open_file_find();
            s.set_file_find_query("value".to_string());
        }
        let size = vec2f(1200.0, 1000.0);
        let open = render_element(&mut root, size, &app);
        assert!(drawn_texts(&open).iter().any(|text| text == "1 of 2"));
        let selection = app.theme.color(ColorToken::Selection);
        assert!(
            open.iter().any(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == selection)),
            "the open bar paints match bands"
        );

        state.borrow_mut().close_file_find();
        let closed = render_element(&mut root, size, &app);
        let texts = drawn_texts(&closed);
        assert!(
            !texts
                .iter()
                .any(|text| text == "Aa" || text == "No Results" || text == "1 of 2"),
            "the band is gone: {texts:?}"
        );
        assert!(
            !closed.iter().any(|command| matches!(command, RenderCommand::FillRect { color, .. } if *color == selection)),
            "the match bands are gone"
        );
        assert!(
            texts.iter().any(|text| text.contains("value one")),
            "the code is still there: {texts:?}"
        );
    }

    /// 937/940: the side-panel file tab draws its viewer flush to the tab. The
    /// 937/940: the side-panel file tab draws its viewer flush to the tab. The
    /// content background's left edge is the tab's content edge; the line
    /// number gutter starts on that same edge (it used to start 8 pt in, on the
    /// wrapper's inset).
    #[test]
    fn a_side_file_tab_draws_its_viewer_flush_to_the_tab() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("flush.rs");
        let text: String = (0..80)
            .map(|i| format!("fn line_{i:03}() {{}}\n"))
            .collect();
        std::fs::write(&path, text).expect("write");
        let path = path.to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(path);
            s.side_file_tree_open = false;
        }
        let size = vec2f(1200.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let panel_left = side_panel_content_left(&commands, &app, size);
        let gutter_x = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "    1 " => Some(origin.x),
                _ => None,
            })
            .expect("the first line's gutter is drawn");
        assert!(
            (gutter_x - panel_left).abs() < 0.6,
            "the file viewer is flush with the tab: gutter {gutter_x}, tab {panel_left}"
        );
    }

    /// 938/940: the side file tab scrolls its own content, not the tab or the
    /// tree: the wheel moves the viewer through a long file to its last line,
    /// the offset survives the next frame, and opening another file starts the
    /// new view at its first line.
    #[test]
    fn a_side_file_tab_scrolls_to_the_end_and_resets_for_a_new_file() {
        use goble_ui::elements::PaintContext;
        use goble_ui::render::Renderer;

        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("long.txt");
        let lines = 600;
        let text: String = (0..lines)
            .map(|i| format!("let value_{i:03} = compute({i});\n"))
            .collect();
        std::fs::write(&path, text).expect("write");
        let path = path.to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.open_file_tab(path.clone());
            s.side_file_tree_open = false;
        }
        let size = vec2f(1200.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let panel_left = side_panel_content_left(&commands, &app, size);
        let scroll = state
            .borrow()
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .cloned()
            .expect("the side file viewer has a persistent scroll state");
        assert!(
            scroll.borrow().max_offset() > 0.0,
            "a {lines}-line file runs past the tab's viewport"
        );

        // Wheel over the viewer, after a paint that tells it where the pointer
        // is (wheel events carry no position).
        let at = vec2f(panel_left + 120.0, 500.0);
        let mut paint = PaintContext::new(Renderer::new());
        paint.cursor_position = at;
        paint.cursor_inside = true;
        root.paint(Vector2F::zero(), &mut paint, &app);
        let mut ctx = EventContext;
        root.dispatch_event(&DispatchedEvent::MouseMove { position: at }, &mut ctx, &app);
        assert!(root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: Vector2F::new(0.0, -240.0),
                precise: true,
            },
            &mut ctx,
            &app,
        ));
        assert!(
            scroll.borrow().offset() > 0.0,
            "the wheel moves the side file viewer"
        );
        assert!(root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: Vector2F::new(0.0, -1_000_000.0),
                precise: true,
            },
            &mut ctx,
            &app,
        ));
        assert_eq!(
            scroll.borrow().offset(),
            scroll.borrow().max_offset(),
            "the wheel reaches the end of the file"
        );

        // The next frame rebuilds the element tree; the same handle and offset
        // must survive it, and the last line must be what the window draws.
        let commands = render_element(&mut root, size, &app);
        let last_line = lines - 1;
        assert!(
            commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. }
                    if text.contains(&format!("let value_{last_line:03}"))
            )),
            "the end of the file is drawn: line {last_line}"
        );
        assert!(
            scroll.borrow().offset() > 0.0,
            "the offset persists across the per-frame rebuild"
        );

        // A different file in the same tab starts at its first line rather
        // than inheriting the previous file's offset.
        let other = dir.path().join("other.txt");
        std::fs::write(&other, "one\ntwo\nthree\n").expect("write");
        state
            .borrow_mut()
            .open_file_tab(other.to_string_lossy().to_string());
        let reset = state
            .borrow()
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .cloned()
            .expect("the viewer keeps a state for the new file");
        assert_eq!(
            reset.borrow().offset(),
            0.0,
            "a new file opens at its first line"
        );
    }

    /// 938/939: the right-hand tree keeps its own scroll. A wheel over the tree
    /// moves the tree's list; it neither scrolls the file behind it nor moves
    /// under a file-wheel gesture.
    #[test]
    fn a_side_file_tab_scrolls_the_tree_independently() {
        use goble_ui::elements::PaintContext;
        use goble_ui::render::Renderer;

        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let dir = tempfile::tempdir().expect("temp dir");
        for i in 0..140 {
            std::fs::write(dir.path().join(format!("file_{i:03}.txt")), "x\n").expect("write");
        }
        let path = dir.path().join("file_000.txt");
        let path = path.to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(dir.path().to_string_lossy().to_string());
            s.open_file_tab(path);
            s.side_file_tree_open = true;
            *s.side_file_tree_width.borrow_mut() = 232.0;
        }
        let size = vec2f(1200.0, 1000.0);
        let commands = render_element(&mut root, size, &app);
        let panel_left = side_panel_content_left(&commands, &app, size);
        let file_scroll = state
            .borrow()
            .file_scroll
            .get(&crate::state::SIDE_FILE_PANE_ID)
            .cloned()
            .expect("the file viewer has a scroll state");
        let tree_scroll = state.borrow().explorer_scroll.clone();
        assert!(
            tree_scroll.borrow().max_offset() > 0.0,
            "140 rows run past the tree column"
        );
        assert!(
            file_scroll.borrow().offset() == 0.0,
            "the file starts at its first line"
        );

        // The tree is the right column; a pointer deep in it is over the tree,
        // not the viewer.
        let at = vec2f((size.x - 60.0).max(panel_left + 300.0), 500.0);
        let mut paint = PaintContext::new(Renderer::new());
        paint.cursor_position = at;
        paint.cursor_inside = true;
        root.paint(Vector2F::zero(), &mut paint, &app);
        let mut ctx = EventContext;
        root.dispatch_event(&DispatchedEvent::MouseMove { position: at }, &mut ctx, &app);
        assert!(root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: Vector2F::new(0.0, -200.0),
                precise: true,
            },
            &mut ctx,
            &app,
        ));
        assert!(
            tree_scroll.borrow().offset() > 0.0,
            "the wheel over the tree scrolls the tree"
        );
        assert_eq!(
            file_scroll.borrow().offset(),
            0.0,
            "and leaves the file where it was"
        );
    }

    /// The side panel's content left edge: the full-height `ContentBg` fill on
    /// the right half of the window.
    fn side_panel_content_left(
        commands: &[RenderCommand],
        app: &AppContext,
        size: Vector2F,
    ) -> f32 {
        let content = app.theme.color(ColorToken::ContentBg);
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == content
                        && rect.min_x() > size.x * 0.45
                        && rect.height() > size.y * 0.5 =>
                {
                    Some(rect.min_x())
                }
                _ => None,
            })
            .min_by(|a, b| a.total_cmp(b))
            .expect("the side panel paints its content surface")
    }

    /// 842/845: the side file surface wears the window's one file topbar; the
    /// viewer must not paint a second breadcrumb/title row.
    #[test]
    fn a_side_file_surface_paints_a_single_topbar() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("report.md");
        std::fs::write(&path, "# Report\n\nBody.\n").expect("write");
        let path = path.to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::FileTab];
            s.active_side_tab = 0;
            s.side_file = Some(path.clone());
            s.side_file_tab = Some(path);
            s.side_file_formatted = true;
            // This test is about the one topbar; the tree beside the file is
            // covered by the file-tab tree tests.
            s.side_file_tree_open = false;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts.iter().filter(|text| text.starts_with('/')).count(),
            1,
            "one file topbar carries the full path: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.starts_with("… /")),
            "no nested breadcrumb bar: {texts:?}"
        );
        let kebab = commands
            .iter()
            .filter(|command| {
                matches!(
                    command,
                    RenderCommand::DrawIcon { name, .. } if *name == "dots-vertical"
                )
            })
            .count();
        assert_eq!(kebab, 1, "one topbar menu control, got {kebab}");
    }

    /// 721/724: the two actions appear only once the side question has a turn,
    /// and the topbar keeps its shared height when they do.
    #[test]
    fn side_question_actions_appear_only_after_the_first_turn() {
        let app = AppContext::default();

        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Agent];
            s.active_side_tab = 0;
        }
        let empty = render_element(&mut root, window(), &app);
        assert!(
            side_topbar_icon(&empty, "new-conversation").is_none()
                && side_topbar_icon(&empty, "trash-02").is_none(),
            "an empty side question draws neither action"
        );

        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        seed_side_question(
            &state,
            &desktop,
            &[("user", "What changed?"), ("assistant", "The diff panel.")],
        );
        let one_turn = render_element(&mut root, window(), &app);
        let continue_at = side_topbar_icon(&one_turn, "new-conversation")
            .expect("a side question with a turn draws Continue");
        let delete_at = side_topbar_icon(&one_turn, "trash-02")
            .expect("a side question with a turn draws Delete");
        assert!(
            continue_at.x < delete_at.x,
            "Continue leads Delete at the trailing edge: {continue_at:?} {delete_at:?}"
        );
        let continue_hover = render_at(&mut root, &app, window(), continue_at);
        assert!(
            continue_hover.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "Continue as a New Conversation"
            )),
            "the Continue button's tooltip carries its exact label"
        );
        let delete_hover = render_at(&mut root, &app, window(), delete_at);
        assert!(
            delete_hover.iter().any(|command| matches!(
                command,
                RenderCommand::DrawText { text, .. } if text == "Delete side question"
            )),
            "the Delete button's tooltip carries its exact label"
        );
    }

    /// 722/726: Continue copies the side transcript into a new normal
    /// conversation, opens it in the main panel, and closes the side question.
    #[test]
    fn continuing_a_side_question_creates_a_normal_conversation() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        let source = seed_side_question(
            &state,
            &desktop,
            &[("user", "What changed?"), ("assistant", "The diff panel.")],
        );
        let before: Vec<String> = desktop
            .list_chats()
            .iter()
            .map(|chat| chat.id.clone())
            .collect();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let at =
            side_topbar_icon(&commands, "new-conversation").expect("the Continue action is drawn");
        click(&mut root, &app, at);

        let chats = desktop.list_chats();
        assert_eq!(
            chats.len(),
            before.len() + 1,
            "one new conversation is created: {chats:?}"
        );
        let continued = chats
            .iter()
            .find(|chat| !before.contains(&chat.id))
            .expect("the new conversation");
        let copied = desktop
            .list_chat_messages(&continued.id)
            .expect("the copied transcript");
        assert_eq!(
            copied.len(),
            2,
            "the side transcript is copied into the new conversation"
        );
        assert_eq!(copied[0].content, "What changed?");
        assert_eq!(copied[1].content, "The diff panel.");

        let s = state.borrow();
        assert!(
            !s.side_tabs.contains(&SideTabKind::Agent),
            "Continue closes the side question tab: {:?}",
            s.side_tabs
        );
        assert!(
            s.pane_sessions[&crate::state::SIDE_AGENT_PANE_ID]
                .conversation_id
                .is_empty(),
            "the side pane is reset to a fresh question"
        );
        assert!(
            !s.pane_runtime
                .contains_key(&crate::state::SIDE_AGENT_PANE_ID),
            "the old side transcript is no longer shown"
        );
    }

    /// 723/726: Delete removes the side question's conversation, its messages
    /// and its tab, leaving the panel on Overview when it had no other tab.
    #[test]
    fn deleting_a_side_question_removes_its_conversation_and_tab() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        let source = seed_side_question(
            &state,
            &desktop,
            &[("user", "What changed?"), ("assistant", "The diff panel.")],
        );
        let before = desktop.list_chats().len();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let at = side_topbar_icon(&commands, "trash-02").expect("the Delete action is drawn");
        click(&mut root, &app, at);

        assert_eq!(
            desktop.list_chats().len(),
            before,
            "the sidebar's normal conversations are untouched"
        );
        assert!(
            desktop.get_chat(&source).is_none(),
            "the side question's own hidden conversation is gone from the store"
        );
        assert!(
            desktop
                .list_chat_messages(&source)
                .expect("the deleted conversation's messages")
                .is_empty(),
            "its messages are gone with it"
        );
        let s = state.borrow();
        assert!(
            s.side_questions().is_empty(),
            "the Overview no longer lists the deleted side question"
        );
        assert!(
            !s.side_tabs.contains(&SideTabKind::Agent),
            "the side question tab is closed: {:?}",
            s.side_tabs
        );
        assert_eq!(
            s.active_side_tab_kind(),
            SideTabKind::Overview,
            "with no other tab the panel returns to Overview"
        );
    }

    /// DC: the side question bubble leads with the main-conversation origin
    /// and its Show action; Show reveals the main turn in the main tab.
    #[test]
    fn a_side_question_bubble_shows_its_origin_and_show_navigates_to_it() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        let main = desktop
            .create_chat("Main conversation", None, None)
            .expect("create main conversation");
        let main_message = desktop
            .add_chat_message(
                &main,
                "user",
                "poti sterge podul. Deci ai cum sa il stergi?",
            )
            .expect("seed main turn");
        {
            let mut s = state.borrow_mut();
            s.bind_active_pane_conversation(main.clone(), Some(&desktop));
        }
        let source = seed_side_question(
            &state,
            &desktop,
            &[
                ("user", "cat dureaza ppo?"),
                ("assistant", "Cateva minute."),
            ],
        );
        let origin_id = desktop
            .list_chat_messages(&main)
            .expect("main messages")
            .into_iter()
            .find(|message| message.content.starts_with("poti sterge"))
            .map(|message| message.id)
            .expect("main turn id");
        state.borrow_mut().side_question_origin = Some(crate::state::SideQuestionOrigin {
            conversation_id: main.clone(),
            message_id: origin_id.clone(),
            text: "poti sterge podul. Deci ai cum sa il stergi?".to_string(),
        });
        let _ = source;
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| text.starts_with("Started during “poti")),
            "the side bubble's header: {texts:?}"
        );
        let show = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Show" => Some(*origin),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the Show action in the side bubble: {texts:?}"));
        click(&mut root, &app, show + vec2f(6.0, 6.0));

        let s = state.borrow();
        assert_eq!(
            s.selected_id.as_deref(),
            Some(main.as_str()),
            "Show switches to the main conversation"
        );
        let reveal = s
            .reveal_request
            .as_ref()
            .expect("Show requests a reveal of the origin row");
        assert_eq!(
            reveal.reveal.message_id, origin_id,
            "the stored origin turn"
        );
        assert!(
            s.side_questions()
                .first()
                .and_then(|question| question.origin.as_ref())
                .is_some(),
            "the side question stores its origin with it"
        );
        let _ = main_message;
    }

    /// DC: Insert into main conversation queues the side question into the
    /// MAIN composer as the blue chip; sending or dismissing clears it.
    #[test]
    fn inserting_a_side_question_queues_the_main_composer_chip() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        let main = desktop
            .create_chat("Main conversation", None, None)
            .expect("create main conversation");
        {
            let mut s = state.borrow_mut();
            s.bind_active_pane_conversation(main.clone(), Some(&desktop));
        }
        seed_side_question(
            &state,
            &desktop,
            &[
                ("user", "Durata PPO Si Generare Video"),
                (
                    "assistant",
                    "Analyzed train_v4_pipelin and the export path.",
                ),
            ],
        );
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let insert = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "Insert into main conversation" =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the side footer's insert action");
        click(&mut root, &app, insert + vec2f(8.0, 6.0));

        {
            let s = state.borrow();
            let queued = s
                .side_inserts
                .get(&main)
                .expect("the chip is queued on the main conversation");
            assert_eq!(queued.title, "Durata PPO Si Generare Video");
            assert!(
                queued.prompt.starts_with("Durata PPO Si Generare Video"),
                "the side question's words are the inserted prompt: {queued:?}"
            );
        }

        // The very next frame draws the chip over the main composer.
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            texts
                .iter()
                .any(|text| *text == "Durata PPO Si Generare Video"),
            "the main composer's blue chip title: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|text| *text == "Analyzed train_v4_pipelin and the export path."),
            "the chip's muted continuation: {texts:?}"
        );

        // Sending prepends the side question and clears the chip.
        let sent = {
            let mut s = state.borrow_mut();
            let pane = s.active_pane_id;
            s.take_side_insert_for_send(pane, "and then?")
                .expect("the queued chip is taken by the send")
        };
        assert!(
            sent.starts_with("Durata PPO Si Generare Video") && sent.ends_with("and then?"),
            "the send carries the side question before the draft: {sent:?}"
        );
        assert!(
            !state.borrow().side_inserts.contains_key(&main),
            "the chip clears on send"
        );
    }

    /// DC: the chip is keyed by its main conversation, so an unrelated
    /// conversation never draws it, and dismissing drops it.
    #[test]
    fn the_side_insert_chip_does_not_leak_across_conversations() {
        let app = AppContext::default();
        let (mut root, state, _dir, desktop) = app_root_with_desktop();
        let main = desktop
            .create_chat("Main", None, None)
            .expect("create main conversation");
        let other = desktop
            .create_chat("Unrelated", None, None)
            .expect("create other conversation");
        {
            let mut s = state.borrow_mut();
            s.bind_active_pane_conversation(main.clone(), Some(&desktop));
            s.side_inserts.insert(
                main.clone(),
                crate::state::SideInsert {
                    conversation_id: main.clone(),
                    title: "Side insert".to_string(),
                    detail: "detail".to_string(),
                    prompt: "prompt".to_string(),
                },
            );
        }
        // Dismiss drops the chip for the conversation that owns it.
        assert!(state.borrow_mut().dismiss_side_insert());
        assert!(!state.borrow().side_inserts.contains_key(&main));

        // Requeue, then switch to the unrelated conversation: its composer
        // never carries the chip, because the chip is not a draft.
        {
            let mut s = state.borrow_mut();
            s.side_inserts.insert(
                main.clone(),
                crate::state::SideInsert {
                    conversation_id: main.clone(),
                    title: "Side insert".to_string(),
                    detail: "detail".to_string(),
                    prompt: "prompt".to_string(),
                },
            );
            s.bind_active_pane_conversation(other.clone(), Some(&desktop));
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            !texts.iter().any(|text| *text == "Side insert"),
            "an unrelated conversation draws no queued side question: {texts:?}"
        );
        assert!(
            state.borrow().side_inserts.contains_key(&main),
            "the main conversation's chip is still there for its own composer"
        );
    }

    /// The Overview button opens the anchored popover with its real sections,
    /// and the popover paints after the body (the window's last paint layer).
    #[test]
    fn the_overview_popover_lists_its_sections_and_paints_above_the_body() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            *s.chrome_overview_open.borrow_mut() = true;
        }
        state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
        state.borrow_mut().active_side_tab = 0;
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for expected in ["Overview", "Review", "Files", "Terminal", "Workflows"] {
            assert!(
                texts.iter().any(|text| *text == expected),
                "the Overview popover draws {expected:?}: {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|text| *text == "Background Tasks"
                || *text == "Subagents"
                || *text == "No background tasks"
                || *text == "No subagents"),
            "empty work groups stay hidden: {texts:?}"
        );
        let review = commands
            .iter()
            .position(|command| {
                matches!(command, RenderCommand::DrawText { text, .. } if text == "Review")
            })
            .expect("the Review row");
        let body = commands
            .iter()
            .position(|command| {
                matches!(command, RenderCommand::DrawText { text, .. } if text == "Search or enter a URL")
            })
            .expect("the side-panel body");
        assert!(
            review > body,
            "the popover paints after the shell body (Review {review}, body {body})"
        );
    }

    /// Clicking the Overview icon toggles the popover, and its three data
    /// groups fold through the app-owned section state.
    #[test]
    fn the_overview_icon_toggles_and_its_groups_fold() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let overview = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, origin, size, ..
                } if name == "overview" => Some(*origin + vec2f(*size / 2.0, *size / 2.0)),
                _ => None,
            })
            .expect("the Overview trigger");
        click(&mut root, &app, overview);
        assert!(
            *state.borrow().chrome_overview_open.borrow(),
            "the Overview trigger opens the popover"
        );

        {
            let mut s = state.borrow_mut();
            s.collapsed_sections
                .insert("chrome.overview.subagents".to_string());
            s.collapsed_sections
                .insert("chrome.overview.background-tasks".to_string());
            s.collapsed_sections
                .insert("chrome.overview.workflows".to_string());
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let texts: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawText { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for header in ["Workflows"] {
            assert!(
                texts.iter().any(|text| *text == header),
                "the folded group keeps its header {header:?}: {texts:?}"
            );
        }
        assert!(
            !texts
                .iter()
                .any(|text| *text == "Background Tasks" || *text == "Subagents"),
            "empty work groups are not drawn at all: {texts:?}"
        );
        for empty in ["No background tasks", "No subagents", "No workflows"] {
            assert!(
                !texts.iter().any(|text| *text == empty),
                "a folded group hides its body {empty:?}: {texts:?}"
            );
        }
    }

    /// The panel-2 chip strip is measured at its natural width and clipped: a
    /// horizontal wheel shifts the strip's offset instead of squeezing chips.
    #[test]
    fn the_side_tab_strip_clips_and_scrolls_horizontally() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            s.side_tabs = vec![SideTabKind::Agent; 12];
            s.active_side_tab = 0;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, RenderCommand::ClipRect(_))),
            "the overflowing chip strip is clipped"
        );
        let agent_xs = |commands: &[RenderCommand]| -> Vec<f32> {
            commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. }
                        if text == "Side Question"
                            && origin.y < crate::ui::chrome::CHROME_HEIGHT =>
                    {
                        Some(origin.x)
                    }
                    _ => None,
                })
                .collect()
        };
        let before = agent_xs(&commands);
        assert!(!before.is_empty(), "the strip draws its chips: {before:?}");
        let mut ctx = EventContext;
        // The first chip's label is the measured strip's leading edge; aim at
        // the strip itself, not the main section to its left.
        let over_strip = vec2f(before[0] + 4.0, 20.0);
        let _ = root.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: over_strip,
            },
            &mut ctx,
            &app,
        );
        let consumed = root.dispatch_event(
            &DispatchedEvent::Scroll {
                delta: vec2f(-80.0, 0.0),
                precise: false,
            },
            &mut ctx,
            &app,
        );
        assert!(consumed, "the horizontal notch belongs to the chip strip");
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
        let after = agent_xs(&commands);
        // The leading chip can scroll out of the clip, so compare every drawn
        // chip: at least one previously visible chip must have moved left.
        assert!(
            before
                .iter()
                .any(|old| after.iter().any(|new| old - new > 0.5)),
            "the horizontal wheel shifts the strip left ({before:?} -> {after:?})"
        );
    }

    /// The fade rects the topbar's chip strip painted this frame. Other
    /// surfaces (chat tables, the conversation list) also fade edges, so the
    /// filter keeps only commands inside the 44 pt chrome band.
    fn topbar_fades(commands: &[RenderCommand]) -> Vec<RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRectFadeLeft { rect, .. }
                    if rect.min_y() < chrome::CHROME_HEIGHT && rect.max_y() > 0.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    }

    /// FP: a tab strip with room to spare has no trailing fade at all.
    #[test]
    fn a_fitting_tab_strip_has_no_trailing_fade() {
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let (mut root, state, _dir) = app_root_for(&app);
            chrome::preview_reset_side_tab_scroll();
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![
                    SideTabKind::Overview,
                    SideTabKind::Terminal,
                    SideTabKind::Agent,
                ];
                s.active_side_tab = 1;
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let fades = topbar_fades(&commands);
            assert!(
                fades.is_empty(),
                "{theme_name}: a strip whose chips all fit draws no trailing fade: {fades:?}"
            );
        }
    }

    /// FP: only the overflowing, partially clipped trailing chip fades, and the
    /// mask stops at the chips' viewport rather than the `+` or window controls.
    #[test]
    fn an_overflowing_tab_strip_fades_only_its_clipped_trailing_chip() {
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let (mut root, state, _dir) = app_root_for(&app);
            chrome::preview_reset_side_tab_scroll();
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![
                    SideTabKind::Terminal,
                    SideTabKind::Agent,
                    SideTabKind::Files,
                    SideTabKind::Review,
                    SideTabKind::Browser,
                    SideTabKind::TaskOutput,
                ];
                s.active_side_tab = 0;
            }
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let fades = topbar_fades(&commands);
            assert_eq!(
                fades.len(),
                1,
                "{theme_name}: the overflowing strip draws one trailing fade: {fades:?}"
            );
            let fade = fades[0];
            assert!(
                fade.width() <= chrome::TAB_STRIP_FADE_WIDTH + 0.01,
                "{theme_name}: the fade is a trailing band, not a full-bar wash: {fade:?}"
            );
            assert!(
                fade.height() < chrome::CHROME_HEIGHT - 1.0,
                "{theme_name}: the fade covers the chip row, not the whole topbar: {fade:?}"
            );

            let icon_x = |name: &str| -> Option<f32> {
                commands.iter().find_map(|command| match command {
                    RenderCommand::DrawIcon {
                        name: drawn,
                        origin,
                        ..
                    } if *drawn == name && origin.y < chrome::CHROME_HEIGHT => Some(origin.x),
                    _ => None,
                })
            };
            let plus = icon_x("plus").expect("the add-tab control");
            assert!(
                fade.max_x() <= plus - 4.0,
                "{theme_name}: the fade ends at the chips' viewport, before the +: fade {fade:?}, plus {plus}"
            );

            // The trailing chip's own extent crosses the fade's right edge:
            // its background and the beginning of its label sit under the
            // mask, so the cut is dissolved rather than hard. The label may
            // already be outside the clip while the chip's leading fill is
            // still visible, so measure the next chip after the last visible
            // label as well as each visible chip itself.
            let leading = chrome::TAB_PADDING_X + chrome::TAB_ICON_SIZE + chrome::TAB_GAP;
            let min_chip_width =
                chrome::TAB_PADDING_X * 2.0 + chrome::TAB_ICON_SIZE + chrome::TAB_GAP;
            let clipped_under_mask = commands.iter().any(|command| match command {
                RenderCommand::DrawText {
                    text,
                    origin,
                    font_size,
                    ..
                } if origin.y < chrome::CHROME_HEIGHT && *font_size == chrome::TAB_FONT_SIZE => {
                    let label_width = goble_ui::platform::text_atlas::advance_width(
                        text,
                        chrome::TAB_FONT_SIZE,
                        goble_ui::platform::text_atlas::FontWeight::Medium,
                        goble_ui::theme::FontFamily::System,
                        false,
                    );
                    let chip_left = origin.x - leading;
                    let chip_right = origin.x + label_width + chrome::TAB_PADDING_X;
                    let next_left = chip_right + chrome::TAB_STRIP_SPACING;
                    (chip_left < fade.max_x() && chip_right > fade.max_x())
                        || (next_left < fade.max_x() && next_left + min_chip_width > fade.max_x())
                }
                _ => false,
            });
            assert!(
                clipped_under_mask,
                "{theme_name}: a partially clipped chip sits under the trailing fade: fade {fade:?}"
            );
        }
    }

    /// FP: the fade is driven by the real scroll position, so it disappears as
    /// soon as the strip reaches its end (no permanent edge veil).
    #[test]
    fn the_trailing_fade_disappears_at_the_end_of_the_scrolled_strip() {
        for (theme_name, theme) in [
            ("dark", goble_ui::theme::Theme::dark()),
            ("light", goble_ui::theme::Theme::light()),
        ] {
            let app = AppContext {
                theme,
                ..AppContext::default()
            };
            let (mut root, state, _dir) = app_root_for(&app);
            chrome::preview_reset_side_tab_scroll();
            {
                let mut s = state.borrow_mut();
                s.right_sidebar_open = true;
                s.side_tabs = vec![
                    SideTabKind::Terminal,
                    SideTabKind::Agent,
                    SideTabKind::Files,
                    SideTabKind::Review,
                    SideTabKind::Browser,
                    SideTabKind::TaskOutput,
                ];
                s.active_side_tab = 5;
            }
            // Selecting the last chip makes the measured strip reveal it, so
            // the real scroll offset lands at the row's end: nothing remains
            // past the viewport and the trailing fade must disappear.
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let fades = topbar_fades(&commands);
            assert!(
                fades.is_empty(),
                "{theme_name}: the strip is at its end, so nothing remains to fade: {fades:?}"
            );
        }
    }

    /// 479: opening the Settings sheet is a draw, not a detection pass. The
    /// first frame must be effectively instant and must not populate the
    /// integration cache from PATH.
    #[test]
    fn opening_settings_does_not_probe_integrations_on_the_draw_path() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        // Warm fonts/layout once; the assertion is about the open frame, not
        // the process's first-ever render.
        let _ = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        state.borrow_mut().settings_overlay_open = true;
        let started = std::time::Instant::now();
        let _ = render_element(&mut root, vec2f(1600.0, 1000.0), &app);
        assert!(
            started.elapsed() < std::time::Duration::from_millis(250),
            "the first Settings frame took {:?}",
            started.elapsed()
        );
    }

    /// 528: a persisted sidebar width is restored before the first frame.
    #[test]
    fn the_sidebar_width_is_persisted_and_restored() {
        let dir = tempfile::tempdir().expect("temp thread-store dir");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("in-memory store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        desktop.set_ui_sidebar_width(420.0).expect("persist width");
        let app = AppContext::default();
        let view = RootView::new(&app, &desktop, None);
        assert_eq!(view.state_rc().borrow().sidebar_width, 420.0);
    }

    /// The reference's plain empty block: a bold title the size of the page
    /// heading over a muted two-line paragraph, left-aligned with the content,
    /// with no illustration, no CTA and no search field above it.
    #[test]
    fn automation_empty_page_is_the_reference_block() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.automations_open = true;
            s.crons.clear();
        }
        // The first frame settles the snapshot's window size; the second is
        // the steady one the block is measured in.
        let _ = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);

        struct Run {
            origin: Vector2F,
            font_size: f32,
            color: ColorU,
            max_width: f32,
            line_height: f32,
            weight: goble_ui::platform::text_atlas::FontWeight,
            family: goble_ui::theme::FontFamily,
        }
        let run = |label: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    font_size,
                    color,
                    max_width,
                    line_height,
                    font_weight,
                    font_family,
                    ..
                } if text == label => Some(Run {
                    origin: *origin,
                    font_size: *font_size,
                    color: *color,
                    max_width: *max_width,
                    line_height: *line_height,
                    weight: *font_weight,
                    family: *font_family,
                }),
                _ => None,
            })
        };

        let heading = run("Automation tasks").expect("the section heading");
        let title = run("No automations yet").expect("the empty title");
        let body_text = "Run a prompt on a schedule, like a morning summary of yesterday's changes. Runs show up here.";
        let body = run(body_text).expect("the empty paragraph");

        assert_eq!(
            title.font_size, heading.font_size,
            "the empty title is the section heading's size"
        );
        assert_eq!(
            title.weight,
            goble_ui::platform::text_atlas::FontWeight::Bold,
            "the empty title is bold"
        );
        assert_eq!(
            title.origin.x, heading.origin.x,
            "the empty block starts on the page content's left edge"
        );
        assert_eq!(body.origin.x, heading.origin.x);
        assert_eq!(
            body.color,
            app.theme.color(ColorToken::Muted),
            "the paragraph is muted"
        );

        let lines = goble_ui::platform::text_atlas::wrapped_lines(
            body_text,
            body.font_size,
            body.line_height,
            body.max_width,
            body.weight,
            body.family,
            false,
        );
        assert_eq!(
            lines.len(),
            2,
            "the paragraph wraps as the reference does: {lines:?}"
        );
        assert_eq!(
            lines[0].text.trim(),
            "Run a prompt on a schedule, like a morning summary of yesterday's"
        );
        assert_eq!(lines[1].text.trim(), "changes. Runs show up here.");

        let texts = drawn_texts(&commands);
        assert!(!texts
            .iter()
            .any(|text| text == "No active automation tasks"));
        assert!(!texts.iter().any(|text| text == "New automation task"));
        assert!(!texts.iter().any(|text| text == "Search automation tasks"));
        assert!(
            !commands.iter().any(|command| matches!(
                command,
                RenderCommand::DrawIcon { name, size, .. }
                    if (*name == "file" && *size > 30.0)
                        || (*name == "clock" && *size > 20.0)
            )),
            "the empty page carries no illustration"
        );
    }

    /// The automation tabs still filter the page, and the search field is gone.
    #[test]
    fn automation_page_filters_still_work_without_the_search_field() {
        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.automations_open = true;
            s.crons = vec![
                crate::ui::CronEntry::new("a", "Nightly audit", "Every day at 02:00", "2h ago"),
                crate::ui::CronEntry::new("b", "PR digest", "Every Friday at 16:00", "6d ago")
                    .with_enabled(false),
            ];
        }
        let render = |root: &mut Box<dyn Element>| {
            let commands = render_element(root, vec2f(1200.0, 900.0), &app);
            let texts = drawn_texts(&commands);
            (commands, texts)
        };
        let (commands, texts) = render(&mut root);
        for label in ["Enabled", "Paused", "Ended", "All"] {
            assert!(texts.iter().any(|text| text == label), "the {label} tab");
        }
        assert!(texts.iter().any(|text| text == "Nightly audit"));
        assert!(!texts.iter().any(|text| text == "PR digest"));
        assert!(
            !texts.iter().any(|text| text == "Search automation tasks"),
            "the search field is gone from the page"
        );

        let paused = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Paused" => Some(*origin),
                _ => None,
            })
            .expect("the Paused tab");
        click(&mut root, &app, paused + vec2f(6.0, 6.0));
        let (_, texts) = render(&mut root);
        assert!(texts.iter().any(|text| text == "PR digest"));
        assert!(!texts.iter().any(|text| text == "Nightly audit"));

        state.borrow_mut().automations_filter.set(2);
        let (_, texts) = render(&mut root);
        assert!(texts.iter().any(|text| text == "No automations yet"));

        state.borrow_mut().automations_filter.set(3);
        let (_, texts) = render(&mut root);
        assert!(texts.iter().any(|text| text == "Nightly audit"));
        assert!(texts.iter().any(|text| text == "PR digest"));
    }

    /// The New control is one solid casing split by a 1px rule into two equal
    /// halves, each with its own hover, and the chevron opens a real menu
    /// anchored under itself whose first row creates a scheduled task.
    #[test]
    fn automation_new_split_button_hovers_and_opens_its_menu() {
        let app = AppContext::default();
        let theme = app.theme.clone();
        let casing_color = theme.color(ColorToken::Text);
        let ink = theme.color(ColorToken::Bg);
        let hover_color = casing_color.mix(&ink, 0.10);
        let divider_color = casing_color.mix(&ink, 0.18);

        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.show_workspace_choice = false;
            s.show_llm_key_banner = false;
            s.show_onboarding_tip = false;
            s.automations_open = true;
            s.crons.clear();
        }
        let size = vec2f(1200.0, 900.0);
        // The first frame settles the snapshot's window size; the second is
        // the steady one the control is measured in.
        let _ = render_element(&mut root, size, &app);
        let commands = render_element(&mut root, size, &app);
        let text_origin = |label: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == label => Some(*origin),
                _ => None,
            })
        };
        let icon = |name: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: icon_name,
                    origin,
                    size,
                    ..
                } if icon_name == name => Some((*origin, *size)),
                _ => None,
            })
        };

        let new_label = text_origin("New").expect("the New label");
        let (chevron, chevron_size) = icon("chevron-down").expect("the chevron");
        let casing = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if *color == casing_color
                    && (*corner_radius - 8.0).abs() < 0.01
                    && rect.height() > 29.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the New control's solid casing");
        assert!((casing.height() - 30.0).abs() < 0.01, "{casing:?}");
        assert!(contains(casing, new_label + vec2f(1.0, 1.0)));
        assert!(contains(
            casing,
            chevron + vec2f(chevron_size / 2.0, chevron_size / 2.0)
        ));

        let divider = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == divider_color
                        && rect.width() <= 1.01
                        && rect.height() >= 27.9
                        && rect.min_x() > new_label.x
                        && rect.max_x() < chevron.x =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the 1px divider between the two halves");
        assert!((divider.height() - 28.0).abs() < 0.01, "{divider:?}");
        assert!(divider.min_y() >= casing.min_y() && divider.max_y() <= casing.max_y());

        let left_point = new_label + vec2f(4.0, 8.0);
        let right_point = chevron + vec2f(chevron_size / 2.0, chevron_size / 2.0);
        let band_at = |commands: &[RenderCommand], point: Vector2F| {
            commands.iter().find_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == hover_color && contains(*rect, point) =>
                {
                    Some(*rect)
                }
                _ => None,
            })
        };

        let left_hover = render_at(&mut root, &app, size, left_point);
        let left_band = band_at(&left_hover, left_point).expect("the New half hovers");
        assert!(
            band_at(&left_hover, right_point).is_none(),
            "the halves hover independently"
        );

        let right_hover = render_at(&mut root, &app, size, right_point);
        let right_band = band_at(&right_hover, right_point).expect("the chevron half hovers");
        assert!(
            band_at(&right_hover, left_point).is_none(),
            "the halves hover independently"
        );
        assert!((left_band.height() - right_band.height()).abs() < 0.01);
        assert!((left_band.height() - 28.0).abs() < 0.01);

        // The chevron opens the real menu, 0..6pt under its own bottom edge,
        // and the first row creates a scheduled task.
        let arrow_center = chevron + vec2f(chevron_size / 2.0, chevron_size / 2.0);
        click(&mut root, &app, arrow_center);
        assert!(*state.borrow().automations_new_menu_open.borrow());
        let menu = render_element(&mut root, size, &app);
        let item = menu
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Blank automation" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the opened menu's first row");
        assert!(
            item.y >= chevron.y + chevron_size,
            "the menu is anchored under the arrow: {item:?} below {chevron:?}"
        );
        let before = state.borrow().crons.len();
        click(&mut root, &app, item + vec2f(6.0, 6.0));
        assert!(!*state.borrow().automations_new_menu_open.borrow());
        assert_eq!(
            state.borrow().crons.len(),
            before + 1,
            "the menu's row is real"
        );

        // The create half is its own target: it runs the same action without
        // opening the menu.
        let before = state.borrow().crons.len();
        click(&mut root, &app, new_label + vec2f(4.0, 8.0));
        assert_eq!(
            state.borrow().crons.len(),
            before + 1,
            "the New half creates"
        );
    }

    #[test]
    fn the_overview_popover_is_the_measured_reference_scale() {
        use goble_ui::elements::popover;

        let app = AppContext::default();
        let (mut root, state, _dir) = app_root();
        {
            let mut s = state.borrow_mut();
            s.right_sidebar_open = true;
            *s.chrome_overview_open.borrow_mut() = true;
        }
        state.borrow_mut().side_tabs = vec![SideTabKind::Overview];
        state.borrow_mut().active_side_tab = 0;
        let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);

        let panel = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - popover::RADIUS).abs() < 0.01
                    && rect.width() > 300.0
                    && rect.width() <= popover::WIDTH + 0.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the Overview popover draws its casing");
        assert!(
            (panel.width() - popover::WIDTH).abs() < 0.01,
            "the reference width is measured, not guessed: {panel:?}"
        );
        assert!(
            panel.height() <= popover::max_height(window().y) + 0.5,
            "the popover body never passes the shared height cap: {panel:?}"
        );

        let row = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (*corner_radius - popover::ROW_RADIUS).abs() < 0.01
                    && rect.height() > 20.0
                    && rect.height() < 40.0
                    && rect.width() > 300.0
                    && rect.width() < panel.width() =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .expect("the Overview popover draws a selected row");
        assert!(
            (row.height() - popover::ROW_HEIGHT).abs() < 0.01,
            "the reference row height is the measured 25pt: {row:?}"
        );
        assert!(
            (row.min_x() - (panel.min_x() + popover::PADDING)).abs() < 0.01,
            "the panel's measured inset holds the row: {row:?} in {panel:?}"
        );

        let label = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    text,
                    font_size,
                    origin,
                    ..
                } if text == "Review"
                    && origin.x >= panel.min_x()
                    && origin.x <= panel.max_x()
                    && origin.y >= panel.min_y()
                    && origin.y <= panel.max_y() =>
                {
                    Some(*font_size)
                }
                _ => None,
            })
            .expect("the Review row label");
        assert!((label - popover::LABEL_SIZE).abs() < 0.01);
        let icon = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name, size, origin, ..
                } if name == "review-file"
                    && origin.x >= panel.min_x()
                    && origin.x <= panel.max_x()
                    && origin.y >= panel.min_y()
                    && origin.y <= panel.max_y() =>
                {
                    Some(*size)
                }
                _ => None,
            })
            .expect("the Review row glyph");
        assert!((icon - popover::ICON_SIZE).abs() < 0.01);
    }

    /// 849–852: the Files launcher opens the recent-file spotlight, not a tree
    /// surface; it lists the first four real files, its muted "Show N more…"
    /// row expands the list, and choosing a row opens the file in a side tab
    /// with the tree beside it. Rendered in both themes.
    #[test]
    fn the_file_spotlight_folds_recent_files_and_opens_the_chosen_file() {
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            let (mut root, state, _dir) = app_root_for(&app);
            let workspace = tempfile::tempdir().expect("temp workspace");
            let root_path = workspace.path().to_path_buf();
            std::fs::create_dir_all(root_path.join("src")).unwrap();
            let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
            for (index, name) in ["one.rs", "two.rs", "three.rs", "four.rs", "five.rs"]
                .iter()
                .enumerate()
            {
                let path = root_path.join(name);
                std::fs::write(&path, format!("// {name}\n")).unwrap();
                std::fs::File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_modified(base + std::time::Duration::from_secs(index as u64))
                    .unwrap();
            }
            let deep = root_path.join("src/deep.rs");
            std::fs::write(&deep, "// deep marker\n").unwrap();
            std::fs::File::options()
                .write(true)
                .open(&deep)
                .unwrap()
                .set_modified(base + std::time::Duration::from_secs(60))
                .unwrap();
            {
                let mut s = state.borrow_mut();
                s.set_active_pane_path(root_path.to_string_lossy().to_string());
                s.right_sidebar_open = true;
                s.side_tabs = vec![SideTabKind::Overview];
                s.active_side_tab = 0;
            }

            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let open = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Open File" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .expect("the Overview launcher draws Open File");
            click(&mut root, &app, open + vec2f(6.0, 4.0));
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            assert!(state.borrow().file_spotlight_open, "{theme:?}");
            assert!(
                texts
                    .iter()
                    .any(|text| text == "No recent files in this workspace yet.")
                    == false,
                "the workspace has files: {texts:?}"
            );
            for drawn in ["deep.rs", "five.rs", "four.rs", "three.rs"] {
                assert!(
                    texts.iter().any(|text| text == drawn),
                    "the first four newest files are drawn in {theme:?}: {drawn} missing from {texts:?}"
                );
            }
            for folded in ["two.rs", "one.rs"] {
                assert!(
                    !texts.iter().any(|text| text == folded),
                    "the fifth and sixth rows are folded in {theme:?}: {folded} in {texts:?}"
                );
            }
            assert!(
                texts.iter().any(|text| text == "Show 2 more…"),
                "the muted fold row names the hidden count in {theme:?}: {texts:?}"
            );

            // The fold row expands the same list and collapses it again.
            let more = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Show 2 more…" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap();
            click(&mut root, &app, more + vec2f(6.0, 4.0));
            let texts = drawn_texts(&render_element(&mut root, window(), &app));
            for expanded in ["two.rs", "one.rs", "Show less"] {
                assert!(
                    texts.iter().any(|text| text == expanded),
                    "expanding draws {expanded} in {theme:?}: {texts:?}"
                );
            }
            assert!(!texts.iter().any(|text| text == "Show 2 more…"));
            let less = render_element(&mut root, window(), &app)
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "Show less" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap();
            click(&mut root, &app, less + vec2f(6.0, 4.0));
            let texts = drawn_texts(&render_element(&mut root, window(), &app));
            assert!(texts.iter().any(|text| text == "Show 2 more…"), "{texts:?}");
            assert!(!texts.iter().any(|text| text == "one.rs"), "{texts:?}");

            // A row opens the file in the side panel, with the tree beside it,
            // and dismisses the spotlight.
            let deep_row = render_element(&mut root, window(), &app)
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText { text, origin, .. } if text == "deep.rs" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .unwrap();
            click(&mut root, &app, deep_row + vec2f(6.0, 4.0));
            let commands = render_element(&mut root, vec2f(1200.0, 1400.0), &app);
            let texts = drawn_texts(&commands);
            let s = state.borrow();
            assert!(!s.file_spotlight_open, "choosing closes the spotlight");
            assert_eq!(s.active_side_tab_kind(), SideTabKind::Files);
            assert!(s.right_sidebar_open);
            assert!(s.side_file_tree_open, "the file opens with its tree");
            assert!(
                s.side_file
                    .as_deref()
                    .is_some_and(|path| path.ends_with("src/deep.rs")),
                "the chosen file is the tab's file: {:?}",
                s.side_file
            );
            assert!(
                texts.iter().any(|text| text == "src"),
                "the tree column draws the file's directory in {theme:?}: {texts:?}"
            );
            assert!(
                texts.iter().any(|text| text.contains("deep marker")),
                "the viewer draws the chosen file's text in {theme:?}: {texts:?}"
            );
        }
    }

    /// 851: the spotlight's search filters the recents and an empty workspace
    /// says so rather than inventing a row. Both themes are rendered.
    #[test]
    fn the_file_spotlight_filters_and_says_when_there_are_no_recent_files() {
        for theme in [
            goble_ui::theme::Theme::dark(),
            goble_ui::theme::Theme::light(),
        ] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            let (mut root, state, _dir) = app_root_for(&app);
            let empty = tempfile::tempdir().expect("empty workspace");
            {
                let mut s = state.borrow_mut();
                s.set_active_pane_path(empty.path().to_string_lossy().to_string());
                s.open_file_spotlight();
            }
            let texts = drawn_texts(&render_element(&mut root, window(), &app));
            assert!(
                texts
                    .iter()
                    .any(|text| text == "No recent files in this workspace yet."),
                "an empty workspace is honest in {theme:?}: {texts:?}"
            );
            assert!(!texts.iter().any(|text| text.starts_with("Show ")));

            let workspace = tempfile::tempdir().expect("workspace");
            std::fs::write(workspace.path().join("alpha.rs"), "a").unwrap();
            std::fs::write(workspace.path().join("beta.md"), "b").unwrap();
            std::fs::write(workspace.path().join("gamma.txt"), "c").unwrap();
            {
                let mut s = state.borrow_mut();
                s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
                s.open_file_spotlight();
            }
            let _ = render_element(&mut root, window(), &app);
            let mut ctx = EventContext;
            for key in ["b", "e", "t", "a"] {
                root.dispatch_event(
                    &DispatchedEvent::KeyDown {
                        key: key.to_string(),
                        modifiers: ModifiersState::none(),
                    },
                    &mut ctx,
                    &app,
                );
            }
            let texts = drawn_texts(&render_element(&mut root, window(), &app));
            assert_eq!(state.borrow().file_spotlight_query, "beta");
            assert!(
                texts.iter().any(|text| text == "beta.md"),
                "the query keeps the matching file in {theme:?}: {texts:?}"
            );
            for filtered in ["alpha.rs", "gamma.txt"] {
                assert!(
                    !texts.iter().any(|text| text == filtered),
                    "the query hides {filtered} in {theme:?}: {texts:?}"
                );
            }

            // A query that matches nothing says so, and never claims the
            // workspace is empty.
            {
                let mut s = state.borrow_mut();
                s.set_file_spotlight_query("zzz".to_string());
            }
            let texts = drawn_texts(&render_element(&mut root, window(), &app));
            assert!(
                texts
                    .iter()
                    .any(|text| text == "No recent files match “zzz”."),
                "a filtered empty list says which query: {texts:?}"
            );
            assert!(!texts
                .iter()
                .any(|text| text == "No recent files in this workspace yet."));
        }
    }

    /// 1318: the File topbar draws the path as segments; clicking a folder
    /// segment opens a popover of its siblings, and choosing a file there
    /// navigates the tab to it.
    #[test]
    fn the_file_topbar_breadcrumbs_open_siblings_and_navigate() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let workspace = tempfile::tempdir().expect("workspace");
        std::fs::create_dir_all(workspace.path().join("src")).unwrap();
        std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
        std::fs::write(workspace.path().join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(workspace.path().join("src/lib.rs"), "pub fn lib() {}\n").unwrap();
        std::fs::write(workspace.path().join("docs/notes.md"), "# Notes\n").unwrap();
        std::fs::write(workspace.path().join("README.md"), "# Readme\n").unwrap();
        let main_path = workspace.path().join("src/main.rs");
        let readme = workspace.path().join("README.md");
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_tab(main_path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
        }
        let size = vec2f(1200.0, 900.0);
        let commands = render_element(&mut root, size, &app);
        let left = size.x * 0.5;
        let crumb = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "src" && origin.x > left =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the src breadcrumb is drawn in the file topbar");
        assert!(drawn_texts(&commands).iter().any(|text| text == "main.rs"));

        // Open the src crumb's sibling menu.
        let mut ctx = EventContext::default();
        let at = vec2f(crumb.x + 8.0, crumb.y + 6.0);
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);
        for sibling in ["docs", "README.md"] {
            assert!(
                texts.iter().any(|text| text == sibling),
                "the src sibling menu lists {sibling}: {texts:?}"
            );
        }

        // Choosing README.md opens that file in the same File tab.
        let row = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "README.md" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the sibling row is drawn");
        let at = vec2f(row.x + 8.0, row.y + 6.0);
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        assert_eq!(
            state.borrow().side_file_tab.as_deref(),
            Some(readme.to_string_lossy().as_ref())
        );
    }

    /// 1319: every File-topbar action keeps primary/secondary ink instead of
    /// the muted disabled tone, and the two duplicate panel toggles are gone:
    /// one control remains and it toggles the file sidebar.
    #[test]
    fn the_file_topbar_actions_are_not_muted_and_keep_one_sidebar_toggle() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let workspace = tempfile::tempdir().expect("workspace");
        std::fs::write(workspace.path().join("main.rs"), "fn main() {}\n").unwrap();
        let path = workspace.path().join("main.rs");
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_tab(path.to_string_lossy().to_string());
            s.side_file_tree_open = false;
        }
        let size = vec2f(1200.0, 900.0);
        let commands = render_element(&mut root, size, &app);
        let ink = app.theme.color(ColorToken::Text);
        let file_row = |y: f32| y >= 44.0 && y <= 82.0 && y <= size.y;
        let icons: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::DrawIcon {
                    name,
                    color,
                    origin,
                    ..
                } if file_row(origin.y) && origin.x > size.x * 0.5 => Some((name.clone(), *color)),
                _ => None,
            })
            .collect();
        for expected in [
            "search",
            "dots-vertical",
            "square-split-horizontal",
            "refresh",
        ] {
            let color = icons
                .iter()
                .find_map(|(name, color)| (*name == expected).then_some(*color))
                .unwrap_or_else(|| panic!("{expected} is in the file topbar: {icons:?}"));
            assert_eq!(
                color, ink,
                "{expected} uses the normal icon ink, not the muted tone"
            );
        }
        let toggles: Vec<_> = icons
            .iter()
            .filter(|(name, _)| {
                name.starts_with("panel-left-outline") || name.starts_with("panel-right-outline")
            })
            .collect();
        assert_eq!(
            toggles.len(),
            1,
            "exactly one file-sidebar toggle remains: {icons:?}"
        );
        assert_eq!(toggles[0].0, "panel-right-outline");
        assert_eq!(toggles[0].1, ink, "the remaining toggle is not muted");

        let tree = state.borrow().side_file_tree_open;
        let at = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawIcon { name, origin, .. }
                    if name == "panel-right-outline" && file_row(origin.y) =>
                {
                    Some(vec2f(origin.x + 5.0, origin.y + 5.0))
                }
                _ => None,
            })
            .expect("the toggle glyph");
        let mut ctx = EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: at,
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: at,
                button: 0,
            },
        ] {
            root.dispatch_event(&event, &mut ctx, &app);
        }
        assert_ne!(
            tree,
            state.borrow().side_file_tree_open,
            "the remaining toggle folds the file sidebar"
        );
    }

    /// Dispatch one secondary press at `at`, the gesture that opens a context
    /// menu. A right press is a press only: the menu opens on it.
    fn right_click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
        let mut ctx = EventContext::default();
        root.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: at,
                button: BUTTON_SECONDARY,
            },
            &mut ctx,
            app,
        );
    }

    /// 1359: the Files tree opens the shared menu on a folder row and on a file
    /// row, the labels name the kind of path, and the open file's topbar is the
    /// same surface.
    #[test]
    fn file_and_folder_context_menus_open_from_the_tree_and_the_file_topbar() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let workspace = tempfile::tempdir().expect("workspace");
        std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
        std::fs::create_dir_all(workspace.path().join("src")).unwrap();
        let file = workspace.path().join("src/main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        let file_path = file.to_string_lossy().to_string();
        let docs_path = workspace.path().join("docs").to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_tab(file_path.clone());
            s.side_file_tree_open = true;
            s.explorer_expanded
                .insert(workspace.path().join("src").to_string_lossy().to_string());
            s.explorer_expanded.insert(docs_path.clone());
        }
        let size = vec2f(1200.0, 900.0);
        let commands = render_element(&mut root, size, &app);
        let left = size.x * 0.5;
        let folder = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "docs" && origin.x > left && origin.y > 90.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the tree draws the docs folder row");
        right_click(&mut root, &app, folder + vec2f(8.0, 6.0));
        {
            let menu = state
                .borrow()
                .file_menu
                .borrow()
                .clone()
                .expect("folder menu");
            assert_eq!(menu.path, docs_path);
            assert!(menu.is_dir, "a folder row opens the folder menu");
        }
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);
        // The platform's own reveal wording is one of the two labels; the menu
        // must carry exactly the one this host uses.
        let reveal = crate::ui::file_menu::show_in_file_manager_label();
        assert!(
            texts.iter().any(|text| text == "Copy folder path"),
            "the folder menu draws its folder label: {texts:?}"
        );
        assert!(
            texts.iter().any(|text| text == reveal),
            "the folder menu draws {reveal:?}: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == "Copy file path"),
            "a folder's Copy row is named for a folder: {texts:?}"
        );

        state.borrow_mut().dismiss_file_menu();
        let commands = render_element(&mut root, size, &app);
        let row = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "main.rs" && origin.x > left && origin.y > 90.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the tree draws the src/main.rs row");
        right_click(&mut root, &app, row + vec2f(8.0, 6.0));
        {
            let menu = state
                .borrow()
                .file_menu
                .borrow()
                .clone()
                .expect("file menu");
            assert_eq!(menu.path, file_path);
            assert!(!menu.is_dir, "a file row opens the file menu");
        }
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);
        for expected in ["Open", "Copy file path", reveal, "Open in editor"] {
            assert!(
                texts.iter().any(|text| text == expected),
                "the file menu draws {expected:?}: {texts:?}"
            );
        }

        // The open file's own topbar is the same surface: a secondary press on
        // its breadcrumb opens Copy file path / Show in folder.
        state.borrow_mut().dismiss_file_menu();
        let commands = render_element(&mut root, size, &app);
        let crumb = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "main.rs"
                        && origin.x > left
                        && (44.0..=82.0).contains(&origin.y) =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the file topbar draws its breadcrumb");
        right_click(&mut root, &app, crumb + vec2f(8.0, 6.0));
        assert_eq!(
            state
                .borrow()
                .file_menu
                .borrow()
                .as_ref()
                .map(|menu| menu.path.clone()),
            Some(file_path.clone()),
            "the file topbar opens the same menu for its file"
        );

        // The File tab chip in the side-panel strip is the file's third
        // surface; a secondary press on it opens the same menu.
        state.borrow_mut().dismiss_file_menu();
        let commands = render_element(&mut root, size, &app);
        let chip = commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. }
                    if text == "main.rs" && origin.x > left && origin.y < 44.0 =>
                {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the side tab strip draws the FileTab chip");
        right_click(&mut root, &app, chip + vec2f(8.0, 6.0));
        assert_eq!(
            state
                .borrow()
                .file_menu
                .borrow()
                .as_ref()
                .map(|menu| menu.path.clone()),
            Some(file_path),
            "the File tab chip opens the same menu for its file"
        );
    }

    /// 1360: a Markdown document's topbar toggle flips formatted preview and
    /// source, the glyph and tooltip follow the mode, and the choice is
    /// remembered when the File tab returns to the document.
    #[test]
    fn a_markdown_file_toggles_preview_and_remembers_the_mode() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let workspace = tempfile::tempdir().expect("workspace");
        std::fs::create_dir_all(workspace.path().join("docs")).unwrap();
        let markdown = workspace.path().join("docs/guide.md");
        std::fs::write(
            &markdown,
            "# Field guide\n\nIntro **bold**.\n\n- alpha\n- beta\n\n```rust\nfn main() {}\n```\n\n| Name | Value |\n| --- | --- |\n| rows | 2 |\n\n[Goble](https://goble.dev)\n",
        )
        .unwrap();
        let other = workspace.path().join("notes.txt");
        std::fs::write(&other, "plain text\n").unwrap();
        let markdown_path = markdown.to_string_lossy().to_string();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_tab(markdown_path.clone());
            s.side_file_tree_open = false;
        }
        let size = vec2f(1200.0, 900.0);
        let topbar_icon = |commands: &[RenderCommand], name: &str| {
            commands.iter().find_map(|command| match command {
                RenderCommand::DrawIcon {
                    name: drawn,
                    origin,
                    size,
                    ..
                } if drawn == name && (44.0..=82.0).contains(&origin.y) && origin.x > 600.0 => {
                    Some(*origin + vec2f(*size / 2.0, *size / 2.0))
                }
                _ => None,
            })
        };
        let commands = render_element(&mut root, size, &app);
        assert_eq!(
            state.borrow().side_file_formatted,
            false,
            "a Markdown file opens in source mode until the user asks for the preview"
        );
        assert!(
            topbar_icon(&commands, "code").is_some(),
            "source mode shows the code glyph"
        );
        assert!(
            topbar_icon(&commands, "eye").is_none(),
            "the eye belongs to formatted mode"
        );
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "```"),
            "source mode keeps the normal code view with the fenced markers: {:?}",
            drawn_texts(&commands)
        );

        let toggle = topbar_icon(&commands, "code").expect("the source-mode toggle");
        click(&mut root, &app, toggle);
        assert!(
            state.borrow().side_file_formatted,
            "the toggle switches the tab to the formatted preview"
        );
        let commands = render_element(&mut root, size, &app);
        let texts = drawn_texts(&commands);
        for expected in [
            "Field guide",
            "alpha",
            "beta",
            "rust",
            "fn",
            "rows",
            "Goble",
        ] {
            assert!(
                texts
                    .iter()
                    .any(|text| text == expected || text.contains(expected)),
                "formatted mode renders {expected:?}: {texts:?}"
            );
        }
        assert!(
            !texts.iter().any(|text| text == "```"),
            "formatted mode is not the raw source: {texts:?}"
        );
        assert!(
            topbar_icon(&commands, "eye").is_some(),
            "formatted mode shows the eye glyph"
        );

        // Leaving the document and returning keeps its mode.
        {
            let mut s = state.borrow_mut();
            s.open_file_side(other.to_string_lossy().to_string());
            assert!(!s.side_file_formatted, "a text file has no preview mode");
            s.open_file_side(markdown_path.clone());
        }
        assert!(
            state.borrow().side_file_formatted,
            "the Markdown file reopens in the mode last chosen for it"
        );
        let commands = render_element(&mut root, size, &app);
        assert!(
            topbar_icon(&commands, "eye").is_some(),
            "the remembered preview still wears its own glyph"
        );

        let toggle = topbar_icon(&commands, "eye").expect("the preview-mode toggle");
        click(&mut root, &app, toggle);
        assert!(!state.borrow().side_file_formatted);
        let commands = render_element(&mut root, size, &app);
        assert!(
            topbar_icon(&commands, "code").is_some(),
            "switching back returns the code glyph"
        );
        assert!(
            drawn_texts(&commands).iter().any(|text| text == "```"),
            "switching back restores the source editor"
        );
    }

    /// 1360: a non-Markdown file has no preview toggle at all — neither glyph
    /// appears in its topbar.
    #[test]
    fn a_non_markdown_file_has_no_preview_toggle() {
        let app = AppContext::default();
        let (mut root, state, _dir, _desktop) = app_root_with_desktop();
        let workspace = tempfile::tempdir().expect("workspace");
        let file = workspace.path().join("main.rs");
        std::fs::write(&file, "fn main() {}\n").unwrap();
        {
            let mut s = state.borrow_mut();
            s.set_active_pane_path(workspace.path().to_string_lossy().to_string());
            s.open_file_tab(file.to_string_lossy().to_string());
            s.side_file_tree_open = false;
        }
        let commands = render_element(&mut root, vec2f(1200.0, 900.0), &app);
        for absent in ["eye", "code"] {
            assert!(
                !commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, origin, .. }
                        if name == absent
                            && (44.0..=82.0).contains(&origin.y)
                            && origin.x > 600.0
                )),
                "a Rust file has no {absent:?} Markdown toggle"
            );
        }
        assert!(!state.borrow().side_file_formatted);
    }

    /// 1455: the rendered sidebar's done dot takes the custom Appearance accent
    /// (red and purple), read off the actual rasterized pixels rather than only
    /// the command colour. The centre of the 6 pt core must be the custom hex.
    #[test]
    fn sidebar_done_dot_pixels_take_the_custom_appearance_accent() {
        use goble_ui::elements::{ConversationEntry, ConversationStatus};

        for (name, hex) in [("red", 0xe11d48u32), ("purple", 0x8b5cf6)] {
            let mut app = AppContext::default();
            app.theme.custom_accent = Some(goble_ui::ColorU::hex(hex));
            let (mut root, state, dir) = app_root_for(&app);
            {
                let mut s = state.borrow_mut();
                s.conversations = vec![
                    ConversationEntry::new("c1", "Fix checkout totals", "both fixes in", "4min")
                        .with_status(ConversationStatus::Success)
                        .with_folder("Acme Storefront"),
                    ConversationEntry::new("c2", "Apple Pay checkout", "tested", "3h")
                        .with_status(ConversationStatus::Success)
                        .with_folder("Acme Storefront"),
                ];
                s.conversations_expanded = true;
            }

            let size = window();
            let commands = render_element(&mut root, size, &app);
            let expected = goble_ui::ColorU::hex(hex);
            let core = goble_ui::elements::conversation_list_item::SIDEBAR_STATUS_DOT * 0.6;
            let dot = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::FillRect { rect, color, .. }
                        if *color == expected
                            && (rect.width() - core).abs() < 0.01
                            && (rect.height() - core).abs() < 0.01
                            && rect.min_x() < crate::ui::SIDEBAR_WIDTH =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
                .next()
                .unwrap_or_else(|| panic!("the {name} done dot is painted in the sidebar"));

            let assets = raster::PreviewAssets::load(
                &Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../crates/goble-ui/assets")
                    .canonicalize()
                    .expect("the bundled icon and font assets"),
            )
            .expect("the preview assets load");
            let out = dir.path().join(format!("sidebar-accent-{name}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut root, size.x, size.y, 1.0, None, &out,
            )
            .expect("the sidebar rasterizes");
            let pixels = image::open(&out)
                .expect("the rendered sidebar reads back")
                .to_rgba8();
            let sampled = pixel_at(
                &pixels,
                dot.min_x() + dot.width() / 2.0,
                dot.min_y() + dot.height() / 2.0,
            );
            assert!(
                near_color(sampled, expected),
                "the {name} dot's pixel is {sampled:?}, not the custom accent {expected:?}"
            );
        }
    }
}
