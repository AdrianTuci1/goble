//! The individual project settings page: the project's name and folders, its
//! customization token usage, its plugins and its delete action. It is drawn in
//! the settings content column with the settings chrome and a Back control;
//! every control dispatches through the same settings actions as the rest of
//! the sheet.

use goble_ui::color::ColorU;
use goble_ui::elements::settings::{
    SettingsButton, SettingsTextField, SettingsToggle, SETTINGS_PAGE_MAX_WIDTH,
    SETTINGS_PAGE_PADDING,
};
use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, Element, EventContext,
    Expanded, Fill, Flex, HoverRow, Icon, IconButton, LayoutContext, MainAxisAlignment,
    MainAxisSize, PaintContext, Point, SizeConstraint, Spacer, Text,
};
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use crate::ui::settings::state::{
    percent_of, ProjectBreakdown, ProjectPlugin, SettingsAction, SettingsActions, SettingsProject,
    SettingsUiState,
};

use super::environment::{gap, muted_line};

const SECTION_GAP: f32 = 24.0;
const DANGER_RED: ColorU = ColorU::new(0xde, 0x55, 0x55, 0xff);

pub fn render_project_page(
    app: &AppContext,
    project: &SettingsProject,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut children: Vec<Box<dyn Element>> = Vec::new();

    // Back to the settings page behind the project page.
    let back_dispatch = actions.dispatch.clone();
    let back = SettingsButton::new("Back")
        .ghost()
        .with_icon("arrow-left")
        .with_height(28.0)
        .with_on_click(move || (back_dispatch.borrow_mut())(SettingsAction::CloseProject))
        .finish();
    children.push(Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(back)
        .finish());
    children.push(gap(14.0));

    // Header: editable project name with pencil, subtitle.
    let name_dispatch = actions.dispatch.clone();
    let name: Box<dyn Element> = if settings.project_name_editing {
        let change_dispatch = actions.dispatch.clone();
        let focus_dispatch = actions.dispatch.clone();
        let submit_dispatch = actions.dispatch.clone();
        SettingsTextField::new()
            .with_value(settings.project_name_draft.clone())
            .with_placeholder("Project name")
            .with_focused(settings.project_name_focused)
            .with_width(360.0)
            .with_on_change(move |value| {
                (change_dispatch.borrow_mut())(SettingsAction::ProjectRenameDraft(value));
            })
            .with_on_focus_change(move |focused| {
                (focus_dispatch.borrow_mut())(SettingsAction::ProjectRenameFocus(focused));
            })
            .with_on_submit(move || {
                (submit_dispatch.borrow_mut())(SettingsAction::ProjectRenameCommit);
            })
            .finish()
    } else {
        let pencil = IconButton::new(
            Icon::new("pencil")
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(vec2f(28.0, 28.0))
        .with_on_click(move || (name_dispatch.borrow_mut())(SettingsAction::ProjectRenameStart))
        .finish();
        Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Text::new(project.name.clone())
                    .with_font_size(22.0)
                    .with_line_height(1.2)
                    .with_weight(FontWeight::SemiBold)
                    .with_color(app.theme.color(ColorToken::Text))
                    .finish(),
            )
            .with_child(pencil)
            .finish()
    };
    children.push(name);
    children.push(gap(4.0));
    children.push(muted_line(app, "Manage project folders and settings."));
    if let Some((kind, text)) = settings.status.as_ref() {
        if matches!(kind, super::super::state::StatusKind::Error) {
            children.push(gap(6.0));
            children.push(
                Text::new(text.clone())
                    .with_font_size(12.0)
                    .with_color(app.theme.color(ColorToken::Error))
                    .finish(),
            );
        }
    }
    children.push(gap(SECTION_GAP));

    // Folders card.
    children.push(section_heading(app, "Folders"));
    children.push(gap(10.0));
    children.push(full_width(folders_card(app, project, actions)));
    children.push(gap(SECTION_GAP));

    // Customizations card.
    children.push(section_heading(app, "Customizations"));
    children.push(gap(10.0));
    children.push(full_width(customizations_card(
        app, project, settings, actions,
    )));
    children.push(gap(SECTION_GAP));

    // Plugins section with count + chevron and collapsible card.
    children.push(plugins_section(app, project, settings, actions));
    children.push(gap(SECTION_GAP));

    // Danger Zone.
    children.push(section_heading(app, "Danger Zone"));
    children.push(gap(10.0));
    children.push(full_width(danger_card(app, project, actions)));

    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_children(children)
        .finish();
    let padded = Container::new(content)
        .with_padding(goble_ui::elements::EdgeInsets::uniform(SETTINGS_PAGE_PADDING))
        .finish();
    ConstrainedBox::new(padded)
        .with_max_width(SETTINGS_PAGE_MAX_WIDTH)
        .finish()
}

