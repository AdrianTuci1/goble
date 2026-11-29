//! Agent crons drawer: scheduled tasks list + create.

use goble_ui::elements::{
    AppContext, Axis, Border, Button, ButtonVariant, ConstrainedBox, Container, CrossAxisAlignment,
    Divider, EdgeInsets, Element, Expanded, Fill, Flex, HoverRow, Icon, MainAxisAlignment,
    MainAxisSize, Rect, Scrollable,
    Spacer, Switch, Text, TopbarButton,
};
use goble_ui::geometry::vec2f;
use goble_ui::theme::{ColorToken, SpacingToken};

use super::{CronEntry, UiActions, UiSnapshot};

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
    let on_close = actions.on_toggle_automations.clone();
    let close = TopbarButton::new(
        Icon::new("x")
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(28.0)
    .with_on_click(move || (on_close.borrow_mut())())
    .finish();
    let on_create = actions.on_cron_create.clone();
    let create = Button::new(Text::new("New automation").finish())
        .with_variant(ButtonVariant::Primary)
        .with_on_click(move || (on_create.borrow_mut())())
        .finish();
    let title = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(2.0)
        .with_child(
            Text::new("Automations")
                .with_font_size(18.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(
            Text::new("Automate recurring work with an agent.")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    let header = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(title)
        .with_child(Spacer::new().finish())
        .with_child(create)
        .with_child(close)
        .finish();
    let mut list = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(sm);
    if state.crons.is_empty() {
        list = list.with_child(
            Text::new("No automation tasks yet. Create one to run an agent on a schedule.")
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        );
    }
    for cron in state.crons.iter() {
        list = list.with_child(build_cron_row(app, cron, actions));
    }
    let available = (state.window_size.x
        - state.sidebar_width
        - PAGE_PAD * 2.0
        - 1.0)
        .max(0.0);
    let content_width = available.clamp(MIN_WIDTH, MAX_WIDTH);
    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(spacing)
        .with_child(header)
        .with_child(Divider::horizontal().finish())
        .with_child(
            ConstrainedBox::new(Scrollable::new(list.finish(), Axis::Vertical).finish())
                .with_height((state.window_size.y - PAGE_PAD * 2.0 - 96.0).max(240.0))
                .finish(),
        )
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
    // 695-697: max-width centred page; below the min the page scrolls
    // horizontally instead of crushing the cards.
    let page: Box<dyn Element> = centered;
    Container::new(page)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Bg)))
        .with_padding(EdgeInsets::uniform(PAGE_PAD))
        .finish()
}
