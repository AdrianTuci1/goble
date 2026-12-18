//! The Settings overlay: the floating sheet the sidebar's Settings row opens.
//!
//! Wide windows get the T3 sheet — a scrim, a centred panel with its own rail
//! and the file-backed page content. A narrow window drops the rail and puts a
//! hamburger over the same pages, so the sheet can take the whole space without
//! losing navigation. Every row still renders from the same `PageModel` and
//! dispatches through the same `SettingsActions` as the former pane, so the
//! file writes, revision fences and side sheets are unchanged.

use std::cell::RefCell;
use std::rc::Rc;

use goble_ui::color::ColorU;
use goble_ui::elements::settings::{
    SettingsNav, SettingsNavGroup, SettingsNavItem, SETTINGS_NAV_LABEL_SIZE, SETTINGS_NAV_ROW_GAP,
    SETTINGS_NAV_ROW_HEIGHT, SETTINGS_NAV_ROW_INSET, SETTINGS_NAV_ROW_RADIUS,
    SETTINGS_RAIL_PADDING, SETTINGS_RAIL_WIDTH, SETTINGS_SHEET_WIDTH,
};
use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, Dialog, Divider, EdgeInsets,
    Element, Empty, EventContext, Expanded, Fill, Flex, HoverRow, Icon, KeyHandler, LayoutContext,
    MainAxisAlignment, MainAxisSize, PaintContext, Point, PopupMenu, PopupMenuItem,
    PopupMenuPosition, Scrollable, SizeConstraint, Spacer, Stack, Text, Tooltip, TooltipPosition,
    TopbarButton,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::ColorToken;

use crate::ui::{SettingsCategory, UiActions, UiSnapshot};

use super::state::{InterfaceLayout, SettingsAction, SettingsActions, SettingsUiState};
use super::{pages, render};

/// The widest the floating sheet grows, and the margin it keeps from the window
/// when it can float.
const OVERLAY_MAX_WIDTH: f32 = 1060.0;
const OVERLAY_MARGIN: f32 = 96.0;
/// Below this window width the rail gives way to the hamburger.
const OVERLAY_NARROW: f32 = 740.0;
/// The Add/Edit model modal: narrow enough to read as a card over the Settings
/// sheet, with a lower height cap so the sheet still shows around it.
const MODEL_DIALOG_WIDTH: f32 = 720.0;
const MODEL_DIALOG_HEIGHT_FRACTION: f32 = 0.68;
const MODEL_DIALOG_MARGIN: f32 = 32.0;
/// The settings rail column: the nav element's own 200px width, so the one
/// grey column and its hairline edge line up exactly.
const RAIL_WIDTH: f32 = 200.0;
/// A small breathing gap between the last rail menu row (About) and the
/// Projects section: distinct from the 2px menu-row gap without becoming a
/// full section break.
pub(super) const PROJECTS_SECTION_GAP: f32 = 12.0;

/// Build the Environment add/edit modal. It is a real dialog over the window
/// (scrim + centred rounded card), not the settings side sheet, and it is
/// inert when the settings sheet or the modal is closed.
pub fn build_environment_dialog(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let panel = if state.settings_overlay_open {
        pages::environment::render_modal(app, &state.settings, &actions.settings)
    } else {
        None
    };
    let Some(panel) = panel else {
        return Dialog::new(goble_ui::elements::Empty::new().finish())
            .with_open(false)
            .finish();
    };
    let dispatch = actions.settings.dispatch.clone();
    Dialog::new(panel)
        .with_open(true)
        .with_width(530.0)
        .with_close_on_escape(true)
        .with_on_close(move || (dispatch.borrow_mut())(SettingsAction::EnvCloseModal))
        .finish()
}

/// Build the Conversations Add/Edit host modal. It is the same centred app
/// overlay the Add model form uses (scrim + rounded card + Cancel/Add), never
/// the right-side form, and it sits above the Settings sheet.
pub fn build_host_dialog(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let panel = if state.settings_overlay_open {
        match state.settings.form.as_ref() {
            Some(super::SettingsForm::Host(_)) => Some(pages::hosts::render_host_modal(
                app,
                &state.settings,
                &actions.settings,
            )),
            _ => None,
        }
    } else {
        None
    };
    let Some(panel) = panel else {
        return Dialog::new(goble_ui::elements::Empty::new().finish())
            .with_open(false)
            .finish();
    };
    let focus_dispatch = actions.settings.dispatch.clone();
    let panel = KeyHandler::new(panel, move |key, modifiers| {
        if key != "Tab" {
            return false;
        }
        (focus_dispatch.borrow_mut())(SettingsAction::HostFocusStep {
            backwards: modifiers.shift,
        });
        true
    })
    .finish();
    let dispatch = actions.settings.dispatch.clone();
    let window_width = if state.window_size.x > 0.0 {
        state.window_size.x
    } else {
        1280.0
    };
    let width = (window_width - MODEL_DIALOG_MARGIN * 2.0)
        .max(320.0)
        .min(560.0);
    Dialog::new(panel)
        .with_open(true)
        .with_width(width)
        .with_height_fraction(0.74)
        .with_top_inset(crate::ui::chrome::CHROME_HEIGHT)
        .with_close_on_escape(true)
        .with_on_close(move || (dispatch.borrow_mut())(SettingsAction::RequestCloseHost))
        .finish()
}

/// Build the agent-CLI configuration overlay: the same centred modal pattern
/// as Add model/host (scrim, rounded sheet, outside-click/Esc, focus trap,
/// Cancel/Save) over the settings sheet, returning to the same list.
pub fn build_harness_dialog(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let panel = if state.settings_overlay_open {
        match state.settings.form.as_ref() {
            Some(super::SettingsForm::Harness(_)) => Some(pages::render_harness_modal(
                app,
                &state.settings,
                &actions.settings,
            )),
            _ => None,
        }
    } else {
        None
    };
    let Some(panel) = panel else {
        return Dialog::new(goble_ui::elements::Empty::new().finish())
            .with_open(false)
            .finish();
    };
    let focus_dispatch = actions.settings.dispatch.clone();
    let panel = KeyHandler::new(panel, move |key, modifiers| {
        if key != "Tab" {
            return false;
        }
        (focus_dispatch.borrow_mut())(SettingsAction::HarnessFocusStep {
            backwards: modifiers.shift,
        });
        true
    })
    .finish();
    let dispatch = actions.settings.dispatch.clone();
    let window_width = if state.window_size.x > 0.0 {
        state.window_size.x
    } else {
        1280.0
    };
    let width = (window_width - MODEL_DIALOG_MARGIN * 2.0)
        .max(320.0)
        .min(560.0);
    Dialog::new(panel)
        .with_open(true)
        .with_width(width)
        .with_height_fraction(0.74)
        .with_top_inset(crate::ui::chrome::CHROME_HEIGHT)
        .with_close_on_escape(true)
        .with_on_close(move || (dispatch.borrow_mut())(SettingsAction::RequestCloseHarness))
        .finish()
}

