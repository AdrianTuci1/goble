use super::controls::{
    overview_section_header, overview_section_rule, section_collapsed, HoverInk, OverviewAction,
    OverviewSeeAll,
};
use super::*;

pub(super) fn task_output_text(state: &UiSnapshot) -> String {
    state
        .pane_live_work
        .get(&state.active_pane_id)
        .map(|items| {
            items
                .iter()
                .map(|item| item.description.clone())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// AF: the Task Output body as a monospace, line-numbered code view.
pub(super) fn task_output_view(app: &AppContext, state: &UiSnapshot) -> Box<dyn Element> {
    let items = state
        .pane_live_work
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0);
    if items.is_empty() {
        column = column.with_child(
            Text::new("No task output")
                .with_font_family(FontFamily::Mono)
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    } else {
        for (index, item) in items.iter().enumerate() {
            column = column.with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_spacing(10.0)
                    .with_child(
                        ConstrainedBox::new(
                            Text::new(format!("{}", index + 1))
                                .with_font_family(FontFamily::Mono)
                                .with_font_size(11.0)
                                .with_theme_color(ColorToken::Muted, app)
                                .finish(),
                        )
                        .with_width(28.0)
                        .finish(),
                    )
                    .with_child(
                        Expanded::new(
                            Text::new(item.description.clone())
                                .with_font_family(FontFamily::Mono)
                                .with_font_size(11.5)
                                .with_theme_color(ColorToken::Text, app)
                                .with_max_lines(1)
                                .finish(),
                        )
                        .finish(),
                    )
                    .finish(),
            );
        }
    }
    Scrollable::new(
        Container::new(column.finish())
            .with_padding(EdgeInsets::uniform(10.0))
            .finish(),
        Axis::Vertical,
    )
    .finish()
}

/// AF: Terminal / Task Output body with the shared Terminals + Background Tasks
/// rail on the right, separated by one full-height rule.
pub(super) fn side_body_with_rail(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    body: Box<dyn Element>,
) -> Box<dyn Element> {
    let rail = side_tasks_rail(app, state, actions);
    let rule = ConstrainedBox::new(
        Container::new(
            Flex::column()
                .with_main_axis_size(MainAxisSize::Max)
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(ColorToken::Border)))
        .finish(),
    )
    .with_width(1.0)
    .finish();
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(body).finish())
        .with_child(rule)
        .with_child(rail)
        .finish()
}

