use super::helpers::task_output_text;
use super::*;

/// 284: the "+" control opens the in-panel Add-tab surface, not a popup.
pub(super) fn side_tab_add_menu(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let on_add = actions.on_side_tab.clone();
    let toggle = move || {
        (on_add.borrow_mut())(SideTabAction::Add(SideTabKind::NewTab));
    };
    // 376: the "+" is active while the New tab chip is the current tab.
    let active = state.side_tabs.get(state.active_side_tab) == Some(&SideTabKind::NewTab);
    let button = Tooltip::new(
        TopbarButton::new(
            Icon::new("plus")
                .with_size(14.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_size(28.0)
        .with_corner_radius(14.0)
        .with_active(active)
        .with_on_click(toggle)
        .finish(),
        "Add tab",
    )
    .with_position(TooltipPosition::Below)
    .finish();
    button
}

/// Fit a label into a one-line chip without inventing different text: take a
/// prefix and an ellipsis when the run would be too long.
pub(super) fn truncate_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}

/// The chip strip's width measurements, used to reveal the tab the state says
/// is selected. These mirror `side_tabs.rs`'s chip geometry: the strip measures
/// each chip at its natural label width, then clips and offsets the whole row.
pub const TAB_STRIP_GAP: f32 = 4.0;
/// The chip row's height: the strip centres it on the bar's middle line.
const TAB_STRIP_CHIP_HEIGHT: f32 = 30.0;

/// The panel-2 tab strip: the measured chip row inside a clipped, horizontally
/// scrollable viewport. It reveals the selected chip when the selection or the
/// viewport changes, so choosing an off-screen tab still shows its chip; a
/// wheel after that moves the offset freely (the reveal does not re-run until
/// the selection changes again).
pub(super) struct TabStripScroller {
    scrollable: Scrollable,
    add: Box<dyn Element>,
    widths: Vec<f32>,
    active: usize,
    tabs: usize,
    scroll: Rc<RefCell<ScrollState>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
    scroll_size: Vector2F,
    overflow: bool,
    pointer: Option<Vector2F>,
}

/// The gap between the chips' viewport and the fixed `+` control while the
/// chips still fit.
const TAB_STRIP_ADD_GAP: f32 = 4.0;
/// 1288: when the chips overflow, the `+` keeps EXACTLY this distance from the
/// trailing window-control group (maximize + toggle). The strip's own trailing
/// edge is the group's leading edge, so the `+` is placed 30 pt in from it.
pub const TAB_STRIP_TRAILING_GAP: f32 = 30.0;
/// The width of the mask that dissolves the trailing, partially clipped chip
/// into the bar. It is clipped to the chips' own viewport, so it can never
/// paint over the fixed `+` or the window controls to its right.
pub const TAB_STRIP_FADE_WIDTH: f32 = 24.0;

impl TabStripScroller {
    pub(super) fn new(app: &AppContext, state: &UiSnapshot, actions: &UiActions) -> Self {
        let mut widths = Vec::new();
        let mut active = 0;
        for (index, kind) in state.side_tabs.iter().enumerate() {
            if matches!(*kind, SideTabKind::Overview | SideTabKind::NewTab) {
                continue;
            }
            if index == state.active_side_tab {
                active = widths.len();
            }
            let label_text: String = if *kind == SideTabKind::FileTab {
                state
                    .side_file_tab
                    .as_deref()
                    .map(|path| path.rsplit('/').next().unwrap_or(path).to_string())
                    .unwrap_or_else(|| "File".to_string())
            } else if *kind == SideTabKind::Browser {
                browser_tab_label(state)
            } else if let Some(id) = kind.preview_id() {
                // The chip draws the file name, so the measuring pass must use
                // the same name; `Image`/`Video` would under-measure the chip
                // and clip the trailing characters.
                state
                    .preview_tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .map(|tab| tab.path.rsplit('/').next().unwrap_or(&tab.path).to_string())
                    .unwrap_or_else(|| kind.title().to_string())
            } else {
                kind.title().to_string()
            };
            let label = advance_width(
                &label_text,
                12.5,
                FontWeight::Medium,
                FontFamily::System,
                false,
            );
            // The same function the chip element lays itself out with: the
            // close x overlays the label and adds no width, so the measuring
            // pass and the painted chip cannot drift apart.
            widths.push(side_tabs::chip_natural_width(label));
        }
        let tabs = widths.len();
        let scroll = side_tab_scroll();
        // Only the chips live inside the clipped, scrollable viewport. The `+`
        // is a sibling OUTSIDE it: while there is room it sits immediately
        // after the last chip; when the row overflows it stops exactly 30 pt
        // before the window controls and the chips clip/scroll behind it.
        let scrollable = Scrollable::new(
            side_tabs::build_tab_strip(app, state, actions),
            Axis::Horizontal,
        )
        .with_state(Rc::clone(&scroll));
        let add = side_tab_add_menu(app, state, actions);
        Self {
            scrollable,
            add,
            widths,
            active,
            tabs,
            scroll,
            size: None,
            origin: None,
            scroll_size: Vector2F::zero(),
            overflow: false,
            pointer: None,
        }
    }

    pub(super) fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }

    /// The natural width of the chip row, gaps included.
    fn chips_width(&self) -> f32 {
        if self.tabs == 0 {
            0.0
        } else {
            self.widths.iter().sum::<f32>() + TAB_STRIP_GAP * (self.tabs - 1) as f32
        }
    }

    fn reveal_selected(&self, viewport: f32) {
        if viewport <= 0.0 || self.widths.is_empty() {
            return;
        }
        // The viewport is measured in subpixel layout units and can differ by
        // a fraction between two frames with identical content (the text
        // atlas rounds advances). Quantise it, so a manual horizontal scroll
        // is not mistaken for a selection change and snapped back to the
        // selected chip every frame.
        // Only a selection change re-reveals. A viewport that settles a few
        // points after the first frame (or a live resize) must not snap a
        // manual horizontal scroll back to the selected chip.
        let key = (self.active, self.tabs);
        let already = SIDE_TAB_REVEAL.with(|last| last.get() == Some(key));
        if already {
            return;
        }
        SIDE_TAB_REVEAL.with(|last| last.set(Some(key)));

        let mut state = self.scroll.borrow_mut();
        let current = state.offset();
        let max = state.max_offset();
        let start =
            self.widths.iter().take(self.active).sum::<f32>() + TAB_STRIP_GAP * self.active as f32;
        let end = start + self.widths.get(self.active).copied().unwrap_or(0.0);
        let target = if start < current {
            start
        } else if end > current + viewport {
            end - viewport
        } else {
            current
        }
        .clamp(0.0, max);
        if (target - current).abs() > 0.5 {
            state.scroll_by(target - current);
        }
    }

    /// The trailing mask, in window coordinates, while chips remain clipped
    /// past the viewport's right edge. It is derived from the measured chip row
    /// and the real scroll offset: no overflow (the row fits) and the end of
    /// the row (nothing left to scroll to) both return `None`, so the fade is
    /// never permanent. It spans the chips' own clipped viewport only, never
    /// the fixed `+` or the window controls.
    fn trailing_fade_rect(&self, origin: Vector2F, chips_y: f32) -> Option<RectF> {
        if !self.overflow || self.scroll_size.x <= 0.0 {
            return None;
        }
        let offset = self.scroll.borrow().painted_offset();
        let max = self.scroll.borrow().max_offset();
        if max - offset <= 0.5 {
            return None;
        }
        let width = TAB_STRIP_FADE_WIDTH.min(self.scroll_size.x);
        Some(rectf(
            origin.x + self.scroll_size.x - width,
            chips_y,
            width,
            self.scroll_size.y,
        ))
    }

    fn pointer_inside(&self, position: Vector2F) -> bool {
        let Some(origin) = self.origin else {
            return false;
        };
        position.x >= origin.x()
            && position.x <= origin.x() + self.scroll_size.x
            && position.y >= origin.y()
            && position.y <= origin.y() + self.size.map(|size| size.y).unwrap_or(0.0)
    }
}