/// Build the settings overlay. A closed overlay is a zero-size inert dialog.
/// Build the Models add/edit modal. It is the standard centred app overlay
/// (scrim + rounded sheet + Cancel/Add) over the settings sheet, never a
/// right-side form. Escape and a backdrop press request a close; a dirty form
/// asks before discarding.
pub fn build_model_dialog(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    let panel = if state.settings_overlay_open {
        match state.settings.form.as_ref() {
            Some(super::SettingsForm::Model(_)) => Some(pages::render_model_modal(
                app,
                &state.settings,
                &actions.settings,
            )),
            _ => None,
        }
    } else {
        None
    };
    let Some(panel) = panel else {
        return Dialog::new(goble_ui::elements::Empty::new().finish())
            .with_open(false)
            .finish();
    };
    // Tab is the overlay's own focus cycle: it walks the form's text fields and
    // wraps, so the keyboard cannot leave the modal for the sheet behind it.
    // The action reads the live state, so repeated presses work even when no
    // frame is drawn between them.
    let focus_dispatch = actions.settings.dispatch.clone();
    let panel = KeyHandler::new(panel, move |key, modifiers| {
        if key != "Tab" {
            return false;
        }
        (focus_dispatch.borrow_mut())(SettingsAction::ModelFocusStep {
            backwards: modifiers.shift,
        });
        true
    })
    .finish();
    let dispatch = actions.settings.dispatch.clone();
    // The first frame has no measured window yet; use a sensible default and
    // let the next frames clamp the card inside the real window.
    let window_width = if state.window_size.x > 0.0 {
        state.window_size.x
    } else {
        1280.0
    };
    let width = (window_width - MODEL_DIALOG_MARGIN * 2.0)
        .max(320.0)
        .min(MODEL_DIALOG_WIDTH);
    Dialog::new(panel)
        .with_open(true)
        .with_width(width)
        .with_height_fraction(MODEL_DIALOG_HEIGHT_FRACTION)
        .with_top_inset(crate::ui::chrome::CHROME_HEIGHT)
        .with_close_on_escape(true)
        .with_on_close(move || (dispatch.borrow_mut())(SettingsAction::RequestCloseModel))
        .finish()
}

pub fn build_settings_overlay(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    if !state.settings_overlay_open {
        return Dialog::new(goble_ui::elements::Empty::new().finish())
            .with_open(false)
            .finish();
    }
    // The first frame has no measured window yet; draw the wide sheet then,
    // and let the measured narrow width switch to the full-bleed variant.
    let width = state.window_size.x;
    let narrow = !state.settings_overlay_wide;
    let width = if width > 0.0 {
        width
    } else {
        OVERLAY_MAX_WIDTH
    };
    let on_close = actions.on_close_settings_overlay.clone();
    let close: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || (on_close.borrow_mut())()));
    let content = overlay_content(app, state, actions, narrow, close);
    let dialog = Dialog::new(content).with_open(true).with_width(if narrow {
        (width - 16.0).max(320.0)
    } else {
        (width - OVERLAY_MARGIN).min(OVERLAY_MAX_WIDTH)
    });
    // Keep the general topbar visible and interactive above the sheet.
    let dialog = dialog.with_top_inset(crate::ui::chrome::CHROME_HEIGHT);
    if narrow {
        dialog.with_inset(8.0).finish()
    } else {
        dialog.finish()
    }
}