fn section_heading(app: &AppContext, title: &str) -> Box<dyn Element> {
    Text::new(title)
        .with_font_size(16.0)
        .with_line_height(1.2)
        .with_weight(FontWeight::SemiBold)
        .with_color(app.theme.color(ColorToken::Text))
        .finish()
}

fn full_width(child: Box<dyn Element>) -> Box<dyn Element> {
    Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(Expanded::new(child).finish())
        .finish()
}

fn rounded_card(app: &AppContext, body: Box<dyn Element>) -> Box<dyn Element> {
    Container::new(body)
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(14.0)
        .finish()
}

fn folders_card(
    app: &AppContext,
    project: &SettingsProject,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut rows: Vec<Box<dyn Element>> = Vec::new();
    if project.folders.is_empty() {
        rows.push(
            Container::new(muted_line(app, "No folders are attached to this project."))
                .with_padding(goble_ui::elements::EdgeInsets::new(16.0, 13.0, 16.0, 13.0))
                .finish(),
        );
    }
    for folder in &project.folders {
        let dispatch = actions.dispatch.clone();
        let project_id = project.id.clone();
        let path = folder.clone();
        let remove = IconButton::new(
            Icon::new("x")
                .with_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(vec2f(26.0, 26.0))
        .with_on_click(move || {
            (dispatch.borrow_mut())(SettingsAction::ProjectRemoveFolder {
                project: project_id.clone(),
                path: path.clone(),
            });
        })
        .finish();
        let content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(10.0)
            .with_child(
                Icon::new("folder-closed")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Expanded::new(
                    Text::new(folder.clone())
                        .with_font_size(13.0)
                        .with_max_lines(1)
                        .with_color(app.theme.color(ColorToken::Text))
                        .finish(),
                )
                .finish(),
            )
            .with_child(remove)
            .finish();
        rows.push(
            Container::new(content)
                .with_padding(goble_ui::elements::EdgeInsets::new(16.0, 11.0, 12.0, 11.0))
                .finish(),
        );
    }
    // Full-width add row inside the card.
    let add_dispatch = actions.dispatch.clone();
    let add = HoverRow::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(
                Text::new("+ Add Folder")
                    .with_font_size(13.0)
                    .with_weight(FontWeight::Medium)
                    .with_color(app.theme.color(ColorToken::Text))
                    .finish(),
            )
            .finish(),
    )
    .with_padding(goble_ui::elements::EdgeInsets::new(16.0, 11.0, 16.0, 11.0))
    .with_fill_width()
    .with_corner_radius(10.0)
    .with_on_click(move || (add_dispatch.borrow_mut())(SettingsAction::ProjectAddFolder))
    .finish();
    rows.push(add);
    rounded_card(
        app,
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(rows)
            .finish(),
    )
}

