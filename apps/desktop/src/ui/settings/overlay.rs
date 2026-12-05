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

use goble_ui::elements::settings::{
    SettingsNav, SettingsNavGroup, SettingsNavItem, SETTINGS_SHEET_WIDTH,
};
use goble_ui::elements::{
    AppContext, Border, ConstrainedBox, Container, CrossAxisAlignment, Dialog, Divider, EdgeInsets,
    Element, Empty, EventContext, Expanded, Fill, Flex, Icon, LayoutContext, MainAxisAlignment,
    MainAxisSize, PaintContext, Point, PopupMenu, PopupMenuItem, PopupMenuPosition, Scrollable,
    SizeConstraint, Spacer, Stack, Text, Tooltip, TooltipPosition, TopbarButton,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::{rectf, vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::theme::{ColorToken, SpacingToken};

use crate::ui::{SettingsCategory, UiActions, UiSnapshot};

use super::state::SettingsAction;
use super::{pages, render};

/// The widest the floating sheet grows, and the margin it keeps from the window
/// when it can float.
const OVERLAY_MAX_WIDTH: f32 = 1060.0;
const OVERLAY_MARGIN: f32 = 96.0;
/// Below this window width the rail gives way to the hamburger.
const OVERLAY_NARROW: f32 = 740.0;
/// The settings rail column: the nav element's own 200px width, so the one
/// grey column and its hairline edge line up exactly.
const RAIL_WIDTH: f32 = 200.0;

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
        .with_on_close(move || {
            (dispatch.borrow_mut())(SettingsAction::EnvCloseModal)
        })
        .finish()
}

/// Build the settings overlay. A closed overlay is a zero-size inert dialog.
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
    let form_section = super::pages::form_section(settings);
    let form_width = if form_section.is_some() {
        SETTINGS_SHEET_WIDTH
    } else {
        0.0
    };
    let page_width = (sheet_width - rail_width).max(0.0);
    let available = (sheet_width - rail_width - 48.0).max(220.0);
    // The page's own title ("General", "Appearance", …) is primary ink inside
    // the page; "Settings" is only the rail's heading above the grey column.
    let lead = if page == SettingsCategory::General {
        Some(layout_cards(app, narrow, available))
    } else {
        None
    };
    let body = render::render_page_content_with(
        app,
        &model,
        settings,
        &actions.settings,
        Some(page.label()),
        Some(page.description()),
        lead,
    );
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
    // same rail groups and dispatch the same Navigate action.
    if narrow {
        let mut pages = Vec::new();
        for (_, group) in super::rail_groups() {
            pages.extend(group);
        }
        let items: Vec<PopupMenuItem> = pages
            .iter()
            .map(|page| PopupMenuItem::new(page.label()))
            .collect();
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
    rail_frame(app, nav, feedback)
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
    radius: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl LeftRoundedFill {
    fn new(child: Box<dyn Element>, radius: f32) -> Self {
        Self {
            child,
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
        let fill = app.theme.color(ColorToken::SurfaceRaised);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.fill_rounded_rect(rectf(origin.x, origin.y, size.x, size.y), fill, self.radius);
            // Cancel the right-hand rounding with a square strip.
            renderer.fill_rect(
                rectf(origin.x + size.x - self.radius, origin.y, self.radius, size.y),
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
            .with_child(Expanded::new(nav).finish())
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
    let grey = LeftRoundedFill::new(grey, 16.0).finish();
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
/// pages this build owns. The last group exposes the remaining file-backed
/// pages (secrets, updates, advanced, about) instead of hiding them.
fn photo_nav(
    app: &AppContext,
    settings: &super::SettingsUiState,
    actions: &UiActions,
) -> Box<dyn Element> {
    let entries: Vec<(&'static str, SettingsCategory)> = vec![
        ("General", SettingsCategory::General),
        ("Application", SettingsCategory::Agent),
        ("Appearance", SettingsCategory::Appearance),
        ("Shortcuts", SettingsCategory::Shortcuts),
        ("Notifications", SettingsCategory::Updates),
        ("Models", SettingsCategory::Providers),
        ("Browser", SettingsCategory::Connectors),
        ("Projects", SettingsCategory::Environments),
        ("Conversations", SettingsCategory::Hosts),
    ];
    let mut items = Vec::new();
    let mut index = 0usize;
    let mut selected = 0usize;
    for (label, page) in &entries {
        if settings.page == *page {
            selected = index;
        }
        index += 1;
        items.push(SettingsNavItem::new(*label));
    }
    let rest = [
        ("Environment", SettingsCategory::Secrets),
        ("Updates", SettingsCategory::Updates),
        ("Advanced", SettingsCategory::Advanced),
        ("About", SettingsCategory::About),
    ];
    let mut advanced = SettingsNavGroup::new("Advanced");
    for (label, page) in rest {
        if settings.page == page {
            selected = index;
        }
        index += 1;
        advanced = advanced.with_item(SettingsNavItem::new(label));
    }
    let pages: Vec<SettingsCategory> = entries
        .into_iter()
        .map(|(_, page)| page)
        .chain(rest.into_iter().map(|(_, page)| page))
        .collect();
    let dispatch = actions.settings.dispatch.clone();
    let nav = SettingsNav::new(vec![SettingsNavGroup::new("").with_items(items), advanced])
        .with_selected(selected)
        .without_surface()
        // The overlay's rail frame owns the one full-height edge, including the
        // "Settings" heading band above the nav.
        .without_edge()
        .without_search()
        .with_on_select(move |selected| {
            if let Some(page) = pages.get(selected).copied() {
                (dispatch.borrow_mut())(SettingsAction::Navigate(page));
            }
        })
        .finish();
    let _ = app;
    ConstrainedBox::new(nav).with_width(RAIL_WIDTH).finish()
}

/// The photo's two Interface Layout tiles: a 2-up card pair with a selected
/// tint on Software Engineering. The preference has no file-backed backend in
/// this build, so the selected state is presented as the product default rather
/// than hidden behind a dead toggle.
fn layout_cards(app: &AppContext, narrow: bool, available: f32) -> Box<dyn Element> {
    let card_height = 138.0;
    let gap = 8.0;
    let card_width = if narrow {
        available
    } else {
        ((available - gap) / 2.0).max(120.0)
    };
    let card = |title: &str,
                description: &str,
                icon: &'static str,
                selected: bool,
                width: f32|
     -> Box<dyn Element> {
        let content = Flex::column()
            .with_main_axis_alignment(MainAxisAlignment::Center)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(8.0)
            .with_child(
                Icon::new(icon)
                    .with_size(18.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new(title)
                    .with_font_size(16.0)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                ConstrainedBox::new(
                    Text::new(description)
                        .with_font_size(13.0)
                        .with_line_height(1.4)
                        .with_theme_color(ColorToken::Muted, app)
                        .with_max_lines(2)
                        .finish(),
                )
                .with_max_width(width - 28.0)
                .finish(),
            )
            .finish();
        // A fixed-size spacer gives the card its longer/wider box; the content
        // rides on top, so the background and border fill the whole tile.
        let frame = Stack::new()
            .with_children(vec![Empty::new()
                .with_size(vec2f(width, card_height))
                .finish()])
            .with_overlay(
                Container::new(content)
                    .with_padding(EdgeInsets::uniform(14.0))
                    .finish(),
                vec2f(0.0, 0.0),
            )
            .finish();
        Container::new(frame)
            .with_background(Fill::Solid(app.theme.color(if selected {
                ColorToken::Selected
            } else {
                ColorToken::Bg
            })))
            .with_border(
                Border::all(1.0).with_border_color(app.theme.color(if selected {
                    ColorToken::Accent
                } else {
                    ColorToken::Border
                })),
            )
            .with_corner_radius(12.0)
            .finish()
    };
    let knowledge = card(
        "Knowledge Work",
        "Simplified interface for research, writing, and everyday tasks.",
        "folder",
        false,
        card_width,
    );
    let software = card(
        "Software Engineering",
        "Full interface for coding, developer tools, and managing agents.",
        "code",
        true,
        card_width,
    );
    let cards: Box<dyn Element> = if narrow {
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(gap)
            .with_child(knowledge)
            .with_child(software)
            .finish()
    } else {
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(gap)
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
    use goble_ui::elements::Element;
    use goble_ui::geometry::vec2f;
    use goble_ui::render::RenderCommand;
    use goble_ui::test_util::render_element;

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
}