pub(super) fn side_tasks_rail(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let terminal_ids: Vec<u64> = {
        let sessions = state.terminal.borrow();
        let mut ids: Vec<u64> = sessions.sessions.keys().copied().collect();
        ids.sort_unstable();
        ids
    };
    let active_index = terminal_ids
        .iter()
        .position(|id| *id == state.active_pane_id)
        .unwrap_or(0);
    let previous = terminal_ids
        .get(
            active_index
                .wrapping_sub(1)
                .min(terminal_ids.len().saturating_sub(1)),
        )
        .copied();
    let next = terminal_ids
        .get((active_index + 1) % terminal_ids.len().max(1))
        .copied();
    let activate = actions.on_pane_activate.clone();
    let prev_button = TopbarButton::new(
        Icon::new("chevron-up")
            .with_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(20.0)
    .with_on_click(move || {
        if let Some(id) = previous {
            (activate.borrow_mut())(id);
        }
    })
    .finish();
    let activate_next = actions.on_pane_activate.clone();
    let next_button = TopbarButton::new(
        Icon::new("chevron-down")
            .with_size(12.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(20.0)
    .with_on_click(move || {
        if let Some(id) = next {
            (activate_next.borrow_mut())(id);
        }
    })
    .finish();
    let mut header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(muted_line(app, "Terminals"))
        .with_child(Spacer::new().finish())
        .with_child(prev_button)
        .with_child(next_button)
        .finish();
    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(1.0)
        .with_child(header);
    for (index, id) in terminal_ids.iter().enumerate() {
        let title = state
            .pane_titles
            .get(id)
            .cloned()
            .unwrap_or_else(|| "Terminal".to_string());
        let on_activate = actions.on_pane_activate.clone();
        let activate_id = *id;
        let on_close = actions.on_close_pane.clone();
        let on_close_activate = actions.on_pane_activate.clone();
        let close = Tooltip::new(
            TopbarButton::new(
                Icon::new("x")
                    .with_size(10.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_size(18.0)
            .with_on_click(move || {
                (on_close_activate.borrow_mut())(activate_id);
                (on_close.borrow_mut())();
            })
            .finish(),
            "Close terminal",
        )
        .with_position(TooltipPosition::Below)
        .finish();
        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Expanded::new(
                    Text::new(title)
                        .with_font_family(FontFamily::Mono)
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Text, app)
                        .with_max_lines(1)
                        .finish(),
                )
                .finish(),
            )
            .with_child(close)
            .finish();
        column = column.with_child(
            HoverRow::new(
                Container::new(row)
                    .with_padding(EdgeInsets::new(4.0, 8.0, 4.0, 4.0))
                    .finish(),
            )
            .with_selected(index == active_index && *id == state.active_pane_id)
            .with_on_click(move || (on_activate.borrow_mut())(activate_id))
            .finish(),
        );
    }
    let tasks = state
        .pane_live_work
        .get(&state.active_pane_id)
        .cloned()
        .unwrap_or_default();
    let artifact_total = state.artifacts.len();
    if !tasks.is_empty() || artifact_total > 0 {
        let mut body = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(SIDEBAR_ROW_GAP);
        // 359/1423: no tasks means no heading at all; when there are tasks the
        // rows are the same conversation-card anatomy the Overview uses.
        if !tasks.is_empty() {
            body = body.with_child(
                Container::new(muted_line(app, "Background Tasks"))
                    .with_padding(EdgeInsets::new(12.0, 8.0, 0.0, 2.0))
                    .finish(),
            );
            let on_side = actions.on_side_tab.clone();
            for task in &tasks {
                let icon = if task.description.contains("failed") {
                    "circle-x"
                } else if task.description.contains("finished") || task.description.contains("done")
                {
                    "check"
                } else {
                    "terminal-2"
                };
                let on_side = on_side.clone();
                body = body.with_child(overview_icon_card(
                    app,
                    icon,
                    task.description.clone(),
                    None,
                    false,
                    move || (on_side.borrow_mut())(SideTabAction::Add(SideTabKind::TaskOutput)),
                ));
            }
        } else {
            body = body.with_child(
                Container::new(muted_line(app, "No background tasks"))
                    .with_padding(EdgeInsets::new(12.0, 4.0, 8.0, 4.0))
                    .finish(),
            );
        }
        // The conversation's real Markdown documents, the rail's third section.
        // The same count and last-four rule the Overview applies; the rail only
        // shows it when there is at least one document.
        if artifact_total > 0 {
            body = body.with_child(
                Container::new(section_header(app, "Artifacts", artifact_total))
                    .with_padding(EdgeInsets::new(12.0, 8.0, 4.0, 2.0))
                    .finish(),
            );
            let on_open = actions.on_open_artifact.clone();
            for artifact in state.artifacts.iter().take(4.min(artifact_total)) {
                let on_open = on_open.clone();
                let path = artifact.path.clone();
                let meta = artifact
                    .plan
                    .as_ref()
                    .map(|plan| format!("{}/{}", plan.done_count(), plan.total()));
                body = body.with_child(overview_icon_card(
                    app,
                    if artifact.plan.is_some() {
                        "flat-list"
                    } else {
                        "file"
                    },
                    artifact.title.clone(),
                    meta,
                    false,
                    move || (on_open.borrow_mut())(path.clone()),
                ));
            }
            if artifact_total > 4 {
                let on_open_page = actions.on_open_overview_section_page.clone();
                let key = OVERVIEW_ARTIFACTS_SEE_ALL.to_string();
                body = body.with_child(
                    Padding::new(
                        OverviewSeeAll::new(app, move || (on_open_page.borrow_mut())(key.clone()))
                            .with_focused(
                                state.overview_focus_key.borrow().as_deref()
                                    == Some(
                                        overview_see_all_focus_key(OVERVIEW_ARTIFACTS_SEE_ALL)
                                            .as_str(),
                                    ),
                            )
                            .finish(),
                        EdgeInsets::new(
                            SIDEBAR_PAINT_INSET
                                + SIDEBAR_ROW_PADDING_START
                                + SIDEBAR_LEADING_SLOT_W
                                + SIDEBAR_LABEL_GAP,
                            0.0,
                            0.0,
                            0.0,
                        ),
                    )
                    .finish(),
                );
            }
        }
        column = column.with_child(body.finish());
    }
    let scroll = Scrollable::new(column.finish(), Axis::Vertical).finish();
    let rail = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(scroll).finish())
        .finish();
    ConstrainedBox::new(
        Container::new(rail)
            .with_border(Border::left(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .finish(),
    )
    .with_width(188.0)
    .finish()
}

pub(super) fn panel_row(
    app: &AppContext,
    icon: &'static str,
    label: &str,
    disabled: bool,
    trailing: Option<&'static str>,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(
            Icon::new(icon)
                .with_size(15.0)
                .with_theme_color(
                    if disabled {
                        ColorToken::Border
                    } else {
                        ColorToken::Muted
                    },
                    app,
                )
                .finish(),
        )
        .with_child(
            Text::new(label)
                .with_font_size(SIDEBAR_TITLE_SIZE)
                .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                .with_theme_color(
                    if disabled {
                        ColorToken::Muted
                    } else {
                        ColorToken::Text
                    },
                    app,
                )
                .finish(),
        )
        .with_child(Spacer::new().finish());
    if let Some(trailing) = trailing {
        row = row.with_child(
            Icon::new(trailing)
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    row.finish()
}

/// 1423: one card row inside an Overview section, on exactly the anatomy of a
/// sidebar conversation card: a 32 pt row, the card inset 3 pt from the row box
/// with a 12 pt radius, 9/8 pt inner padding, the 20 pt title line and the
/// sidebar's own Hover/Selected tokens. It has no geometry of its own.
pub(crate) fn overview_card_row(
    content: Box<dyn Element>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let vertical = (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0;
    Padding::new(
        HoverRow::new(content)
            .with_padding(EdgeInsets::new(
                SIDEBAR_ROW_PADDING_START,
                vertical,
                SIDEBAR_ROW_PADDING_END,
                vertical,
            ))
            .with_corner_radius(SIDEBAR_ROW_RADIUS)
            .with_fill_width()
            .with_selected(selected)
            .with_on_click(on_click)
            .finish(),
        EdgeInsets::new(SIDEBAR_PAINT_INSET, 0.0, SIDEBAR_PAINT_INSET, 0.0),
    )
    .finish()
}

/// HK: a card title on the conversation card's 14 pt/20 pt line. The label is
/// cut with an ellipsis at the width the card leaves it, so a very long
/// artifact/question/task name never wraps, never pushes the row taller and
/// never reaches the trailing meta or the chevron.
pub(super) struct OverviewCardLabel {
    text: String,
    child: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl OverviewCardLabel {
    fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            child: None,
            size: None,
            origin: None,
        }
    }
}

impl Element for OverviewCardLabel {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let label = truncate_with_ellipsis(
            &self.text,
            SIDEBAR_TITLE_SIZE,
            SIDEBAR_TITLE_LINE,
            constraint.max.x,
        );
        let mut child = Text::new(label)
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .with_max_lines(1)
            .finish();
        let size = child.layout(constraint, ctx, app);
        self.child = Some(child);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if let Some(child) = self.child.as_mut() {
            child.paint(origin, ctx, app);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// 1423: the text hierarchy every section card shares with a conversation
/// card: a 14 pt/20 pt title and an optional 10 pt/16 pt trailing meta.
pub(super) fn overview_card_title(_app: &AppContext, text: String) -> Box<dyn Element> {
    Expanded::new(OverviewCardLabel::new(text).finish()).finish()
}

pub(super) fn overview_card_meta(app: &AppContext, text: String) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(SIDEBAR_MUTED_SIZE)
        .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .with_max_lines(1)
        .finish()
}

/// 1423: the three section-card anatomies, all routed through
/// [`overview_card_row`] so the eyebrow/icon/title/meta columns line up with
/// the sidebar's leading slot and label grid.
pub(super) fn overview_icon_card(
    app: &AppContext,
    icon: &'static str,
    title: String,
    meta: Option<String>,
    selected: bool,
    on_click: impl FnMut() + 'static,
) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(SIDEBAR_LABEL_GAP)
        .with_child(
            Icon::new(icon)
                .with_size(SIDEBAR_LEADING_SLOT_W)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_child(overview_card_title(app, title));
    if let Some(meta) = meta {
        row = row.with_child(overview_card_meta(app, meta));
    }
    overview_card_row(row.finish(), selected, on_click)
}

/// 1423/HM: one live Overview section, built by BOTH the popover and the right
/// side panel. The block is the same component at either width: the section's
/// horizontal rule, its muted-until-hovered title and count, then the
/// sidebar-card rows and the optional "See all" on the popover's own 2 pt grid.
/// A section with no content is never built, so an empty section draws neither
/// rule, title nor rows. The fold lives in the shared `collapsed_sections`
/// cell, so a section folded in one surface is folded in the other.
pub(super) fn overview_section_block(
    app: &AppContext,
    state: &UiSnapshot,
    label: &str,
    count: usize,
    collapse_key: &'static str,
    on_toggle: Rc<RefCell<dyn FnMut(String)>>,
    rows: Vec<Box<dyn Element>>,
    see_all: Option<Box<dyn Element>>,
) -> (Box<dyn Element>, OverviewAction) {
    let collapsed = section_collapsed(state, collapse_key);
    let (header, action) =
        overview_section_header(app, label, count, collapsed, collapse_key, on_toggle);
    let mut block = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(popover::ROW_SPACING)
        .with_child(overview_section_rule())
        .with_child(header);
    if !collapsed {
        for row in rows {
            block = block.with_child(row);
        }
        if let Some(see_all) = see_all {
            block = block.with_child(see_all);
        }
    }
    // The section header is one keyboard stop; its whole block is the thing to
    // bring into view when the keyboard lands on it.
    let block = super::controls::track_bounds(block.finish(), action.bounds());
    (block, action)
}

pub(super) fn overview_section_see_all(
    app: &AppContext,
    state: &UiSnapshot,
    section: &str,
    on_open: Rc<RefCell<dyn FnMut(String)>>,
) -> Box<dyn Element> {
    let key = section.to_string();
    let focus_key = overview_see_all_focus_key(section);
    let focused = state.overview_focus_key.borrow().as_deref() == Some(focus_key.as_str());
    Padding::new(
        OverviewSeeAll::new(app, move || (on_open.borrow_mut())(key.clone()))
            .with_focused(focused)
            .finish(),
        EdgeInsets::new(
            SIDEBAR_PAINT_INSET
                + SIDEBAR_ROW_PADDING_START
                + SIDEBAR_LEADING_SLOT_W
                + SIDEBAR_LABEL_GAP,
            0.0,
            0.0,
            0.0,
        ),
    )
    .finish()
}

/// HK: a section heading is muted at rest and normal ink only while its own
/// title is under the pointer. The count to its right is a separate cell, so
/// hovering it never recolours the title, and no heading paints a band.
pub(super) fn section_header(app: &AppContext, label: &str, count: usize) -> Box<dyn Element> {
    let title = |color: ColorToken| -> Box<dyn Element> {
        Text::new(label.to_string())
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_theme_color(color, app)
            .finish()
    };
    Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(6.0)
        .with_child(
            HoverInk::new(title(ColorToken::Muted), title(ColorToken::Text))
                .with_padding(EdgeInsets::new(0.0, 2.0, 0.0, 2.0))
                .finish(),
        )
        .with_child(
            Container::new(
                Text::new(count.to_string())
                    .with_font_size(SIDEBAR_MUTED_SIZE)
                    .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_corner_radius(9.0)
            .with_padding(EdgeInsets::new(2.0, 6.0, 2.0, 6.0))
            .finish(),
        )
        .finish()
}

pub(super) fn muted_line(app: &AppContext, text: &str) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(SIDEBAR_MUTED_SIZE)
        .with_line_height(SIDEBAR_MUTED_LINE / SIDEBAR_MUTED_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .finish()
}