fn customizations_card(
    app: &AppContext,
    project: &SettingsProject,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let customizations = &project.customizations;
    let total = customizations.total_tokens();
    let mut children: Vec<Box<dyn Element>> = Vec::new();
    children.push(muted_line(
        app,
        "Context and tools available to every conversation in this project. Token usage is estimated from what the project loads.",
    ));
    children.push(gap(14.0));
    let total_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_child(
            Text::new(format!("{total} tokens"))
                .with_font_size(20.0)
                .with_weight(FontWeight::SemiBold)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            Text::new("Total token usage")
                .with_font_size(12.0)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    children.push(total_row);
    children.push(gap(10.0));
    // One segmented usage bar: each breakdown category is a segment.
    let palette = [
        ColorToken::Accent,
        ColorToken::Focus,
        ColorToken::Success,
        ColorToken::Warning,
    ];
    let segments: Vec<(f32, ColorU)> = customizations
        .breakdowns
        .iter()
        .enumerate()
        .filter(|(_, row)| row.tokens > 0)
        .map(|(index, row)| {
            (
                row.tokens as f32,
                app.theme.color(palette[index % palette.len()]),
            )
        })
        .collect();
    children.push(Box::new(BreakdownBar::new(
        segments,
        app.theme.color(ColorToken::SurfaceRaised),
        8.0,
    )));
    children.push(gap(14.0));

    for breakdown in &customizations.breakdowns {
        children.push(breakdown_block(app, project, breakdown, total, settings, actions));
    }
    if customizations.breakdowns.is_empty() {
        children.push(muted_line(app, "No token usage recorded yet."));
    }
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_children(children)
            .finish(),
    )
    .with_padding(goble_ui::elements::EdgeInsets::uniform(16.0))
    .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(14.0)
    .finish()
}