fn overlay_content(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    narrow: bool,
    close: Rc<RefCell<dyn FnMut()>>,
) -> Box<dyn Element> {
    let settings = &state.settings;
    let page = settings.page;
    let model = pages::page_model(page, settings);
    // L: the Interface Layout tiles take the page's full width: two long
    // cards with an 8 pt gap when wide, one full-width pair stacked narrow.
    let window_width = if state.window_size.x > 0.0 {
        state.window_size.x
    } else {
        OVERLAY_MAX_WIDTH
    };
    let sheet_width = if narrow {
        (window_width - 16.0).max(320.0)
    } else {
        (window_width - OVERLAY_MARGIN).min(OVERLAY_MAX_WIDTH)
    };
    let rail_width = if narrow { 0.0 } else { RAIL_WIDTH };
    // An open form (the Browser subagent's rules editor, a model/connector
    // sheet) floats over the page's trailing edge. It must not squeeze the
    // page: the reference page keeps its full width behind the editor, and the
    // floating close x moves left of the sheet so neither control overlaps.
    let form_section = super::pages::side_sheet_section(settings);
    let form_width = if form_section.is_some() {
        SETTINGS_SHEET_WIDTH
    } else {
        0.0
    };
    let page_width = (sheet_width - rail_width).max(0.0);
    let available = (sheet_width - rail_width - 48.0).max(220.0);
    // The page's own title ("General", "Appearance", …) is primary ink inside
    // the page; "Settings" is only the rail's heading above the grey column.
    let open_project = settings
        .open_project
        .as_ref()
        .and_then(|id| settings.projects.iter().find(|project| &project.id == id));
    let lead = if page == SettingsCategory::General && open_project.is_none() {
        Some(layout_cards(
            app,
            narrow,
            available,
            settings,
            &actions.settings,
        ))
    } else {
        None
    };
    let body = if let Some(project) = open_project {
        pages::project::render_project_page(app, project, settings, &actions.settings)
    } else if page == SettingsCategory::About {
        render::render_page_content_with(app, &model, settings, &actions.settings, None, None, None)
    } else {
        render::render_page_content_with(
            app,
            &model,
            settings,
            &actions.settings,
            Some(page.label()),
            // The Appearance reference has no subtitle: the title and the two
            // cards carry the page.
            (page != crate::ui::SettingsCategory::Appearance).then_some(page.description()),
            lead,
        )
    };
    // K: no topbar and no reserved close row inside the settings content. The
    // page starts directly on its title; the only close affordance is a 28pt
    // circular-hover x that floats over the sheet's top-right corner, outside
    // the scroll viewport, so scrolling never carries it away and no bar or
    // blank row is reserved for it.
    let close_button = TopbarButton::new(
        Icon::new("x")
            .with_size(14.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(28.0)
    .with_corner_radius(14.0)
    .with_on_click(move || (close.borrow_mut())())
    .finish();
    let scroll = Scrollable::new(body, goble_ui::elements::Axis::Vertical)
        .with_state(settings.scroll.clone())
        .finish();
    let mut page_stack = Stack::new().with_children(vec![scroll]);
    // The Appearance popover rides above the scroll viewport (outside its
    // clip), so a palette anchored to a row is never cut by the page edge.
    if let Some(palette) =
        render::color_palette::appearance_menu_layer(app, settings, &actions.settings)
    {
        page_stack = page_stack.with_overlay(palette, vec2f(0.0, 0.0));
    }
    // W: a narrow sheet keeps page navigation in one floating hamburger menu
    // (the rail is hidden). It is not a header bar; the pages come from the
    // same rail entries as the wide rail and dispatch the same Navigate action.
    if narrow {
        let entries = rail_entries();
        let items: Vec<PopupMenuItem> = entries
            .iter()
            .map(|(label, _)| PopupMenuItem::new(*label))
            .collect();
        let pages: Vec<SettingsCategory> = entries.iter().map(|(_, page)| *page).collect();
        let open = state.settings_overlay_hamburger.clone();
        let dispatch = actions.settings.dispatch.clone();
        let close_menu = state.settings_overlay_hamburger.clone();
        let trigger = TopbarButton::new(
            Icon::new("menu-01")
                .with_size(14.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_size(28.0)
        .with_corner_radius(14.0)
        .with_on_click({
            let open = state.settings_overlay_hamburger.clone();
            move || {
                let next = !*open.borrow();
                *open.borrow_mut() = next;
            }
        })
        .finish();
        let menu = PopupMenu::new(trigger, items)
            .with_open(open)
            .with_position(PopupMenuPosition::Below)
            .with_on_select(move |index| {
                if let Some(page) = pages.get(index).copied() {
                    (dispatch.borrow_mut())(SettingsAction::Navigate(page));
                }
                *close_menu.borrow_mut() = false;
            })
            .finish();
        page_stack = page_stack.with_overlay(menu, vec2f(10.0, 8.0));
    }
    let page_column = page_stack
        .with_overlay(
            close_button,
            vec2f((page_width - form_width - 44.0).max(8.0), 8.0),
        )
        .finish();

    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch);
    if !narrow {
        row = row.with_child(overlay_rail(app, state, actions));
    }
    row = row.with_child(Expanded::new(page_column).finish());
    let row: Box<dyn Element> = if narrow {
        row.finish()
    } else {
        ConstrainedBox::new(row.finish())
            .with_height((state.window_size.y * 0.82).max(480.0))
            .finish()
    };
    // The settings side sheet was previously only mounted by the old pane
    // builder; the overlay owns the surface now, so a form opened from this
    // page (including Browser → Edit) must appear here too. It floats over the
    // page's trailing edge instead of narrowing the whole page.
    let content: Box<dyn Element> = if let Some(section) = form_section {
        let sheet = render::render_side_sheet(app, &section, settings, &actions.settings);
        Stack::new()
            .with_children(vec![row])
            .with_overlay(
                sheet,
                vec2f((sheet_width - SETTINGS_SHEET_WIDTH).max(0.0), 0.0),
            )
            .finish()
    } else {
        row
    };
    Container::new(content)
        .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
        .with_border(
            goble_ui::elements::Border::all(1.0)
                .with_border_color(app.theme.color(ColorToken::Border)),
        )
        .with_corner_radius(16.0)
        .finish()
}

fn overlay_rail(app: &AppContext, state: &UiSnapshot, actions: &UiActions) -> Box<dyn Element> {
    let settings = &state.settings;
    let nav = photo_nav(app, settings, actions);
    let projects = projects_rail_section(app, settings, &actions.settings);
    let feedback = actions.on_open_url.clone();
    let feedback = goble_ui::elements::HoverRow::new(
        Text::new("Give Feedback")
            .with_font_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_padding(EdgeInsets::new(8.0, 6.0, 8.0, 6.0))
    .with_corner_radius(8.0)
    .with_on_click(move || {
        (feedback.borrow_mut())("https://github.com/AdrianTuci1/goble/issues".to_string())
    })
    .finish();
    // L/CZ: the "Settings" heading and exactly ONE full-height grey rail under
    // it. The nav contributes no fill of its own, so the single grey column is
    // the only background; its hairline edge outlines the rail against the page.
    rail_frame_with_projects(app, nav, projects, feedback)
}

/// The settings rail's Projects section: a heading styled like the rail's
/// "Settings" heading and one clickable row per added project/folder. The old
/// standalone Projects page is gone; clicking a row opens its project page in
/// the content column.
///
/// The section follows the settings rows directly: its heading carries only the
/// rail's between-row gap above it (the nav ends at its last row's bottom), and
/// each project row reuses the nav row's width, inset, height, type and
/// hover/selected treatment so Projects reads as part of the same list rather
/// than a separate block.
fn projects_rail_section(
    app: &AppContext,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let heading = Container::new(
        Text::new("Projects")
            .with_font_size(12.0)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_padding(EdgeInsets::new(14.0, PROJECTS_SECTION_GAP, 12.0, 6.0))
    .finish();
    let row_width = SETTINGS_RAIL_WIDTH - SETTINGS_RAIL_PADDING * 2.0;
    let mut list = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(SETTINGS_NAV_ROW_GAP);
    if settings.projects.is_empty() {
        list = list.with_child(
            Container::new(
                Text::new("No projects yet")
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_padding(EdgeInsets::new(6.0, 4.0, 6.0, 6.0))
            .finish(),
        );
    }
    for project in &settings.projects {
        let selected = settings.open_project.as_deref() == Some(project.id.as_str());
        let dispatch = actions.dispatch.clone();
        let id = project.id.clone();
        let label = Text::new(project.name.clone())
            .with_font_size(SETTINGS_NAV_LABEL_SIZE)
            .with_line_height(1.4)
            .with_weight(if selected {
                FontWeight::Medium
            } else {
                FontWeight::Regular
            })
            .with_max_lines(1)
            .with_color(app.theme.color(ColorToken::Text))
            .finish();
        let icon_size = (SETTINGS_NAV_ROW_HEIGHT - SETTINGS_NAV_ROW_INSET * 2.0).max(0.0);
        let content = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(8.0)
            .with_child(
                Icon::new("folder-closed")
                    .with_size(icon_size)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(Expanded::new(label).finish())
            .finish();
        let row = HoverRow::new(content)
            .with_selected(selected)
            .with_hover_token(ColorToken::Hover)
            .with_padding(EdgeInsets::new(
                6.0,
                SETTINGS_NAV_ROW_INSET,
                6.0,
                SETTINGS_NAV_ROW_INSET,
            ))
            .with_corner_radius(SETTINGS_NAV_ROW_RADIUS)
            .with_fill_width()
            .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::OpenProject(id.clone())))
            .finish();
        let row = ConstrainedBox::new(row)
            .with_width(row_width)
            .with_height(SETTINGS_NAV_ROW_HEIGHT)
            .finish();
        list = list.with_child(row);
    }
    let list = Container::new(
        ConstrainedBox::new(list.finish())
            .with_max_height(210.0)
            .finish(),
    )
    .with_padding(EdgeInsets::new(
        SETTINGS_RAIL_PADDING,
        0.0,
        SETTINGS_RAIL_PADDING,
        0.0,
    ))
    .finish();
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(heading)
        .with_child(list)
        .finish()
}

/// The rail's one surface: the muted "Settings" heading *inside* the single
/// full-height grey column, above the caller's nav and the feedback action, with
/// one hairline rule down the column's trailing edge. Kept separate so a test
/// can hold it to exactly one grey fill and one full-height edge without
/// building the whole overlay.
/// Paints a surface whose left corners are rounded and whose right edge stays
/// square. `Container` has one radius for all four corners; the settings rail
/// needs the sheet's radius on the outside only.
struct LeftRoundedFill {
    child: Box<dyn Element>,
    fill: goble_ui::ColorU,
    radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl LeftRoundedFill {
    fn new(child: Box<dyn Element>, fill: goble_ui::ColorU, radius: f32) -> Self {
        Self {
            child,
            fill,
            radius,
            size: None,
            origin: None,
        }
    }
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for LeftRoundedFill {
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
        let size = self.size.unwrap_or(Vector2F::zero());
        let fill = self.fill;
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(
                rectf(origin.x, origin.y, size.x, size.y),
                fill,
                self.radius,
            );
            // Cancel the right-hand rounding with a square strip.
            renderer.fill_rect(
                rectf(
                    origin.x + size.x - self.radius,
                    origin.y,
                    self.radius,
                    size.y,
                ),
                fill,
            );
        }
        self.child.paint(origin, ctx, app);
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
        self.child.dispatch_event(event, ctx, app)
    }
}

fn rail_frame(
    app: &AppContext,
    nav: Box<dyn Element>,
    feedback: Box<dyn Element>,
) -> Box<dyn Element> {
    let projects = Empty::new().with_size(vec2f(0.0, 0.0)).finish();
    rail_frame_with_projects(app, nav, projects, feedback)
}

fn rail_frame_with_projects(
    app: &AppContext,
    nav: Box<dyn Element>,
    projects: Box<dyn Element>,
    feedback: Box<dyn Element>,
) -> Box<dyn Element> {
    // 1033: the heading is part of the rail column, not a separate line on the
    // sheet. It shares the grey fill with the nav, so the rail reads as one
    // column from its first pixel to the window's bottom.
    let title = Container::new(
        Text::new("Settings")
            .with_font_size(12.0)
            .with_weight(FontWeight::Medium)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_padding(EdgeInsets::new(14.0, 14.0, 12.0, 6.0))
    .finish();
    let grey = Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(title)
            // The nav takes only its rows' height (a loose bound), so Projects
            // sits immediately below About. The flexible spacer keeps the
            // feedback action pinned to the bottom of the rail.
            .with_child(nav)
            .with_child(projects)
            .with_child(Expanded::new(Empty::new().finish()).finish())
            .with_child(
                Container::new(feedback)
                    .with_padding(EdgeInsets::new(0.0, 6.0, 0.0, 0.0))
                    .finish(),
            )
            .finish(),
    )
    .finish();
    // The rail is the sheet's left column: round only its OUTER (left) corners;
    // the trailing edge stays square against the page.
    let rail_fill = app
        .theme
        .secondary
        .unwrap_or_else(|| app.theme.color(ColorToken::SurfaceRaised));
    let grey = LeftRoundedFill::new(grey, rail_fill, 16.0).finish();
    // The nav only paints rows; the rail owns one edge for the whole column,
    // including the heading band above the first row. The divider is an overlay
    // so it does not consume column width.
    let grey = Stack::new()
        .with_children(vec![grey])
        .with_overlay(Divider::vertical().finish(), vec2f(RAIL_WIDTH - 1.0, 0.0))
        .finish();
    ConstrainedBox::new(grey).with_width(RAIL_WIDTH).finish()
}

/// The rail labels and order from the reference photos, mapped onto the real
/// pages this build owns. Environment sits directly above Models; About is the
/// last row. Updates and Advanced stay reachable through a deep link (a saved
/// layout or the page's own action), but they are no longer rail entries.
fn rail_entries() -> Vec<(&'static str, SettingsCategory)> {
    vec![
        ("General", SettingsCategory::General),
        ("Application", SettingsCategory::Agent),
        ("Appearance", SettingsCategory::Appearance),
        ("Shortcuts", SettingsCategory::Shortcuts),
        ("Notifications", SettingsCategory::Updates),
        ("Environment", SettingsCategory::Secrets),
        ("Models", SettingsCategory::Providers),
        ("Integrations", SettingsCategory::Integrations),
        ("Browser", SettingsCategory::Connectors),
        ("About", SettingsCategory::About),
    ]
}

/// The flattened rail row the page's name should select. A page the rail does
/// not list (the legacy Updates/Advanced deep links) falls back to the first
/// row so the rail never points past its own list.
fn rail_selected(entries: &[(&'static str, SettingsCategory)], page: SettingsCategory) -> usize {
    entries
        .iter()
        .position(|(_, candidate)| *candidate == page)
        .unwrap_or(0)
}

fn photo_nav(
    app: &AppContext,
    settings: &super::SettingsUiState,
    actions: &UiActions,
) -> Box<dyn Element> {
    let _ = app;
    photo_nav_with(settings, actions.settings.dispatch.clone())
}

fn photo_nav_with(
    settings: &super::SettingsUiState,
    dispatch: Rc<RefCell<dyn FnMut(SettingsAction)>>,
) -> Box<dyn Element> {
    let entries = rail_entries();
    let selected = rail_selected(&entries, settings.page);
    let items: Vec<SettingsNavItem> = entries
        .iter()
        .map(|(label, _)| SettingsNavItem::new(*label))
        .collect();
    let pages: Vec<SettingsCategory> = entries.iter().map(|(_, page)| *page).collect();
    let nav = SettingsNav::new(vec![SettingsNavGroup::new("").with_items(items)])
        .without_surface()
        // The overlay's rail frame owns the one full-height edge, including the
        // "Settings" heading band above the nav.
        .without_edge()
        .without_search();
    // An open project is the selected sidebar item, so the normal page rows
    // drop their selected band and weight until a menu row is chosen again.
    let nav = if settings.open_project.is_some() {
        nav.without_selected()
    } else {
        nav.with_selected(selected)
    };
    let nav = nav
        .with_on_select(move |selected| {
            if let Some(page) = pages.get(selected).copied() {
                (dispatch.borrow_mut())(SettingsAction::Navigate(page));
            }
        })
        .finish();
    ConstrainedBox::new(nav).with_width(RAIL_WIDTH).finish()
}

/// The photo's two Interface Layout tiles: equal 1 pt cards, radius 12, with
/// the selected one carrying the reference's blue-tinted fill and blue border.
/// A click stores the choice in `[app] interface_layout`; an absent key keeps
/// the product default (Software Engineering).
const INTERFACE_CARD_GAP: f32 = 8.0;
const INTERFACE_CARD_PADDING: f32 = 16.0;
const INTERFACE_CARD_RADIUS: f32 = 12.0;
/// The reference's card accent, held independent of the neutral theme accent
/// so the selected card reads blue in both colour schemes and every preset.
const INTERFACE_CARD_BLUE: ColorU = ColorU::new(0x2f, 0x6b, 0xf6, 0xff);

/// The selected card's blue-tinted interior: the reference's 10% blue over
/// the page's own background, opaque so it reads the same over the sheet.
fn interface_card_selected_fill(app: &AppContext) -> ColorU {
    INTERFACE_CARD_BLUE.mix(&app.theme.color(ColorToken::ContentBg), 0.90)
}

/// The selected card's 1 px blue border, muted toward the page so it frames
/// the tint instead of glowing over it.
fn interface_card_selected_border(app: &AppContext) -> ColorU {
    INTERFACE_CARD_BLUE.mix(&app.theme.color(ColorToken::ContentBg), 0.62)
}

/// One Interface Layout tile: leading outline icon, bold 16 title and a muted
/// 13 description that holds two lines. The selected card is the one whose
/// layout the state holds.
fn interface_card(
    app: &AppContext,
    selected: bool,
    layout: InterfaceLayout,
    icon: &'static str,
    title: &'static str,
    description: &'static str,
    width: f32,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let content = Flex::column()
        .with_main_axis_size(MainAxisSize::Min)
        // Stretch so the description is measured against the card's inner
        // width; with a loose cross axis it would measure one long line and
        // push the card past its equal half of the row.
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(
            Icon::new(icon)
                .with_size(18.0)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Empty::new().with_size(vec2f(0.0, 14.0)).finish())
        .with_child(
            Text::new(title)
                .with_font_size(16.0)
                .with_weight(FontWeight::Bold)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(Empty::new().with_size(vec2f(0.0, 6.0)).finish())
        .with_child(
            Text::new(description)
                .with_font_size(13.0)
                .with_line_height(1.45)
                .with_max_lines(2)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    let card = Container::new(content)
        .with_padding(EdgeInsets::uniform(INTERFACE_CARD_PADDING))
        .with_background(Fill::Solid(if selected {
            interface_card_selected_fill(app)
        } else {
            app.theme.color(ColorToken::ContentBg)
        }))
        .with_border(Border::all(1.0).with_border_color(if selected {
            interface_card_selected_border(app)
        } else {
            app.theme.color(ColorToken::Border)
        }))
        .with_corner_radius(INTERFACE_CARD_RADIUS)
        .finish();
    // The card is a real control: a click selects its layout. The row is quiet
    // (the card paints its own selected fill and border) but still takes the
    // pointer and reports the click.
    let dispatch = actions.dispatch.clone();
    let card = HoverRow::new(card)
        .with_quiet_hover()
        .with_on_click(move || (dispatch.borrow_mut())(SettingsAction::SetInterfaceLayout(layout)))
        .finish();
    ConstrainedBox::new(card).with_width(width).finish()
}

fn layout_cards(
    app: &AppContext,
    narrow: bool,
    available: f32,
    settings: &SettingsUiState,
    actions: &SettingsActions,
) -> Box<dyn Element> {
    let selected = settings.interface_layout;
    let card_width = if narrow {
        available
    } else {
        ((available - INTERFACE_CARD_GAP) / 2.0).max(120.0)
    };
    let knowledge = interface_card(
        app,
        selected == InterfaceLayout::KnowledgeWork,
        InterfaceLayout::KnowledgeWork,
        "briefcase",
        "Knowledge Work",
        "Simplified interface for research, writing, and everyday tasks.",
        card_width,
        actions,
    );
    let software = interface_card(
        app,
        selected == InterfaceLayout::SoftwareEngineering,
        InterfaceLayout::SoftwareEngineering,
        "tools",
        "Software Engineering",
        "Full interface for coding, developer tools, and managing agents.",
        card_width,
        actions,
    );
    let cards: Box<dyn Element> = if narrow {
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(INTERFACE_CARD_GAP)
            .with_child(knowledge)
            .with_child(software)
            .finish()
    } else {
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(INTERFACE_CARD_GAP)
            .with_child(knowledge)
            .with_child(software)
            .finish()
    };
    Flex::column()
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(12.0)
        .with_child(
            Text::new("Interface Layout")
                .with_font_size(16.0)
                .with_weight(FontWeight::SemiBold)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_child(cards)
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use goble_ui::elements::{Element, EventContext, LayoutContext, PaintContext, SizeConstraint};
    use goble_ui::event::{DispatchedEvent, BUTTON_PRIMARY};
    use goble_ui::geometry::vec2f;
    use goble_ui::platform::text_atlas::wrapped_lines;
    use goble_ui::render::{RenderCommand, Renderer};
    use goble_ui::test_util::render_element;
    use goble_ui::theme::{FontFamily, Theme};

    /// HF: the rail lists Environment directly above Models, no longer lists
    /// Updates or Advanced, and ends with About. This is the overlay's own
    /// entry list; the pane's groups are checked against the same order.
    #[test]
    fn the_settings_rail_puts_environment_above_models_and_ends_with_about() {
        let entries = rail_entries();
        let labels: Vec<&str> = entries.iter().map(|(label, _)| *label).collect();
        assert_eq!(
            labels,
            vec![
                "General",
                "Application",
                "Appearance",
                "Shortcuts",
                "Notifications",
                "Environment",
                "Models",
                "Integrations",
                "Browser",
                "About",
            ]
        );
        assert!(
            !labels.iter().any(|label| *label == "Conversations"),
            "the Conversations settings menu is gone: {labels:?}"
        );
        let models = labels
            .iter()
            .position(|label| *label == "Models")
            .expect("the Models row");
        assert_eq!(
            labels.get(models + 1),
            Some(&"Integrations"),
            "Integrations follows Models as the shared provider/model list"
        );
        assert_eq!(
            entries
                .iter()
                .find(|(label, _)| *label == "Integrations")
                .map(|(_, page)| *page),
            Some(SettingsCategory::Integrations)
        );
        let environment = labels
            .iter()
            .position(|label| *label == "Environment")
            .expect("the Environment row");
        assert_eq!(
            labels.get(environment + 1),
            Some(&"Models"),
            "Models follows Environment directly"
        );
        assert!(
            !labels
                .iter()
                .any(|label| *label == "Updates" || *label == "Advanced"),
            "the rail no longer lists Updates or Advanced: {labels:?}"
        );
        assert_eq!(labels.last(), Some(&"About"), "About is the last row");
        assert_eq!(
            entries.last().map(|(_, page)| *page),
            Some(SettingsCategory::About)
        );

        // The pane's grouped rail is the same order: no page may be in one
        // list and not the other, or the keyboard and the rows drift.
        let grouped: Vec<SettingsCategory> = crate::ui::settings::rail_groups()
            .into_iter()
            .flat_map(|(_, pages)| pages)
            .collect();
        assert_eq!(grouped, SettingsCategory::ALL);
        assert_eq!(grouped.last(), Some(&SettingsCategory::About));
        assert!(
            !grouped
                .iter()
                .any(|page| matches!(page, SettingsCategory::Updates | SettingsCategory::Advanced)),
            "the grouped rail hides Updates and Advanced: {grouped:?}"
        );
        assert!(
            !grouped.contains(&SettingsCategory::Hosts),
            "the grouped rail no longer lists the Conversations/Hosts page: {grouped:?}"
        );
        assert!(grouped.contains(&SettingsCategory::Integrations));
    }

    /// A hidden page (a saved layout or a deep link) still maps to a valid row:
    /// the rail falls back to its first entry instead of pointing past the end.
    /// Updates is not hidden — the reference's Notifications row opens it — so
    /// that row selects it, while a truly unlisted page falls back.
    #[test]
    fn a_page_the_rail_does_not_list_falls_back_to_its_first_row() {
        let entries = rail_entries();
        assert_eq!(
            rail_selected(&entries, SettingsCategory::General),
            0,
            "the first row selects General"
        );
        assert_eq!(
            rail_selected(&entries, SettingsCategory::Updates),
            entries
                .iter()
                .position(|(label, _)| *label == "Notifications")
                .expect("the Notifications row"),
            "the Notifications row opens the Updates page"
        );
        assert_eq!(
            rail_selected(&entries, SettingsCategory::Advanced),
            0,
            "an unlisted deep link falls back to the first row"
        );
        assert_eq!(
            rail_selected(&entries, SettingsCategory::Hosts),
            0,
            "the removed Conversations page falls back instead of pointing past the rail"
        );
        assert_eq!(
            rail_selected(&entries, SettingsCategory::Integrations),
            entries
                .iter()
                .position(|(label, _)| *label == "Integrations")
                .expect("the Integrations row"),
            "Integrations selects its own rail row"
        );
    }

    /// The selected fill is the theme's own `Selected` token and it sits on the
    /// Environment/Models row in both colour schemes.
    #[test]
    fn environment_and_models_are_the_selected_rows_in_dark_and_light() {
        let entries = rail_entries();
        let environment = rail_selected(&entries, SettingsCategory::Secrets);
        let models = rail_selected(&entries, SettingsCategory::Providers);
        assert_eq!(models, environment + 1, "Models follows Environment");
        for theme in [Theme::dark(), Theme::light()] {
            let mut app = AppContext::default();
            app.theme = theme.clone();
            for (page, index) in [
                (SettingsCategory::Secrets, environment),
                (SettingsCategory::Providers, models),
            ] {
                let mut nav = SettingsNav::new(vec![SettingsNavGroup::new("").with_items(
                    entries
                        .iter()
                        .map(|(label, _)| SettingsNavItem::new(*label)),
                )])
                .with_selected(index)
                .without_surface()
                .without_edge()
                .without_search()
                .finish();
                let commands = render_element(&mut nav, vec2f(RAIL_WIDTH, 600.0), &app);
                let selected = app.theme.color(ColorToken::Selected);
                let fills: Vec<_> = commands
                    .iter()
                    .filter_map(|command| match command {
                        RenderCommand::FillRect { rect, color, .. }
                            if *color == selected && rect.width() > 150.0 =>
                        {
                            Some(*rect)
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    fills.len(),
                    1,
                    "{page:?} selects exactly one row in {:?}: {fills:?}",
                    app.theme.name
                );
                let label = commands
                    .iter()
                    .find_map(|command| match command {
                        RenderCommand::DrawText { text, origin, .. }
                            if text == entries[index].0 =>
                        {
                            Some(*origin)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{page:?}'s row label is drawn"));
                assert!(
                    label.y >= fills[0].origin.y && label.y < fills[0].origin.y + fills[0].height(),
                    "{page:?}'s label sits inside its selected fill: {label:?} in {:?}",
                    fills[0]
                );
            }
        }
    }

    /// 1033: the "Settings" word sits inside the rail column, and there is
    /// exactly one grey SurfaceRaised fill spanning the full height with one
    /// hairline edge down its trailing side — not a heading line outside it.
    #[test]
    fn the_settings_rail_has_one_full_height_surface_with_the_heading_inside() {
        let app = AppContext::default();
        let nav = SettingsNav::new(vec![SettingsNavGroup::new("").with_items([
            SettingsNavItem::new("General"),
            SettingsNavItem::new("Appearance"),
        ])])
        // The rail's own fill/edge are off: the frame owns the one grey
        // surface and the one full-height edge.
        .without_surface()
        .without_edge()
        .finish();
        let feedback = Text::new("Give Feedback")
            .with_font_size(13.0)
            .with_theme_color(ColorToken::Muted, &app)
            .finish();
        let mut rail = rail_frame(&app, nav, feedback);
        let commands = render_element(&mut rail, vec2f(RAIL_WIDTH, 600.0), &app);

        let surface = app.theme.color(ColorToken::SurfaceRaised);
        let grey: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect { rect, color, .. }
                    if *color == surface && rect.width() > 150.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(grey.len(), 1, "one grey rail fill, got {grey:?}");
        assert!(
            (grey[0].width() - RAIL_WIDTH).abs() < 0.5,
            "the rail spans the column: {:?}",
            grey[0]
        );
        assert!(
            grey[0].height() > 500.0,
            "the rail runs to the bottom: {:?}",
            grey[0]
        );

        let border = app.theme.color(ColorToken::Border);
        let edge = commands.iter().find_map(|command| match command {
            RenderCommand::FillRect { rect, color, .. }
                if *color == border && rect.width() <= 1.5 && rect.height() > 500.0 =>
            {
                Some(*rect)
            }
            _ => None,
        });
        let edge = edge.expect("the rail is outlined by its 1px edge");
        assert!(
            (edge.origin.x - (RAIL_WIDTH - 1.0)).abs() < 1.0,
            "the outline sits on the rail's trailing edge: {edge:?}"
        );

        let settings_heading = commands.iter().find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "Settings" => Some(*origin),
            _ => None,
        });
        let heading = settings_heading.expect("the rail draws the Settings heading");
        assert!(
            heading.y >= grey[0].origin.y && heading.y < grey[0].origin.y + 44.0,
            "the heading sits inside the grey rail's top band: heading {heading:?}, rail {:?}",
            grey[0]
        );
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(command, RenderCommand::DrawText { text, .. } if text == "Settings"))
                .count(),
            1,
            "Settings appears once, as the rail heading"
        );
    }

    // ---- Interface Layout cards (TODO 1067-1070) --------------------------

    /// Lay the two cards out at the wide composition's real width and paint
    /// them, so the assertions read the same commands the app draws.
    fn interface_card_commands(
        state: &SettingsUiState,
        actions: &SettingsActions,
    ) -> (Vec<RenderCommand>, goble_ui::geometry::Vector2F) {
        let app = AppContext::default();
        let mut cards = layout_cards(&app, false, 800.0, state, actions);
        let size = cards.layout(
            SizeConstraint::loose(vec2f(800.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        let mut paint = PaintContext::new(Renderer::new());
        cards.paint(vec2f(0.0, 0.0), &mut paint, &app);
        let commands = paint
            .renderer
            .take()
            .expect("the preview renderer")
            .commands()
            .to_vec();
        (commands, size)
    }

    /// The two 1 pt / radius-12 card outlines, in draw order.
    fn card_outlines(commands: &[RenderCommand]) -> Vec<goble_ui::geometry::RectF> {
        commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect,
                    width,
                    corner_radius,
                    ..
                } if (*width - 1.0).abs() < 0.01
                    && (*corner_radius - INTERFACE_CARD_RADIUS).abs() < 0.01
                    && rect.height() > 80.0 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn interface_layout_is_software_engineering_on_a_fresh_state_and_config() {
        let state = SettingsUiState::default();
        assert_eq!(
            state.interface_layout,
            InterfaceLayout::SoftwareEngineering,
            "a fresh store opens on Software Engineering"
        );
        assert!(
            state.config.is_none(),
            "no config.toml is loaded in a fresh state"
        );
        assert_eq!(
            super::super::fields::interface_layout(&state),
            InterfaceLayout::SoftwareEngineering,
            "an absent app.interface_layout key means the product default"
        );
        assert_eq!(
            InterfaceLayout::from_value("knowledge-work"),
            InterfaceLayout::KnowledgeWork,
            "a stored value is respected"
        );
        assert_eq!(
            InterfaceLayout::from_value("software-engineering"),
            InterfaceLayout::SoftwareEngineering
        );

        // The stored projection is what `refresh_settings` reads: a present
        // knowledge-work value must win over the default.
        let mut stored = state;
        let mut view = goble_core::config::ConfigView::empty(
            goble_core::config::ConfigFile::Config,
            std::path::Path::new("/tmp/config.toml"),
            goble_core::config::ConfigRevision {
                hash: String::new(),
                generation: 0,
            },
        );
        view.sections.app.interface_layout = Some("knowledge-work".to_string());
        stored.config = Some(view);
        assert_eq!(
            super::super::fields::interface_layout(&stored),
            InterfaceLayout::KnowledgeWork,
            "the existing config value is respected"
        );
    }

    #[test]
    fn the_interface_layout_cards_match_the_reference_in_both_states() {
        let app = AppContext::default();
        let actions = SettingsActions::new(|_| {});
        let mut state = SettingsUiState::default();
        let (commands, size) = interface_card_commands(&state, &actions);
        assert!(size.y > 100.0, "the cards keep the reference's tall box");

        // Two equal cards side by side, 8 pt apart, with a 1 px border and
        // radius 12 each.
        let outlines = card_outlines(&commands);
        assert_eq!(outlines.len(), 2, "two card outlines: {outlines:?}");
        assert!(
            (outlines[0].width() - outlines[1].width()).abs() < 0.5,
            "the cards are equal: {outlines:?}"
        );
        assert!(
            (outlines[0].height() - outlines[1].height()).abs() < 0.5,
            "the cards share a height: {outlines:?}"
        );
        assert!(
            (outlines[0].origin.y - outlines[1].origin.y).abs() < 0.5,
            "the cards sit on one row: {outlines:?}"
        );
        let gap = outlines[1].origin.x - (outlines[0].origin.x + outlines[0].width());
        assert!(
            (gap - INTERFACE_CARD_GAP).abs() < 0.5,
            "an 8 pt gap separates the cards: {gap}"
        );

        // The selected card is the reference's blue tint with a blue border;
        // the other is the page's own background with the ordinary border.
        let selected_fill = interface_card_selected_fill(&app);
        let selected_border = interface_card_selected_border(&app);
        let fills: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if (*corner_radius - INTERFACE_CARD_RADIUS).abs() < 0.01
                    && rect.height() > 80.0 =>
                {
                    Some((*rect, *color))
                }
                _ => None,
            })
            .collect();
        assert_eq!(fills.len(), 2, "two card fills: {fills:?}");
        let left = fills.iter().find(|(rect, _)| rect.origin.x < 400.0);
        let right = fills.iter().find(|(rect, _)| rect.origin.x > 400.0);
        let (left, right) = (left.expect("the left card"), right.expect("the right card"));
        assert_eq!(
            right.1, selected_fill,
            "Software Engineering is selected on a fresh store"
        );
        assert_eq!(
            left.1,
            app.theme.color(ColorToken::ContentBg),
            "Knowledge Work is unselected"
        );
        let borders: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::StrokeRect {
                    rect, color, width, ..
                } if (*width - 1.0).abs() < 0.01 && rect.height() > 80.0 => {
                    Some((rect.origin.x, *color))
                }
                _ => None,
            })
            .collect();
        let right_border = borders
            .iter()
            .find(|(x, _)| *x > 400.0)
            .expect("the selected card's border");
        assert_eq!(
            right_border.1, selected_border,
            "the selected border is blue"
        );

        // Leading outline icons, bold 16 titles and muted 13 descriptions.
        for icon in ["briefcase", "tools"] {
            assert!(
                commands.iter().any(|command| matches!(
                    command,
                    RenderCommand::DrawIcon { name, size, .. }
                        if name == icon && (*size - 18.0).abs() < 0.01
                )),
                "the {icon} outline icon leads a card"
            );
        }
        for title in ["Knowledge Work", "Software Engineering"] {
            let command = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        font_size,
                        font_weight,
                        ..
                    } if text == title => Some((*font_size, *font_weight)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the {title} title is drawn"));
            assert_eq!(command.0, 16.0, "{title} is 16 pt");
            assert_eq!(
                command.1,
                FontWeight::Bold,
                "{title} is bold, not merely medium"
            );
        }
        // Each description wraps to exactly two lines in its card's inner
        // width, at 13 pt muted with the reference's line height.
        let inner_width = outlines[0].width() - INTERFACE_CARD_PADDING * 2.0;
        for description in [
            "Simplified interface for research, writing, and everyday tasks.",
            "Full interface for coding, developer tools, and managing agents.",
        ] {
            let command = commands
                .iter()
                .find_map(|command| match command {
                    RenderCommand::DrawText {
                        text,
                        font_size,
                        line_height,
                        color,
                        ..
                    } if text == description => Some((*font_size, *line_height, *color)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("the description is drawn: {description}"));
            assert_eq!(command.0, 13.0, "the description is 13 pt");
            assert_eq!(command.2, app.theme.color(ColorToken::Muted));
            assert_eq!(
                wrapped_lines(
                    description,
                    13.0,
                    command.1,
                    inner_width,
                    FontWeight::Regular,
                    FontFamily::System,
                    false,
                )
                .len(),
                2,
                "the description wraps to two lines: {description}"
            );
        }

        // Selecting Knowledge Work swaps the tint and border to the left card.
        state.interface_layout = InterfaceLayout::KnowledgeWork;
        let (commands, _) = interface_card_commands(&state, &actions);
        let fills: Vec<_> = commands
            .iter()
            .filter_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    color,
                    corner_radius,
                } if (*corner_radius - INTERFACE_CARD_RADIUS).abs() < 0.01
                    && rect.height() > 80.0 =>
                {
                    Some((*rect, *color))
                }
                _ => None,
            })
            .collect();
        let left = fills
            .iter()
            .find(|(rect, _)| rect.origin.x < 400.0)
            .expect("the left card");
        assert_eq!(
            left.1, selected_fill,
            "the Knowledge Work card now carries the blue tint"
        );
        let right = fills
            .iter()
            .find(|(rect, _)| rect.origin.x > 400.0)
            .expect("the right card");
        assert_eq!(
            right.1,
            app.theme.color(ColorToken::ContentBg),
            "Software Engineering is no longer selected"
        );
    }

    #[test]
    fn clicking_each_interface_layout_card_selects_that_layout() {
        let app = AppContext::default();
        let seen = Rc::new(RefCell::new(Vec::<SettingsAction>::new()));
        let sink = seen.clone();
        let actions = SettingsActions::new(move |action| sink.borrow_mut().push(action));
        let state = SettingsUiState::default();
        let mut cards = layout_cards(&app, false, 800.0, &state, &actions);
        let _ = cards.layout(
            SizeConstraint::loose(vec2f(800.0, 400.0)),
            &mut LayoutContext::default(),
            &app,
        );
        // `HoverRow` records its origin while painting, so the click lands on
        // real bounds only after this pass.
        let mut paint = PaintContext::new(Renderer::new());
        cards.paint(vec2f(0.0, 0.0), &mut paint, &app);
        let commands = paint
            .renderer
            .take()
            .expect("the preview renderer")
            .commands()
            .to_vec();
        let outlines = card_outlines(&commands);
        let mut ctx = EventContext::default();

        for (card, expected) in [
            (outlines[0], InterfaceLayout::KnowledgeWork),
            (outlines[1], InterfaceLayout::SoftwareEngineering),
        ] {
            let point = vec2f(
                card.origin.x + card.width() / 2.0,
                card.origin.y + card.height() / 2.0,
            );
            cards.dispatch_event(
                &DispatchedEvent::MouseDown {
                    position: point,
                    button: BUTTON_PRIMARY,
                },
                &mut ctx,
                &app,
            );
            cards.dispatch_event(
                &DispatchedEvent::MouseUp {
                    position: point,
                    button: BUTTON_PRIMARY,
                },
                &mut ctx,
                &app,
            );
        }
        assert_eq!(
            *seen.borrow(),
            vec![
                SettingsAction::SetInterfaceLayout(InterfaceLayout::KnowledgeWork),
                SettingsAction::SetInterfaceLayout(InterfaceLayout::SoftwareEngineering),
            ],
            "each card reports its own layout"
        );
    }

    // ---- JV: Projects directly under the settings menu rows ----------------

    fn test_settings_project(id: &str, name: &str) -> super::super::state::SettingsProject {
        super::super::state::SettingsProject {
            id: id.to_string(),
            name: name.to_string(),
            ..Default::default()
        }
    }

    fn projects_settings(open_project: Option<&str>) -> SettingsUiState {
        let mut settings = SettingsUiState::default();
        settings.page = SettingsCategory::General;
        settings.open_project = open_project.map(str::to_string);
        settings.projects = vec![
            test_settings_project("/tmp/alpha", "Alpha Studio"),
            test_settings_project("/tmp/beta", "Beta Analytics"),
            test_settings_project("/tmp/gamma", "Gamma Notes"),
        ];
        settings
    }

    fn build_test_rail(
        app: &AppContext,
        settings: &SettingsUiState,
        actions: &SettingsActions,
    ) -> Box<dyn Element> {
        let nav_dispatch: Rc<RefCell<dyn FnMut(SettingsAction)>> =
            Rc::new(RefCell::new(|_: SettingsAction| {}));
        let nav = photo_nav_with(settings, nav_dispatch);
        let projects = projects_rail_section(app, settings, actions);
        let feedback = Text::new("Give Feedback")
            .with_font_size(13.0)
            .with_theme_color(ColorToken::Muted, app)
            .finish();
        rail_frame_with_projects(app, nav, projects, feedback)
    }

    fn rail_commands_with_cursor(
        app: &AppContext,
        settings: &SettingsUiState,
        actions: &SettingsActions,
        cursor: Option<Vector2F>,
    ) -> Vec<RenderCommand> {
        let mut rail = build_test_rail(app, settings, actions);
        let _ = rail.layout(
            SizeConstraint::loose(vec2f(RAIL_WIDTH, 600.0)),
            &mut LayoutContext::default(),
            app,
        );
        let mut paint = PaintContext::new(Renderer::new());
        if let Some(position) = cursor {
            paint.cursor_inside = true;
            paint.cursor_position = position;
        }
        rail.paint(vec2f(0.0, 0.0), &mut paint, app);
        paint
            .renderer
            .take()
            .expect("the rail renderer")
            .commands()
            .to_vec()
    }

    fn rail_draw_text(
        commands: &[RenderCommand],
        label: &str,
    ) -> (Vector2F, f32, f32, FontWeight, goble_ui::color::ColorU) {
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText {
                    origin,
                    text,
                    font_size,
                    line_height,
                    font_weight,
                    color,
                    ..
                } if text == label => {
                    Some((*origin, *font_size, *line_height, *font_weight, *color))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the rail draws {label:?}"))
    }

    fn hover_rect_near(commands: &[RenderCommand], text: &Vector2F) -> goble_ui::geometry::RectF {
        let row_top = text.y - SETTINGS_NAV_ROW_INSET;
        commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::FillRect {
                    rect,
                    corner_radius,
                    ..
                } if (rect.height() - SETTINGS_NAV_ROW_HEIGHT).abs() < 0.5
                    && (rect.width() - (SETTINGS_RAIL_WIDTH - SETTINGS_RAIL_PADDING * 2.0))
                        .abs()
                        < 0.5
                    && (*corner_radius - SETTINGS_NAV_ROW_RADIUS).abs() < 0.5
                    && (rect.origin.y - row_top).abs() < 0.5 =>
                {
                    Some(*rect)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("a full-width rail row highlight near {text:?}"))
    }

    /// JV/JW: the Projects heading follows the last settings menu row by
    /// exactly one rail-row gap, each project row has the menu row's
    /// typography, inset, height and selected fill, and an open project is the
    /// single selected sidebar item in both colour schemes.
    #[test]
    fn projects_follow_the_menu_rows_with_matching_typography_and_states() {
        for theme in [Theme::dark(), Theme::light()] {
            let mut app = AppContext::default();
            app.theme = theme;
            let actions = SettingsActions::new(|_: SettingsAction| {});
            let menu_settings = projects_settings(None);
            let settings = projects_settings(Some("/tmp/alpha"));
            // The menu-row reference: General is the selected page.
            let menu_commands = rail_commands_with_cursor(&app, &menu_settings, &actions, None);
            let commands = rail_commands_with_cursor(&app, &settings, &actions, None);

            let (general_pos, general_size, general_lh, general_weight, general_color) =
                rail_draw_text(&menu_commands, "General");
            let (about_pos, about_size, about_lh, about_weight, about_color) =
                rail_draw_text(&commands, "About");
            let (general_pos_open, ..) = rail_draw_text(&commands, "General");
            let (projects_pos, ..) = rail_draw_text(&commands, "Projects");
            let (alpha_pos, alpha_size, alpha_lh, alpha_weight, alpha_color) =
                rail_draw_text(&commands, "Alpha Studio");
            let (beta_pos, beta_size, beta_lh, beta_weight, beta_color) =
                rail_draw_text(&commands, "Beta Analytics");
            let _ = rail_draw_text(&commands, "Gamma Notes");

            assert_eq!(general_size, SETTINGS_NAV_LABEL_SIZE);
            assert_eq!(general_lh, 1.4);
            assert_eq!(general_weight, FontWeight::Medium);
            assert_eq!(general_color, app.theme.color(ColorToken::Text));
            assert_eq!(about_size, SETTINGS_NAV_LABEL_SIZE);
            assert_eq!(about_lh, 1.4);
            assert_eq!(about_weight, FontWeight::Regular);

            // With a project selected, no normal menu row keeps the selected
            // weight: the project row is the only selected sidebar item.
            let (_, _, _, open_general_weight, _) = rail_draw_text(&commands, "General");
            assert_eq!(
                open_general_weight,
                FontWeight::Regular,
                "normal menu rows are unselected while a project is selected in {:?}",
                app.theme.name
            );

            assert_eq!(
                (alpha_size, alpha_lh, alpha_weight, alpha_color),
                (general_size, general_lh, general_weight, general_color),
                "a selected project row matches the selected menu row in {:?}",
                app.theme.name
            );
            assert_eq!(
                (beta_size, beta_lh, beta_weight, beta_color),
                (about_size, about_lh, about_weight, about_color),
                "an unselected project row matches an unselected menu row in {:?}",
                app.theme.name
            );

            // The heading sits after a small breathing gap below the last
            // menu row: more than the zero/row gap, less than a full section
            // break.
            let last_row_bottom = about_pos.y - SETTINGS_NAV_ROW_INSET + SETTINGS_NAV_ROW_HEIGHT;
            let gap = projects_pos.y - last_row_bottom;
            assert!(
                (gap - PROJECTS_SECTION_GAP).abs() < 0.5,
                "Projects follows About by the small section gap in {:?}: gap {gap}, title y {}, row bottom {}",
                app.theme.name,
                projects_pos.y,
                last_row_bottom
            );
            assert!(
                gap > SETTINGS_NAV_ROW_GAP && gap < 24.0,
                "the Projects gap is small, not zero and not a full section break in {:?}: {gap}",
                app.theme.name
            );
            assert!(
                (beta_pos.y - alpha_pos.y - (SETTINGS_NAV_ROW_HEIGHT + SETTINGS_NAV_ROW_GAP)).abs()
                    < 0.5,
                "project rows keep the menu row pitch in {:?}: {:?} vs {:?}",
                app.theme.name,
                alpha_pos,
                beta_pos
            );

            // Selected rows carry the same inset band: 8px from the rail edge,
            // 184px wide, 32px high, radius 8.
            let selected = app.theme.color(ColorToken::Selected);
            let selected_rect = |commands: &[RenderCommand],
                                 label_pos: &Vector2F|
             -> Option<goble_ui::geometry::RectF> {
                commands.iter().find_map(|command| match command {
                    RenderCommand::FillRect {
                        rect,
                        color,
                        corner_radius,
                    } if *color == selected
                        && (rect.height() - SETTINGS_NAV_ROW_HEIGHT).abs() < 0.5
                        && (rect.width() - (SETTINGS_RAIL_WIDTH - SETTINGS_RAIL_PADDING * 2.0))
                            .abs()
                            < 0.5
                        && (*corner_radius - SETTINGS_NAV_ROW_RADIUS).abs() < 0.5
                        && label_pos.y >= rect.origin.y
                        && label_pos.y < rect.origin.y + rect.height() =>
                    {
                        Some(*rect)
                    }
                    _ => None,
                })
            };
            let menu_selected =
                selected_rect(&menu_commands, &general_pos).expect("the selected menu row fill");
            let project_selected =
                selected_rect(&commands, &alpha_pos).expect("the selected project row fill");
            assert!((project_selected.origin.x - menu_selected.origin.x).abs() < 0.5);
            assert!((project_selected.width() - menu_selected.width()).abs() < 0.5);
            assert!((project_selected.height() - menu_selected.height()).abs() < 0.5);
            assert!((project_selected.origin.x - SETTINGS_RAIL_PADDING).abs() < 0.5);
            assert!(
                selected_rect(&commands, &general_pos_open).is_none(),
                "the normal menu row carries no selected band while a project is selected in {:?}",
                app.theme.name
            );
            let selected_fills = commands
                .iter()
                .filter(|command| {
                    matches!(
                        command,
                        RenderCommand::FillRect { rect, color, .. }
                            if *color == selected && rect.width() > 150.0
                    )
                })
                .count();
            assert_eq!(
                selected_fills, 1,
                "exactly one sidebar row is selected in {:?}",
                app.theme.name
            );

            // Every project keeps its folder icon, aligned to the menu label's
            // left inset, and the row height is unchanged.
            let folder_icons: Vec<_> = commands
                .iter()
                .filter_map(|command| match command {
                    RenderCommand::DrawIcon { origin, name, .. } if name == "folder-closed" => {
                        Some(*origin)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(folder_icons.len(), 3, "all three projects are listed");
            assert!((folder_icons[0].x - general_pos.x).abs() < 0.5);

            // Hovering a project row paints the same band as hovering a menu
            // row: same token, inset, width, height and radius.
            let beta_row_top = beta_pos.y - SETTINGS_NAV_ROW_INSET;
            let project_hover = rail_commands_with_cursor(
                &app,
                &settings,
                &actions,
                Some(vec2f(
                    RAIL_WIDTH / 2.0,
                    beta_row_top + SETTINGS_NAV_ROW_HEIGHT / 2.0,
                )),
            );
            let project_band = hover_rect_near(&project_hover, &beta_pos);
            let appearance_pos = rail_draw_text(&menu_commands, "Appearance").0;
            let appearance_row_top = appearance_pos.y - SETTINGS_NAV_ROW_INSET;
            let menu_hover = rail_commands_with_cursor(
                &app,
                &menu_settings,
                &actions,
                Some(vec2f(
                    RAIL_WIDTH / 2.0,
                    appearance_row_top + SETTINGS_NAV_ROW_HEIGHT / 2.0,
                )),
            );
            let menu_band = hover_rect_near(&menu_hover, &appearance_pos);
            assert!((project_band.origin.x - menu_band.origin.x).abs() < 0.5);
            assert!((project_band.width() - menu_band.width()).abs() < 0.5);
            assert!((project_band.height() - menu_band.height()).abs() < 0.5);
            assert!((project_band.origin.y - beta_row_top).abs() < 0.5);
            assert!(
                project_hover.iter().any(|command| matches!(
                    command,
                    RenderCommand::FillRect { rect, color, corner_radius }
                        if *rect == project_band
                            && *color == app.theme.color(ColorToken::Hover)
                            && (*corner_radius - SETTINGS_NAV_ROW_RADIUS).abs() < 0.5
                )),
                "the project hover uses the menu Hover band in {:?}",
                app.theme.name
            );
        }
    }

    /// JV keeps the Projects click behavior: clicking a project row opens that
    /// project.
    #[test]
    fn clicking_a_project_row_still_opens_that_project() {
        let app = AppContext::default();
        let settings = projects_settings(None);
        let seen = Rc::new(RefCell::new(Vec::<SettingsAction>::new()));
        let sink = Rc::clone(&seen);
        let actions = SettingsActions::new(move |action| sink.borrow_mut().push(action));
        let mut rail = build_test_rail(&app, &settings, &actions);
        let commands = render_element(&mut rail, vec2f(RAIL_WIDTH, 600.0), &app);
        let beta_pos = rail_draw_text(&commands, "Beta Analytics").0;
        let point = vec2f(
            60.0,
            beta_pos.y - SETTINGS_NAV_ROW_INSET + SETTINGS_NAV_ROW_HEIGHT / 2.0,
        );
        let mut ctx = EventContext::default();
        rail.dispatch_event(
            &DispatchedEvent::MouseDown {
                position: point,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        rail.dispatch_event(
            &DispatchedEvent::MouseUp {
                position: point,
                button: BUTTON_PRIMARY,
            },
            &mut ctx,
            &app,
        );
        assert_eq!(
            *seen.borrow(),
            vec![SettingsAction::OpenProject("/tmp/beta".to_string())],
            "the clicked project row dispatches OpenProject"
        );
    }
}