impl Element for TabStripScroller {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let add_size = self.add.layout(
            SizeConstraint::new(Vector2F::zero(), constraint.max),
            ctx,
            app,
        );
        let height = constraint.max.y.max(add_size.y);
        // Chips centre on the bar's own middle line: the scroll viewport is the
        // chip row's height, not the full strip.
        let chips_height = TAB_STRIP_CHIP_HEIGHT.min(height);
        let available = constraint.max.x.max(0.0);
        let trailing_room = add_size.x + TAB_STRIP_ADD_GAP + TAB_STRIP_TRAILING_GAP;
        let trailing = if available >= trailing_room {
            TAB_STRIP_TRAILING_GAP
        } else {
            0.0
        };
        let viewport_limit = (available - add_size.x - TAB_STRIP_ADD_GAP - trailing).max(0.0);
        let natural = self.chips_width();
        self.overflow = natural > viewport_limit + 0.5;
        let viewport_width = natural.min(viewport_limit);
        self.scroll_size = self.scrollable.layout(
            SizeConstraint::new(
                vec2f(viewport_width, chips_height),
                vec2f(viewport_width, chips_height),
            ),
            ctx,
            app,
        );
        self.reveal_selected(self.scroll_size.x);
        // While the chips fit, the row ends immediately after the `+`; when
        // they overflow it takes the whole section so the `+` can stop 30 pt
        // short of the trailing controls.
        let width = if self.overflow {
            available
        } else {
            (self.scroll_size.x + TAB_STRIP_ADD_GAP + add_size.x).min(available)
        };
        let size = vec2f(width, height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let chips_y = origin.y + ((size.y - self.scroll_size.y) / 2.0).max(0.0);
        self.scrollable.paint(vec2f(origin.x, chips_y), ctx, app);
        // The chips are clipped by the viewport, so the trailing one would end
        // in a sharp cut. Paint the bar's own material over the last band of
        // the viewport, ramping to opaque at its edge: the chip's fill and label
        // dissolve into the bar instead. It is painted after the clipped row
        // and before the `+`, and its rect stops at the viewport edge, so the
        // add control and the window controls are untouched.
        if let Some(fade) = self.trailing_fade_rect(vec2f(origin.x, origin.y), chips_y) {
            if let Some(renderer) = ctx.renderer.as_mut() {
                renderer.fill_rect_fade_left(fade, app.theme.color(ColorToken::Surface), 0.0);
            }
        }
        let add_size = self.add.size().unwrap_or(Vector2F::zero());
        let add_x = if self.overflow {
            (origin.x + size.x - TAB_STRIP_TRAILING_GAP - add_size.x).max(origin.x)
        } else {
            origin.x + self.scroll_size.x + TAB_STRIP_ADD_GAP
        };
        self.add.paint(
            vec2f(add_x, origin.y + (size.y - add_size.y) / 2.0),
            ctx,
            app,
        );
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
        if let DispatchedEvent::MouseMove { position } = event {
            self.pointer = Some(*position);
        }
        // A press outside the clipped viewport belongs to the `+`, never to a
        // chip the strip has scrolled out of sight.
        let pointer_inside = match event {
            DispatchedEvent::MouseDown { position, .. }
            | DispatchedEvent::MouseUp { position, .. } => self.pointer_inside(*position),
            _ => self
                .pointer
                .map(|position| self.pointer_inside(position))
                .unwrap_or(false),
        };
        if pointer_inside
            || !matches!(event, DispatchedEvent::Scroll { .. })
                && !matches!(
                    event,
                    DispatchedEvent::MouseDown { .. } | DispatchedEvent::MouseUp { .. }
                )
        {
            if self.scrollable.dispatch_event(event, ctx, app) {
                return true;
            }
        }
        self.add.dispatch_event(event, ctx, app)
    }
}