fn breakdown_block(
    app: &AppContext,
    project: &SettingsProject,
    breakdown: &ProjectBreakdown,
    total: u64,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let key = format!("{}:{}", project.id, breakdown.id);
    let expanded = settings.project_breakdowns_open.contains(&key);
    let mut children: Vec<Box<dyn Element>> = Vec::new();
    let percent = percent_of(breakdown.tokens, total);
    let label = Text::new(format!(
        "{} ({} tokens) {}%",
        breakdown.label, breakdown.tokens, percent
    ))
    .with_font_size(13.0)
    .with_weight(FontWeight::Medium)
    .with_color(app.theme.color(ColorToken::Text))
    .finish();
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(10.0)
        .with_child(label);
    if !breakdown.details.is_empty() {
        let dispatch = actions.dispatch.clone();
        let project_id = project.id.clone();
        let breakdown_id = breakdown.id.clone();
        let count = breakdown.details.len();
        let link_label = if expanded {
            "Hide breakdowns".to_string()
        } else if count == 1 {
            "Show 1 breakdown".to_string()
        } else {
            format!("Show {count} breakdowns")
        };
        let link = HoverRow::new(
            Text::new(link_label)
                .with_font_size(12.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_padding(goble_ui::elements::EdgeInsets::new(6.0, 3.0, 6.0, 3.0))
        .with_corner_radius(6.0)
        .with_on_click(move || {
            (dispatch.borrow_mut())(SettingsAction::ProjectToggleBreakdown {
                project: project_id.clone(),
                breakdown: breakdown_id.clone(),
            });
        })
        .finish();
        row = row.with_child(link);
    }
    children.push(row.finish());
    if expanded {
        for detail in &breakdown.details {
            let detail_pct = percent_of(detail.tokens, total);
            children.push(
                Container::new(
                    Flex::row()
                        .with_main_axis_size(MainAxisSize::Max)
                        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
                        .with_child(
                            Text::new(format!("  {}", detail.name))
                                .with_font_size(12.0)
                                .with_color(app.theme.color(ColorToken::Muted))
                                .finish(),
                        )
                        .with_child(
                            Text::new(format!("{} tokens · {}%", detail.tokens, detail_pct))
                                .with_font_size(12.0)
                                .with_color(app.theme.color(ColorToken::Muted))
                                .finish(),
                        )
                        .finish(),
                )
                .with_padding(goble_ui::elements::EdgeInsets::new(0.0, 4.0, 0.0, 0.0))
                .finish(),
            );
        }
    }
    let block = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(2.0)
        .with_children(children)
        .finish();
    Container::new(block)
        .with_padding(goble_ui::elements::EdgeInsets::new(0.0, 5.0, 0.0, 5.0))
        .finish()
}

fn plugins_section(
    app: &AppContext,
    project: &SettingsProject,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let collapsed = settings.project_plugins_collapsed.contains(&project.id);
    let dispatch = actions.dispatch.clone();
    let project_id = project.id.clone();
    let chevron = if collapsed {
        "chevron-right"
    } else {
        "chevron-down"
    };
    let count = project.plugins.len();
    let header_content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(section_heading(app, "Plugins"))
        .with_child(
            Container::new(
                Text::new(count.to_string())
                    .with_font_size(11.0)
                    .with_weight(FontWeight::Medium)
                    .with_color(app.theme.color(ColorToken::Muted))
                    .finish(),
            )
            .with_padding(goble_ui::elements::EdgeInsets::new(7.0, 2.0, 7.0, 2.0))
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_corner_radius(10.0)
            .finish(),
        )
        .with_child(Spacer::new().finish())
        .with_child(
            Icon::new(chevron)
                .with_size(14.0)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    let header = HoverRow::new(header_content)
        .with_padding(goble_ui::elements::EdgeInsets::new(0.0, 2.0, 0.0, 2.0))
        .with_corner_radius(8.0)
        .with_fill_width()
        .with_on_click(move || {
            (dispatch.borrow_mut())(SettingsAction::ProjectTogglePlugins(project_id.clone()));
        })
        .finish();
    if collapsed {
        return header;
    }
    let mut rows: Vec<Box<dyn Element>> = Vec::new();
    if project.plugins.is_empty() {
        rows.push(
            Container::new(muted_line(app, "No plugins are attached to this project."))
                .with_padding(goble_ui::elements::EdgeInsets::new(16.0, 13.0, 16.0, 13.0))
                .finish(),
        );
    }
    for plugin in &project.plugins {
        rows.push(plugin_row(app, project, plugin, actions));
    }
    Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(header)
        .with_child(gap(10.0))
        .with_child(full_width(rounded_card(
            app,
            Flex::column()
                .with_main_axis_size(MainAxisSize::Min)
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_children(rows)
                .finish(),
        )))
        .finish()
}

fn plugin_row(
    app: &AppContext,
    project: &SettingsProject,
    plugin: &ProjectPlugin,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let mut title_row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(
            Text::new(plugin.name.clone())
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        );
    if plugin.global {
        title_row = title_row.with_child(
            Container::new(
                Text::new("Global")
                    .with_font_size(10.0)
                    .with_weight(FontWeight::Medium)
                    .with_color(app.theme.color(ColorToken::Muted))
                    .finish(),
            )
            .with_padding(goble_ui::elements::EdgeInsets::new(6.0, 1.0, 6.0, 1.0))
            .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .with_corner_radius(6.0)
            .finish(),
        );
    }
    let labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(4.0)
        .with_child(title_row.finish())
        .with_child(
            Text::new(plugin.description.clone())
                .with_font_size(12.0)
                .with_line_height(1.35)
                .with_max_lines(2)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();

    let copy_dispatch = actions.dispatch.clone();
    let project_id = project.id.clone();
    let plugin_id = plugin.id.clone();
    let copy = IconButton::new(
        Icon::new("copy")
            .with_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(vec2f(26.0, 26.0))
    .with_on_click(move || {
        (copy_dispatch.borrow_mut())(SettingsAction::ProjectPluginCopy {
            project: project_id.clone(),
            plugin: plugin_id.clone(),
        });
    })
    .finish();
    let delete_dispatch = actions.dispatch.clone();
    let project_id = project.id.clone();
    let plugin_id = plugin.id.clone();
    let delete = IconButton::new(
        Icon::new("trash-02")
            .with_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(vec2f(26.0, 26.0))
    .with_on_click(move || {
        (delete_dispatch.borrow_mut())(SettingsAction::ProjectPluginDelete {
            project: project_id.clone(),
            plugin: plugin_id.clone(),
        });
    })
    .finish();
    let toggle_dispatch = actions.dispatch.clone();
    let project_id = project.id.clone();
    let plugin_id = plugin.id.clone();
    let toggle = SettingsToggle::new(plugin.enabled)
        .with_on_change(move || {
            (toggle_dispatch.borrow_mut())(SettingsAction::ProjectPluginToggle {
                project: project_id.clone(),
                plugin: plugin_id.clone(),
            });
        })
        .finish();
    let actions_row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(4.0)
        .with_child(copy)
        .with_child(delete)
        .with_child(toggle)
        .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(14.0)
        .with_child(Expanded::new(labels).finish())
        .with_child(actions_row)
        .finish();
    Container::new(row)
        .with_padding(goble_ui::elements::EdgeInsets::new(16.0, 12.0, 12.0, 12.0))
        .finish()
}

fn danger_card(
    app: &AppContext,
    project: &SettingsProject,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let dispatch = actions.dispatch.clone();
    let project_id = project.id.clone();
    let button = SettingsButton::new("Delete Project")
        .primary()
        .with_height(32.0)
        .with_fill(DANGER_RED)
        .with_ink(ColorU::new(0xff, 0xff, 0xff, 0xff))
        .with_on_click(move || {
            (dispatch.borrow_mut())(SettingsAction::ProjectDelete(project_id.clone()));
        })
        .finish();
    let labels = Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Start)
        .with_spacing(4.0)
        .with_child(
            Text::new("Delete project")
                .with_font_size(14.0)
                .with_weight(FontWeight::Medium)
                .with_color(app.theme.color(ColorToken::Text))
                .finish(),
        )
        .with_child(
            Text::new("Deletes the project entry and its threads. Files on disk are not touched.")
                .with_font_size(12.0)
                .with_line_height(1.35)
                .with_color(app.theme.color(ColorToken::Muted))
                .finish(),
        )
        .finish();
    let row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(16.0)
        .with_child(Expanded::new(labels).finish())
        .with_child(button)
        .finish();
    Container::new(row)
        .with_padding(goble_ui::elements::EdgeInsets::new(16.0, 13.0, 16.0, 13.0))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(14.0)
        .finish()
}

/// A rounded horizontal token-usage bar split into category segments.
struct BreakdownBar {
    segments: Vec<(f32, ColorU)>,
    track: ColorU,
    height: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl BreakdownBar {
    fn new(segments: Vec<(f32, ColorU)>, track: ColorU, height: f32) -> Self {
        Self {
            segments,
            track,
            height,
            size: None,
            origin: None,
        }
    }
}

impl Element for BreakdownBar {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let width = if constraint.max.x.is_finite() {
            constraint.max.x
        } else {
            0.0
        };
        let size = vec2f(width, self.height);
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let size = self.size.unwrap_or(Vector2F::zero());
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let Some(renderer) = ctx.renderer.as_mut() else {
            return;
        };
        let radius = self.height / 2.0;
        renderer.fill_rounded_rect(
            rectf(origin.x, origin.y, size.x, size.y),
            self.track,
            radius,
        );
        let total: f32 = self.segments.iter().map(|(weight, _)| *weight).sum();
        if total <= 0.0 {
            return;
        }
        let gap = if self.segments.len() > 1 { 2.0 } else { 0.0 };
        let available = (size.x - gap * (self.segments.len().saturating_sub(1)) as f32).max(0.0);
        let mut x = origin.x;
        for (weight, color) in &self.segments {
            let width = (available * (*weight / total)).max(0.0);
            if width > 0.0 {
                let seg_radius = radius.min(width / 2.0);
                renderer.fill_rounded_rect(rectf(x, origin.y, width, size.y), *color, seg_radius);
            }
            x += width + gap;
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }

    fn dispatch_event(
        &mut self,
        _event: &goble_ui::event::DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }
}
