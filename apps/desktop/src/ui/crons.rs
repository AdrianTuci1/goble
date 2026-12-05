//! Agent crons drawer: scheduled tasks list + create.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::interactive::{handle_mouse_event, InteractiveState};
use goble_ui::elements::{
    AppContext, Axis, Border, Button, ButtonVariant, ConstrainedBox, Container, CrossAxisAlignment,
    Divider, EdgeInsets, Element, EventContext, Expanded, Fill, Flex, HoverRow, Icon,
    LayoutContext, MainAxisAlignment, MainAxisSize, PaintContext, Point, PopupMenu, PopupMenuItem,
    PopupMenuPosition, Rect, Scrollable, SizeConstraint, Spacer, Switch, Text, TopbarButton,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::{ColorToken, SpacingToken};

use super::{CronEntry, UiActions, UiSnapshot};

/// One half of the joined New control. The fill is painted here rather than by
/// a `HoverRow`, because the casing is the inverse surface (white in the dark
/// theme, ink in the light one) and its hover step is a mix of the two — a
/// theme `Hover` token would turn the white half into a dark plaque.
struct SplitSegment {
    content: Box<dyn Element>,
    fill: ColorU,
    hover_fill: ColorU,
    corner_radius: f32,
    height: f32,
    on_click: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    state: InteractiveState,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl SplitSegment {
    fn new(
        content: Box<dyn Element>,
        fill: ColorU,
        hover_fill: ColorU,
        corner_radius: f32,
        height: f32,
    ) -> Self {
        Self {
            content,
            fill,
            hover_fill,
            corner_radius,
            height,
            on_click: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }
}

impl Element for SplitSegment {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        let content = self.content.layout(constraint, ctx, app);
        let size = vec2f(content.x, content.y.max(self.height));
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        let bounds = goble_ui::geometry::rectf(origin.x, origin.y, size.x, size.y);
        let fill = if ctx.hovered(bounds) {
            self.hover_fill
        } else {
            self.fill
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(bounds, fill, self.corner_radius);
        }
        let content_size = self.content.size().unwrap_or(Vector2F::zero());
        self.content.paint(
            vec2f(origin.x, origin.y + (size.y - content_size.y) / 2.0),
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
        _app: &AppContext,
    ) -> bool {
        let bounds = match self.bounds() {
            Some(bounds) => bounds,
            None => return false,
        };
        let cb = self.on_click.clone();
        let mut on_click = move || {
            if let Some(cb) = cb.as_ref() {
                (cb.borrow_mut())();
            }
        };
        handle_mouse_event(&mut self.state, event, bounds, ctx, &mut on_click)
    }
}

/// Right-anchored crons drawer content: header with close, scrollable list of
/// scheduled tasks, and a create button at the bottom.
pub fn build_crons_drawer(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let spacing = app.theme.spacing_px(SpacingToken::Md);
    let sm = app.theme.spacing_px(SpacingToken::Sm);

    let on_close_crons = actions.on_close_crons.clone();
    let close_button = TopbarButton::new(
        Icon::new("close")
            .with_size(16.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(28.0)
    .with_on_click(move || (on_close_crons.borrow_mut())())
    .finish();

    let header = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(sm)
        .with_child(
            Text::new("Automations")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Spacer::new().finish())
        .with_child(close_button)
        .finish();

    let mut list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(sm);
    if state.crons.is_empty() {
        list = list.with_child(
            Text::new("No scheduled tasks yet.")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    for (index, cron) in state.crons.iter().enumerate() {
        list = list.with_child(build_cron_row(app, cron, actions));
    }

    let on_cron_create = actions.on_cron_create.clone();
    let create_button = Button::new(Text::new("New automation").finish())
        .with_variant(ButtonVariant::Primary)
        .with_on_click(move || (on_cron_create.borrow_mut())())
        .finish();

    let mut column = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(spacing);
    column = column.with_child(header);
    column = column.with_child(Divider::horizontal().finish());
    column = column.with_child(Expanded::new(
        Scrollable::new(list.finish(), Axis::Vertical).finish(),
    ).finish());
    column = column.with_child(create_button);

    Container::new(column.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_padding(EdgeInsets::uniform(spacing))
        .finish()
}

/// One scheduled task row: status dot, name + schedule, trigger and delete.
fn build_cron_row(app: &AppContext, cron: &CronEntry, actions: &UiActions) -> Box<dyn Element> {
    let spacing = app.theme.spacing_px(SpacingToken::Sm);
    let radius = app.theme.radius_px();

    let status_color = if cron.enabled {
        ColorToken::Success
    } else {
        ColorToken::Muted
    };
    let status = if cron.enabled { "enabled" } else { "disabled" };

    let info = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(2.0)
        .with_child(
            Text::new(cron.name.clone())
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            Text::new(format!(
                "{} · {} · last run {}",
                cron.schedule, status, cron.last_run
            ))
            .with_font_size(11.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
        )
        .finish();

    let on_toggle = actions.on_cron_toggle.clone();
    let toggle = Switch::new()
        .with_checked(cron.enabled)
        .with_size(vec2f(34.0, 18.0))
        .with_on_change({
            let id = cron.id.clone();
            move |enabled| (on_toggle.borrow_mut())(id.clone(), enabled)
        })
        .finish();
    let on_cron_trigger = actions.on_cron_trigger.clone();
    let trigger_button = TopbarButton::new(
        Icon::new("refresh")
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(28.0)
    .with_on_click({
        let id = cron.id.clone();
        move || (on_cron_trigger.borrow_mut())(id.clone())
    })
    .finish();

    let on_cron_delete = actions.on_cron_delete.clone();
    let delete_button = TopbarButton::new(
        Icon::new("trash")
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(28.0)
    .with_on_click({
        let id = cron.id.clone();
        move || (on_cron_delete.borrow_mut())(id.clone())
    })
    .finish();

    Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(spacing)
            .with_child(
                Container::new(Rect::new().with_size(vec2f(8.0, 8.0)).finish())
                    .with_background(Fill::Solid(app.theme.color(status_color)))
                    .with_corner_radius(4.0)
                    .finish(),
            )
            .with_child(info)
            .with_child(Spacer::new().finish())
            .with_child(toggle)
            .with_child(trigger_button)
            .with_child(delete_button)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_border(
        Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)),
    )
    .with_corner_radius(radius)
    .with_padding(EdgeInsets::uniform(spacing))
    .finish()
}

/// 349/350: the sidebar Automations popover — DSH's automation task list,
/// anchored over the shell, with a real switch per stored workflow and the
/// existing New cron action.
pub fn build_automations_popover(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let spacing = app.theme.spacing_px(SpacingToken::Sm);
    let on_close = actions.on_toggle_automations.clone();
    let close = TopbarButton::new(
        Icon::new("x")
            .with_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(24.0)
    .with_on_click(move || (on_close.borrow_mut())())
    .finish();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new("Automation tasks")
                .with_font_size(13.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Spacer::new().finish())
        .with_child(close)
        .finish();
    let mut list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(spacing);
    if state.crons.is_empty() {
        list = list.with_child(
            Text::new("No automation tasks yet.")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    for (index, cron) in state.crons.iter().enumerate() {
        let toggle_id = cron.id.clone();
        let on_toggle = actions.on_cron_toggle.clone();
        let toggle = Switch::new()
            .with_checked(cron.enabled)
            .with_size(vec2f(34.0, 18.0))
            .with_on_change(move |enabled| (on_toggle.borrow_mut())(toggle_id.clone(), enabled))
            .finish();
        let row = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(2.0)
            .with_child(
                Flex::row()
                    .with_main_axis_size(MainAxisSize::Max)
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_child(
                        Text::new(cron.name.clone())
                            .with_font_size(13.0)
                            .with_theme_color(ColorToken::Text, app)
                            .finish(),
                    )
                    .with_child(Spacer::new().finish())
                    .with_child(toggle)
                    .finish(),
            )
            .with_child(
                Text::new(format!("{} · last run {}", cron.schedule, cron.last_run))
                    .with_font_size(11.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish();
        let mut row = Container::new(row).with_padding(EdgeInsets::new(6.0, 4.0, 6.0, 4.0));
        if state.automations_highlight == index {
            row = row
                .with_background(Fill::Solid(app.theme.color(ColorToken::Selected)))
                .with_corner_radius(6.0);
        }
        list = list.with_child(row.finish());
    }
    let on_create = actions.on_cron_create.clone();
    let new_row = HoverRow::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Icon::new("plus")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Text::new("New automation")
                    .with_font_size(13.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(EdgeInsets::new(8.0, 6.0, 8.0, 6.0))
    .with_corner_radius(7.0)
    .with_on_click(move || (on_create.borrow_mut())())
    .finish();
    let new_row = if state.automations_highlight == state.crons.len() {
        Container::new(new_row)
            .with_background(Fill::Solid(app.theme.color(ColorToken::Selected)))
            .with_corner_radius(6.0)
            .finish()
    } else {
        new_row
    };
    let column = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(spacing)
        .with_child(header)
        .with_child(Divider::horizontal().finish())
        .with_child(Scrollable::new(list.finish(), Axis::Vertical).finish())
        .with_child(new_row)
        .finish();
    ConstrainedBox::new(
        Container::new(column)
            .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
            .with_border(
                goble_ui::elements::Border::all(1.0)
                    .with_border_color(app.theme.color(ColorToken::Border)),
            )
            .with_corner_radius(12.0)
            .with_padding(EdgeInsets::uniform(10.0))
            .finish(),
    )
    .with_width(480.0)
    .with_max_height(640.0)
    .finish()
}

/// The reference's joined New control: one solid casing split by a 1px rule
/// into a create half and a chevron half, each its own hover target, with the
/// menu hung from the arrow rather than from the whole button.
fn build_new_split(app: &AppContext, state: &UiSnapshot, actions: &UiActions) -> Box<dyn Element> {
    const HEIGHT: f32 = 28.0;
    const RADIUS: f32 = 7.0;

    // The casing is the inverse surface: white in the dark theme, ink in the
    // light one, so the control reads as a solid button on either page. The
    // hover step is the two mixed, never the theme `Hover` token (which would
    // turn the white half into a dark plaque).
    let casing = app.theme.color(ColorToken::Text);
    let ink = app.theme.color(ColorToken::Bg);
    let hover_fill = casing.mix(&ink, 0.10);
    let divider_color = casing.mix(&ink, 0.18);

    let on_create = actions.on_cron_create.clone();
    let create_label = Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Icon::new("plus")
                    .with_size(12.0)
                    .with_color(ink)
                    .finish(),
            )
            .with_child(
                Text::new("New")
                    .with_font_size(12.5)
                    .with_weight(FontWeight::Medium)
                    .with_color(ink)
                    .finish(),
            )
            .finish(),
    )
    .with_padding(EdgeInsets::new(12.0, 0.0, 12.0, 0.0))
    .finish();
    let left = SplitSegment::new(
        ConstrainedBox::new(create_label).finish(),
        casing,
        hover_fill,
        RADIUS,
        HEIGHT,
    )
    .with_on_click(move || (on_create.borrow_mut())())
    .finish();

    let divider = ConstrainedBox::new(
        Container::new(Rect::new().finish())
            .with_background(Fill::Solid(divider_color))
            .finish(),
    )
    .with_width(1.0)
    .with_height(HEIGHT)
    .finish();

    let arrow = Container::new(
        Icon::new("chevron-down")
            .with_size(11.0)
            .with_color(ink)
            .finish(),
    )
    .with_padding(EdgeInsets::new(9.0, 0.0, 9.0, 0.0))
    .finish();
    let on_menu_create = actions.on_cron_create.clone();
    let menu = PopupMenu::new(
        SplitSegment::new(arrow, casing, hover_fill, RADIUS, HEIGHT).finish(),
        vec![
            PopupMenuItem::new("Blank automation").with_description("Start from scratch"),
            PopupMenuItem::new("From template")
                .disabled()
                .with_description("Templates are not available yet"),
        ],
    )
    .with_open(state.automations_new_menu_open.clone())
    .with_position(PopupMenuPosition::BelowEnd)
    .with_on_select(move |index| {
        if index == 0 {
            (on_menu_create.borrow_mut())();
        }
    })
    .finish();

    Container::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(0.0)
            .with_child(left)
            .with_child(divider)
            .with_child(menu)
            .finish(),
    )
    .with_background(Fill::Solid(casing))
    .with_corner_radius(8.0)
    .with_padding(EdgeInsets::uniform(1.0))
    .finish()
}

/// 682-685: the full content-page Automations surface. It takes the workspace
/// + side-panel area while the sidebar remains visible; leaving it restores
/// the previous pane layout.
pub fn build_automations_page(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    const MIN_WIDTH: f32 = 520.0;
    const MAX_WIDTH: f32 = 920.0;
    const PAGE_PAD: f32 = 24.0;

    let spacing = app.theme.spacing_px(SpacingToken::Md);
    let sm = app.theme.spacing_px(SpacingToken::Sm);
    let split = build_new_split(app, state, actions);
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new("Automation tasks")
                .with_font_size(20.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Spacer::new().finish())
        .with_child(split)
        .finish();

    // 703: Enabled | Paused | Ended | All, selected pill filled.
    let filter = state.automations_filter.clone();
    let selected = filter.get();
    let mut tabs = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0);
    for (index, label) in ["Enabled", "Paused", "Ended", "All"].iter().enumerate() {
        let filter = filter.clone();
        let active = selected == index;
        tabs = tabs.with_child(
            HoverRow::new(
                Text::new(*label)
                    .with_font_size(12.0)
                    .with_theme_color(if active {
                        ColorToken::Text
                    } else {
                        ColorToken::Muted
                    }, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(10.0, 4.0, 10.0, 4.0))
            .with_corner_radius(14.0)
            .with_selected(active)
            .with_on_click(move || filter.set(index))
            .finish(),
        );
    }
    let tabs = Container::new(tabs.finish())
        .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
        .with_corner_radius(16.0)
        .with_padding(EdgeInsets::uniform(2.0))
        .finish();

    let visible: Vec<&CronEntry> = state
        .crons
        .iter()
        .filter(|cron| match selected {
            0 => cron.enabled,
            1 => !cron.enabled && !cron.last_run.to_ascii_lowercase().contains("ended"),
            2 => cron.last_run.to_ascii_lowercase().contains("ended"),
            _ => true,
        })
        .collect();

    let body: Box<dyn Element> = if visible.is_empty() {
        // The reference's plain block: a bold title the size of the page
        // heading over a muted paragraph, left-aligned with the content — no
        // illustration and no second New control inside the empty page.
        let empty = Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(8.0)
            .with_child(
                Text::new("No automations yet")
                    .with_font_size(20.0)
                    .with_weight(FontWeight::Bold)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                ConstrainedBox::new(
                    Text::new(
                        "Run a prompt on a schedule, like a morning summary of yesterday's changes. Runs show up here.",
                    )
                    .with_font_size(14.0)
                    .with_line_height(1.5)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
                )
                .with_max_width(470.0)
                .finish(),
            )
            .finish();
        // The empty block is part of the page content, left-aligned under the
        // tabs, with a small top gap from the filter row.
        Container::new(empty)
            .with_padding(EdgeInsets::new(0.0, 40.0, 0.0, 0.0))
            .finish()
    } else {
        let mut list = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(sm);
        for cron in visible {
            list = list.with_child(build_cron_row(app, cron, actions));
        }
        Scrollable::new(list.finish(), Axis::Vertical).finish()
    };

    let available = (state.window_size.x - state.sidebar_width - PAGE_PAD * 2.0 - 1.0).max(0.0);
    let content_width = available.clamp(MIN_WIDTH, MAX_WIDTH);
    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(spacing)
        .with_child(header)
        .with_child(tabs)
        .with_child(Expanded::new(body).finish())
        .finish();
    let content = ConstrainedBox::new(content)
        .with_width(content_width)
        .with_height((state.window_size.y - PAGE_PAD * 2.0).max(320.0))
        .finish();
    let centered = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::Center)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(content)
        .finish();
    // The Automations view is a rounded content sheet like the workspace: it
    // keeps the shell's trailing/bottom inset and radius, with the page's own
    // background inside.
    let page = Container::new(centered)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .with_padding(EdgeInsets::uniform(PAGE_PAD))
        .with_corner_radius(crate::ui::shell::WORKSPACE_RADIUS)
        .finish();
    Container::new(page)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_padding(EdgeInsets::new(
            0.0,
            0.0,
            crate::ui::shell::WORKSPACE_MARGIN,
            crate::ui::shell::WORKSPACE_MARGIN,
        ))
        .finish()
}