/// Records the rect the Overview trigger painted at. The popover is anchored
/// to the control that opens it, and the control paints before the popover in
/// the same frame.
pub(super) struct AnchorProbe {
    child: Box<dyn Element>,
    rect: Rc<RefCell<Option<RectF>>>,
}

impl AnchorProbe {
    pub(super) fn new(child: Box<dyn Element>, rect: Rc<RefCell<Option<RectF>>>) -> Self {
        Self { child, rect }
    }
}

impl Element for AnchorProbe {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.child.layout(constraint, ctx, app)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        let size = self.child.size().unwrap_or(Vector2F::zero());
        *self.rect.borrow_mut() = Some(RectF::new(
            PointF::new(origin.x, origin.y),
            Size2F::new(size.x, size.y),
        ));
        self.child.paint(origin, ctx, app);
    }

    fn size(&self) -> Option<Vector2F> {
        self.child.size()
    }

    fn origin(&self) -> Option<Point> {
        self.child.origin()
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

/// Frame one side-tab topbar row at the shared height and centre it on the
/// row's cross axis. The row's own content height changes with its trailing
/// controls (the empty Side Question has none, Terminal and Files have a 26 pt
/// button); without this frame that difference showed as a different label
/// baseline and a different rule position on each tab.
pub(crate) fn side_tab_topbar_frame(row: Box<dyn Element>) -> Box<dyn Element> {
    ConstrainedBox::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(goble_ui::elements::MainAxisAlignment::Center)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(row)
            .finish(),
    )
    .with_height(SIDE_TAB_TOPBAR_HEIGHT)
    .finish()
}

/// AF: the per-tab content topbar. The Review tab owns a richer one inside
/// `diff_panel`, so it is not wrapped here.
pub(super) fn side_tab_topbar(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    kind: SideTabKind,
) -> Box<dyn Element> {
    let on_side_tab = actions.on_side_tab.clone();
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(2.0);
    let mut title: Option<Box<dyn Element>> = None;
    let (label, trailing): (String, Option<Box<dyn Element>>) = match kind {
        SideTabKind::SubAgent => {
            let label = state
                .side_sub_agent_view
                .as_ref()
                .map(|view| {
                    view.row
                        .as_ref()
                        .map(|row| {
                            if row.description.trim().is_empty() {
                                row.subagent_type.clone()
                            } else {
                                row.description.clone()
                            }
                        })
                        .unwrap_or_else(|| view.child_id.clone())
                })
                .unwrap_or_else(|| "Subagent".to_string());
            // The same robot mark the strip chip wears, so the tab and its
            // content topbar name one surface.
            title = Some(
                Flex::row()
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(6.0)
                    .with_child(
                        Icon::new("robot")
                            .with_size(14.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_child(
                        Text::new(label.clone())
                            .with_font_size(12.5)
                            .with_weight(FontWeight::Medium)
                            .with_theme_color(ColorToken::Text, app)
                            .with_max_lines(1)
                            .finish(),
                    )
                    .finish(),
            );
            (label, None)
        }
        SideTabKind::Terminal => {
            let toggle = {
                let on_side_tab = on_side_tab.clone();
                move || (on_side_tab.borrow_mut())(SideTabAction::ToggleRail)
            };
            (
                "zsh".to_string(),
                Some(
                    Tooltip::new(
                        TopbarButton::new(
                            Icon::new("menu-01")
                                .with_size(14.0)
                                .with_theme_color(ColorToken::Muted, app)
                                .finish(),
                        )
                        .with_size(26.0)
                        .with_corner_radius(13.0)
                        .with_on_click(toggle)
                        .finish(),
                        "Toggle tasks",
                    )
                    .with_position(TooltipPosition::Below)
                    .finish(),
                ),
            )
        }
        SideTabKind::TaskOutput => {
            let text = task_output_text(state);
            let on_copy = actions.on_copy_terminal.clone();
            let copy = Tooltip::new(
                TopbarButton::new(
                    Icon::new("copy")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_size(26.0)
                .with_corner_radius(6.0)
                .with_on_click(move || (on_copy.borrow_mut())(text.clone()))
                .finish(),
                "Copy output",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            let toggle = {
                let on_side_tab = on_side_tab.clone();
                move || (on_side_tab.borrow_mut())(SideTabAction::ToggleRail)
            };
            let chevron = Tooltip::new(
                TopbarButton::new(
                    Icon::new(if state.side_rail_open {
                        "chevron-right"
                    } else {
                        "chevron-left"
                    })
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                )
                .with_size(26.0)
                .with_corner_radius(6.0)
                .with_on_click(toggle)
                .finish(),
                "Toggle tasks",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            (
                "Background Task Output".to_string(),
                Some(
                    Flex::row()
                        .with_cross_axis_alignment(CrossAxisAlignment::Center)
                        .with_spacing(2.0)
                        .with_child(copy)
                        .with_child(chevron)
                        .finish(),
                ),
            )
        }
        SideTabKind::Agent => {
            // The owner's two side-question actions exist only once the
            // conversation has a turn: an empty side question pays no trailing
            // control and keeps the one-line topbar. Both buttons are ordinary
            // `TopbarButton`s, so their hover fill and their size are the same
            // as every other tab's trailing control, and the row's height does
            // not change when they appear.
            let trailing = (!state.side_questions.is_empty()).then(|| {
                let on_continue = on_side_tab.clone();
                let on_delete = on_side_tab.clone();
                let continue_button = Tooltip::new(
                    TopbarButton::new(
                        Icon::new("new-conversation")
                            .with_size(14.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_size(26.0)
                    .with_corner_radius(7.0)
                    .with_on_click(move || {
                        (on_continue.borrow_mut())(SideTabAction::ContinueSideQuestion)
                    })
                    .finish(),
                    "Continue as a New Conversation",
                )
                .with_position(TooltipPosition::Below)
                .finish();
                let delete_button = Tooltip::new(
                    TopbarButton::new(
                        Icon::new("trash-02")
                            .with_size(14.0)
                            .with_theme_color(ColorToken::Muted, app)
                            .finish(),
                    )
                    .with_size(26.0)
                    .with_corner_radius(7.0)
                    .with_on_click(move || {
                        (on_delete.borrow_mut())(SideTabAction::DeleteSideQuestion)
                    })
                    .finish(),
                    "Delete side question",
                )
                .with_position(TooltipPosition::Below)
                .finish();
                Flex::row()
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(2.0)
                    .with_child(continue_button)
                    .with_child(delete_button)
                    .finish()
            });
            ("New side question".to_string(), trailing)
        }
        SideTabKind::Files => {
            let label = state
                .side_file
                .clone()
                .or_else(|| {
                    state
                        .spaces
                        .get(state.active_space)
                        .and_then(|space| space.leaf_kind(state.active_pane_id))
                        .and_then(|kind| match kind {
                            PaneKind::File { path } => Some(path.clone()),
                            _ => None,
                        })
                })
                .unwrap_or_else(|| "Files".to_string());
            let on_open = actions.on_open_files_tab.clone();
            (
                label,
                Some(
                    Flex::row()
                        .with_cross_axis_alignment(CrossAxisAlignment::Center)
                        .with_spacing(2.0)
                        .with_child(side_file_tree_toggle(app, state, actions))
                        .with_child(
                            Tooltip::new(
                                TopbarButton::new(
                                    Icon::new("folder")
                                        .with_size(14.0)
                                        .with_theme_color(ColorToken::Muted, app)
                                        .finish(),
                                )
                                .with_size(26.0)
                                .with_corner_radius(6.0)
                                .with_on_click(move || (on_open.borrow_mut())())
                                .finish(),
                                "Browse files",
                            )
                            .with_position(TooltipPosition::Below)
                            .finish(),
                        )
                        .finish(),
                ),
            )
        }
        SideTabKind::ImagePreview(_) | SideTabKind::VideoPreview(_) => {
            let id = kind.preview_id().unwrap_or_default();
            let tab = state.preview_tabs.iter().find(|tab| tab.id == id);
            let path = tab.map(|tab| tab.path.clone()).unwrap_or_default();
            let label = if path.is_empty() {
                kind.title().to_string()
            } else {
                crate::state::display_path(&path)
            };
            title = tab.and_then(|tab| {
                (!path.is_empty()).then(|| {
                    let breadcrumbs = crate::ui::file_breadcrumbs::build_file_breadcrumbs(
                        app, state, actions, &path,
                    );
                    let on_menu = actions.on_file_menu.clone();
                    let menu_path = path.clone();
                    crate::ui::file_menu::context_click(
                        breadcrumbs,
                        Rc::new(RefCell::new(move |at| {
                            (on_menu.borrow_mut())(menu_path.clone(), menu_path.clone(), at);
                        })),
                    )
                })
            });
            let controls =
                tab.map(|tab| crate::ui::preview::build_preview_controls(app, actions, tab));
            (label, controls)
        }
        SideTabKind::Overview => ("Overview".to_string(), None),
        SideTabKind::NewTab => ("New tab".to_string(), None),
        SideTabKind::Browser => (crate::ui::browser::browser_tab_label(state), None),
        SideTabKind::FileTab => {
            let path = state.side_file_tab.clone().unwrap_or_default();
            let label = if path.is_empty() {
                "File".to_string()
            } else {
                crate::state::display_path(&path)
            };
            // 1318: the topbar title is the clickable path breadcrumb row, not
            // one truncated string.
            if !path.is_empty() {
                let breadcrumbs =
                    crate::ui::file_breadcrumbs::build_file_breadcrumbs(app, state, actions, &path);
                // 1359: the open file's topbar is one of its surfaces: a
                // secondary press on the path offers Copy file path and the
                // platform reveal.
                let on_menu = actions.on_file_menu.clone();
                let menu_path = path.clone();
                title = Some(crate::ui::file_menu::context_click(
                    breadcrumbs,
                    Rc::new(RefCell::new(move |at| {
                        (on_menu.borrow_mut())(menu_path.clone(), menu_path.clone(), at);
                    })),
                ));
            }
            let pane_id = state.active_pane_id;
            let exists = !path.is_empty() && std::path::Path::new(&path).exists();
            let markdown = !path.is_empty() && crate::state::is_markdown_file(&path);
            let reveal_label = crate::ui::file_menu::file_actions_reveal_label();
            let mut items: Vec<PopupMenuItem> = Vec::new();
            let mut dispatch: Vec<crate::ui::FileViewAction> = Vec::new();
            let mut item = |menu: PopupMenuItem, action: crate::ui::FileViewAction| {
                items.push(menu);
                dispatch.push(action);
            };

            let mut copy_content = PopupMenuItem::new("Copy content").with_icon("copy");
            if !exists {
                copy_content = copy_content.disabled();
            }
            item(copy_content, crate::ui::FileViewAction::CopyContent(path.clone()));

            let mut download = PopupMenuItem::new("Download file").with_icon("download");
            if !exists {
                download = download.disabled();
            }
            item(download, crate::ui::FileViewAction::DownloadFile(path.clone()));

            let mut copy_path = PopupMenuItem::new("Copy path").with_icon("link");
            if path.is_empty() {
                copy_path = copy_path.disabled();
            }
            item(copy_path, crate::ui::FileViewAction::CopyPath(path.clone()));

            let mut reveal = PopupMenuItem::new(reveal_label).with_icon("folder-open");
            if !exists {
                reveal = reveal.disabled();
            }
            item(reveal, crate::ui::FileViewAction::Reveal(path.clone()));

            item(
                PopupMenuItem::new("Find in file")
                    .with_icon("search")
                    .with_separator_before(),
                crate::ui::FileViewAction::Find,
            );
            if markdown {
                item(
                    PopupMenuItem::new(if state.side_file_formatted {
                        "Show source code"
                    } else {
                        "Show formatted preview"
                    })
                    .with_icon(if state.side_file_formatted {
                        "code"
                    } else {
                        "eye"
                    }),
                    crate::ui::FileViewAction::ToggleMarkdownPreview,
                );
            }
            item(
                PopupMenuItem::new("Review changes").with_icon("square-split-horizontal"),
                crate::ui::FileViewAction::ReviewChanges(pane_id),
            );

            let menu_trigger = Tooltip::new(
                TopbarButton::new(
                    Icon::new("dots-vertical")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_active(*state.file_topbar_menu_open.borrow())
                .finish(),
                "More actions",
            )
            .with_position(TooltipPosition::Below)
            .finish();
            let on_menu = actions.on_file_view.clone();
            let menu = PopupMenu::new(menu_trigger, items)
                .with_open(state.file_topbar_menu_open.clone())
                .with_menu_id("file.actions")
                .with_position(PopupMenuPosition::BelowEnd)
                .with_max_height(popover::max_height(state.window_size.y))
                .with_last_layer_panel(true)
                .with_on_select(move |index| {
                    if let Some(action) = dispatch.get(index) {
                        (on_menu.borrow_mut())(action.clone());
                    }
                })
                .finish();

            let on_wrap = actions.on_file_view.clone();
            let wrap = Tooltip::new(
                TopbarButton::new(
                    Icon::new("wrap-text")
                        .with_size(14.0)
                        .with_color(if state.word_wrap {
                            app.theme.color(ColorToken::Accent)
                        } else {
                            app.theme.color(ColorToken::Text)
                        })
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_active(state.word_wrap)
                .with_on_click(move || {
                    (on_wrap.borrow_mut())(crate::ui::FileViewAction::ToggleWrap)
                })
                .finish(),
                "Word wrap",
            )
            .with_position(TooltipPosition::Below)
            .finish();

            let refresh_path = path.clone();
            let on_refresh = actions.on_file_view.clone();
            let refresh = Tooltip::new(
                TopbarButton::new(
                    Icon::new("refresh")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_disabled(path.is_empty())
                .with_on_click(move || {
                    (on_refresh.borrow_mut())(crate::ui::FileViewAction::Refresh(
                        refresh_path.clone(),
                    ))
                })
                .finish(),
                "Refresh file",
            )
            .with_position(TooltipPosition::Below)
            .finish();

            // 1319/GN: one lucide `list` control toggles the file sidebar; its
            // 24 pt box, 14 pt glyph and active fill match the other three
            // controls on the row.
            let on_tree = actions.on_file_view.clone();
            let file_tree = Tooltip::new(
                TopbarButton::new(
                    Icon::new("list")
                        .with_size(14.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_size(24.0)
                .with_corner_radius(6.0)
                .with_active(state.side_file_tree_open)
                .with_on_click(move || {
                    (on_tree.borrow_mut())(crate::ui::FileViewAction::ToggleSidebar)
                })
                .finish(),
                if state.side_file_tree_open {
                    "Hide file sidebar"
                } else {
                    "Show file sidebar"
                },
            )
            .with_position(TooltipPosition::Below)
            .finish();

            let controls = Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(2.0)
                .with_child(menu)
                .with_child(wrap)
                .with_child(refresh)
                .with_child(file_tree)
                .finish();
            (label, Some(controls))
        }
        SideTabKind::Review => ("Review".to_string(), None),
    };
    let title: Box<dyn Element> = title.unwrap_or_else(|| {
        Text::new(label)
            .with_font_size(12.5)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish()
    });
    row = row.with_child(Expanded::new(title).finish());
    if let Some(trailing) = trailing {
        row = row.with_child(trailing);
    }
    side_tab_topbar_frame(
        Container::new(row.finish())
            .with_padding(EdgeInsets::new(
                SIDE_TAB_TOPBAR_PADDING,
                2.0,
                SIDE_TAB_TOPBAR_PADDING,
                2.0,
            ))
            .finish(),
    )
}

/// 848: the file tab's tree control. One press folds the tree column away or
/// brings it back; the same state survives the frame rebuild.
pub(super) fn side_file_tree_toggle(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let toggle = actions.on_toggle_side_file_tree.clone();
    Tooltip::new(
        TopbarButton::new(
            Icon::new("list")
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(24.0)
        .with_corner_radius(6.0)
        .with_active(state.side_file_tree_open)
        .with_on_click(move || (toggle.borrow_mut())())
        .finish(),
        if state.side_file_tree_open {
            "Hide file tree"
        } else {
            "Show file tree"
        },
    )
    .with_position(TooltipPosition::Below)
    .finish()
}
