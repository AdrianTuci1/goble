use super::*;

use crate::shortcut_platform::ShortcutPlatform;

impl ConversationListItem {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        timestamp: impl Into<String>,
        ui: Rc<RefCell<AgentCardUi>>,
        selected: bool,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            timestamp: timestamp.into(),
            directory: None,
            selected,
            starred: false,
            status: ConversationStatus::Default,
            harness: "goble".to_string(),
            leading_mark: true,
            phase: 0.0,
            ui,
            on_select: None,
            on_delete: None,
            on_toggle_star: None,
            dots_inset: 0.0,
            row: None,
            menu: None,
            menu_size: None,
            dots: None,
            row_height: 0.0,
            bg: crate::color::ColorU::default(),
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_select = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_delete<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_delete = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Whether the conversation is starred. A starred card marks itself, so a
    /// card that also sits in the sidebar's Starred section still says why.
    pub fn with_starred(mut self, starred: bool) -> Self {
        self.starred = starred;
        self
    }

    /// Star or unstar the conversation, from the card's own menu.
    pub fn with_on_toggle_star<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_toggle_star = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Set what the card's status square reports: gray, yellow, red or green,
    /// one per [`ConversationStatus`].
    pub fn without_leading_mark(mut self) -> Self {
        self.leading_mark = false;
        self
    }

    pub fn with_status(mut self, status: ConversationStatus) -> Self {
        self.status = status;
        self
    }

    pub fn with_phase(mut self, phase: f32) -> Self {
        self.phase = phase;
        self
    }

    /// Set which harness the conversation runs on. Unknown keys draw the
    /// native Goble mark.
    pub fn with_harness(mut self, harness: impl Into<String>) -> Self {
        self.harness = harness.into();
        self
    }

    /// Set the working directory drawn under the card's subject. An empty path
    /// draws no row.
    pub fn with_directory(mut self, directory: impl Into<String>) -> Self {
        let directory = directory.into();
        self.directory = if directory.trim().is_empty() {
            None
        } else {
            Some(directory)
        };
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// Set how far the 3-dot control sits from the card's trailing edge.
    ///
    /// The card does not know the surface it sits on, so a host that wants the
    /// dots a fixed distance from that surface's own edge passes the surface's
    /// padding subtracted from that distance. The sidebar is inset by its own
    /// horizontal padding, so its call is `5.0 - padding` and the dots land 5 pt
    /// inside the sidebar's width.
    pub fn with_dots_inset(mut self, inset: f32) -> Self {
        self.dots_inset = inset.max(0.0);
        self
    }

    /// Build the card's elements once, reflecting the current hover/menu state.
    /// It is called from `layout` (which has `app`); it is *not* rebuilt during
    /// `paint`/`dispatch`, so the sizes computed by `layout` are preserved.
    pub(super) fn ensure_root(&mut self, app: &AppContext) {
        if self.row.is_some() {
            return;
        }
        let xs = 6.0_f32;

        let ui = self.ui.borrow();
        let hover = ui.hover;
        let menu_open = ui.menu_open;
        let highlight = self.menu_row(ui.highlight);

        // The band's own colour, which `paint` fills the whole card with (and
        // the fade blends into): the pointer over the card, the selected
        // conversation, or the surface the card sits on.
        self.bg = if hover {
            app.theme.color(ColorToken::Hover)
        } else {
            app.theme.color(ColorToken::Surface)
        };

        let mut subject = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(xs)
            .with_child(
                Text::new(self.name.clone())
                    .with_theme_color(ColorToken::Text, app)
                    .with_font_size(12.0)
                    .finish(),
            );
        if self.starred {
            subject = subject.with_child(
                Icon::new("star-filled")
                    .with_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            );
        }
        let name_row = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_spacing(xs)
            .with_child(subject.finish())
            .with_child(
                Text::new(self.timestamp.clone())
                    .with_theme_color(ColorToken::Muted, app)
                    .with_font_size(12.0)
                    .finish(),
            )
            .finish();

        // The harness mark, with the conversation's status as a badge hanging
        // off its bottom-right corner. The mark says what runs the work; the
        // badge says how the last turn ended: gray when there is nothing to
        // report, yellow while the agent is working or waiting on the user, red
        // when the last turn failed and green when it finished. The badge's
        // ring is the card's own fill, so it cuts a clean edge out of the mark
        // instead of tinting it.
        let mark = harness_mark(&self.harness, HARNESS_SIZE, app);
        let badge = Container::new(
            Empty::new()
                .with_size(vec2f(STATUS_BADGE_SIZE, STATUS_BADGE_SIZE))
                .finish(),
        )
        .with_background(Fill::Solid(app.theme.color(self.status.color_token())))
        .with_border(Border::all(STATUS_BADGE_RING).with_border_color(self.bg))
        .with_corner_radius(STATUS_BADGE_SIZE / 2.0)
        .finish();
        let harness = Stack::new()
            .with_children([mark])
            .with_overlay(badge, vec2f(STATUS_BADGE_OFFSET, STATUS_BADGE_OFFSET))
            .finish();

        let title = if self.leading_mark {
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(HARNESS_GAP)
                .with_child(harness)
                .with_child(name_row)
                .finish()
        } else {
            // Flush: no leading harness slot, so the title starts at the card's
            // own left padding.
            name_row
        };

        let mut text_column = Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(2.0)
            .with_child(title);
        // The directory the conversation works in, directly under its subject:
        // it says where the work happens, which the title alone cannot. It
        // keeps the title's inset, so the column reads as one block beside the
        // square's gutter.
        if let Some(directory) = self.directory.clone() {
            let mut row = Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(4.0)
                .with_child(
                    Icon::new("folder")
                        .with_size(11.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_child(
                    Text::new(directory)
                        .with_theme_color(ColorToken::Muted, app)
                        .with_font_size(11.0)
                        .with_max_lines(1)
                        .finish(),
                );
            text_column = text_column.with_child(beside_square(row.finish()));
        }
        let text_column = text_column.finish();

        let row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_child(Expanded::new(text_column).finish());

        // Square: the sidebar is a flat surface, so a card is a full-width band
        // rather than a rounded widget. Only the content is inset from the
        // band's edges: the band's fill is painted by `paint` and not by this
        // container, so the fill and the hit area stay full width — the row is
        // clipped clear of the dots while the band is not, so the two cannot
        // come from one clipped subtree.
        self.row = Some(
            Container::new(row.finish())
                .with_padding(crate::style::EdgeInsets::new(
                    CARD_CONTENT_INSET,
                    CARD_EXTRA_HEIGHT,
                    CARD_CONTENT_INSET,
                    CARD_EXTRA_HEIGHT,
                ))
                .finish(),
        );

        // The card's own tray: star the conversation or delete it, in a card
        // anchored to the right of the 3-dot control rather than in rows under
        // the row — the controls open their own trays beside themselves the same
        // way. It is laid out here and placed by `paint`, so it takes no room in
        // the list and opening it does not push the cards below it down.
        if menu_open {
            let mut rows = Flex::column()
                .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
                .with_spacing(xs);
            if let Some(star) = self.star_row(app, highlight == STAR_ROW) {
                rows = rows.with_child(star);
            }
            rows = rows.with_child(self.delete_row(app, highlight == DELETE_ROW));
            let tray = Container::new(rows.finish())
                .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
                .with_border(app.theme.color(ColorToken::Border).into())
                .with_corner_radius(TRAY_RADIUS)
                .with_padding(EdgeInsets::new(0.0, TRAY_PADDING, 0.0, TRAY_PADDING))
                .finish();
            self.menu = Some(Rc::new(RefCell::new(tray)));
        }

        // 3-dot menu, visible on hover or while the delete menu is open.
        if hover || menu_open {
            let ui_dots = Rc::clone(&self.ui);
            let first_row = self.first_menu_row();
            let has_star = self.on_toggle_star.is_some();
            self.dots = Some(
                TopbarButton::new(
                    Icon::new("dots-horizontal")
                        .with_size(DOTS_SIZE)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_size(DOTS_SIZE)
                .with_corner_radius(0.0)
                .with_on_click(move || {
                    let mut ui = ui_dots.borrow_mut();
                    if ui.menu_open {
                        ui.close_menu();
                    } else {
                        ui.menu_open = true;
                        if !has_star || ui.highlight > DELETE_ROW {
                            ui.highlight = first_row;
                        }
                    }
                })
                .finish(),
            );
        }
    }
}

impl SidebarIconButton {
    pub fn new(icon: &'static str) -> Self {
        Self {
            icon,
            radius: None,
            button_size: SIDEBAR_HEADER_BUTTON,
            icon_size: SIDEBAR_HEADER_ICON,
            hovered: false,
            active: false,
            hover_key: None,
            on_click: None,
            child: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    /// Draw the control as the selected one (the toolbelt's current view).
    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// The button's box; the header's are 28x28.
    pub fn with_button_size(mut self, size: f32) -> Self {
        self.button_size = size;
        self
    }

    /// The glyph's size inside the box.
    pub fn with_icon_size(mut self, size: f32) -> Self {
        self.icon_size = size;
        self
    }

    /// Round the hover fill; the header uses the theme's radius, the row's
    /// action button the spec's 4.
    pub fn with_radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    /// Whether this control was hovered on the last frame.
    pub fn with_hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Report hover into the shared cell under `key`.
    pub fn with_hover_cell(
        mut self,
        cell: Rc<RefCell<Option<String>>>,
        key: impl Into<String>,
    ) -> Self {
        self.hover_key = Some((cell, key.into()));
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub(super) fn ensure_root(&mut self, app: &AppContext) {
        if self.child.is_some() {
            return;
        }
        let ink = if self.hovered || self.active {
            ColorToken::Text
        } else {
            ColorToken::Muted
        };
        let glyph = Icon::new(self.icon)
            .with_size(self.icon_size)
            .with_theme_color(ink, app)
            .finish();
        let inset = (self.button_size - self.icon_size) / 2.0;
        self.child = Some(
            Container::new(glyph)
                .with_padding(EdgeInsets::uniform(inset.max(0.0)))
                .finish(),
        );
    }
}

impl SidebarGroupRow {
    pub fn new(label: impl Into<String>, expanded: bool) -> Self {
        Self {
            label: label.into(),
            leading_icon: None,
            hide_leading_icon: false,
            expanded,
            active: false,
            hovered: false,
            menu_items: Vec::new(),
            ui: Rc::new(RefCell::new(SidebarGroupUi::default())),
            viewport_height: 0.0,
            hover_key: None,
            on_click: None,
            on_create_session: None,
            on_menu_open: None,
            child: None,
            tray: None,
            tray_size: None,
            label_width: 0.0,
            size: None,
            origin: None,
            state: InteractiveState::default(),
        }
    }

    /// Lead with a fixed glyph instead of the folding folder (the Starred
    /// group's pin).
    pub fn with_leading_icon(mut self, icon: &'static str) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// Draw the heading with no leading glyph; the label takes the icon slot's
    /// width, so it starts where the folder used to be.
    pub fn without_leading_icon(mut self) -> Self {
        self.hide_leading_icon = true;
        self
    }

    /// Mark the group that holds the selected conversation.
    pub fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Whether the row was hovered on the last frame (folder → triangle swap
    /// and the action strip's appearance).
    pub fn with_hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    pub fn with_hover_cell(
        mut self,
        cell: Rc<RefCell<Option<String>>>,
        key: impl Into<String>,
    ) -> Self {
        self.hover_key = Some((cell, key.into()));
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The tray rows, in order. The app owns every label and whether a row is
    /// offered (a folder that is only implied by its sessions has no stored
    /// workspace to delete, for example).
    pub fn with_menu_items(mut self, items: Vec<SidebarMenuItem>) -> Self {
        self.menu_items = items;
        self
    }

    /// The app-owned open/highlight state for this row's tray.
    pub fn with_ui(mut self, ui: Rc<RefCell<SidebarGroupUi>>) -> Self {
        self.ui = ui;
        self
    }

    /// The window's height, so a tray opened near the bottom edge flips above
    /// its row instead of running under the window.
    pub fn with_viewport_height(mut self, height: f32) -> Self {
        self.viewport_height = height;
        self
    }

    /// The New-session control: start a conversation inside this workspace.
    pub fn with_on_create_session<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_create_session = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// Called when the dots open the tray (never while it closes), so the app
    /// can close its other menus.
    pub fn with_on_menu_open<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_menu_open = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The glyph the row leads with on this frame. The active workspace's
    /// folder keeps the previous Focus blue; the row's label stays the normal
    /// text colour (see `ensure_root`).
    pub(super) fn glyph(&self, app: &AppContext) -> (&'static str, f32, ColorU) {
        let resting = if self.active {
            app.theme.color(ColorToken::Focus)
        } else {
            app.theme.color(ColorToken::Muted)
        };
        if let Some(icon) = self.leading_icon {
            return (icon, SIDEBAR_HEADER_ICON, resting);
        }
        if self.hovered {
            (
                if self.expanded {
                    SIDEBAR_ICON_TRIANGLE_DOWN
                } else {
                    SIDEBAR_ICON_TRIANGLE_RIGHT
                },
                SIDEBAR_PIN_SIZE,
                app.theme.color(ColorToken::Muted),
            )
        } else {
            (
                if self.expanded {
                    SIDEBAR_ICON_FOLDER_OPEN
                } else {
                    SIDEBAR_ICON_FOLDER_CLOSE
                },
                SIDEBAR_HEADER_ICON,
                resting,
            )
        }
    }
}

impl SidebarGroupRow {
    pub(super) fn tray_bounds(&self) -> Option<RectF> {
        let (origin, size) = (self.origin?, self.size?);
        let tray_size = self.tray_size?;
        self.tray.as_ref()?;
        let below = origin.y() + size.y + TRAY_GAP;
        let fits_below =
            self.viewport_height <= 0.0 || below + tray_size.y <= self.viewport_height - 4.0;
        let y = if fits_below {
            below
        } else {
            (origin.y() - TRAY_GAP - tray_size.y).max(4.0)
        };
        let x = (origin.x() + size.x - SIDEBAR_PAINT_INSET - tray_size.x).max(SIDEBAR_PAINT_INSET);
        Some(rectf(x, y, tray_size.x, tray_size.y))
    }

    /// The 4pt corridor between the row and its tray: part of the tray's hit
    /// area (and of the open-menu surface reported to the root view), so the
    /// pointer can walk from the dots onto the tray without leaving the menu.
    pub(super) fn tray_corridor(&self) -> Option<RectF> {
        let bounds = self.tray_bounds()?;
        let row_bottom = match (self.origin, self.size) {
            (Some(origin), Some(size)) => origin.y() + size.y,
            _ => bounds.min_y(),
        };
        let (bridge_y, bridge_h) = if bounds.min_y() >= row_bottom {
            (bounds.min_y() - TRAY_GAP, TRAY_GAP)
        } else {
            (bounds.max_y(), TRAY_GAP)
        };
        Some(rectf(bounds.min_x(), bridge_y, bounds.width(), bridge_h))
    }
}

impl SidebarGroupRow {
    /// The dots' hit box, the registry's anchor for the tray.
    pub(super) fn tray_anchor(&self) -> Option<RectF> {
        self.quick_action_boxes()
            .into_iter()
            .find(|(kind, _, _)| *kind == WorkspaceQuick::More)
            .map(|(_, _, hit)| hit)
    }
}

impl SidebarGroupRow {
    pub(super) fn ensure_root(&mut self, app: &AppContext, label_width: Option<f32>) {
        if self.child.is_some() {
            return;
        }
        let menu_open = self.menu_open();
        let highlight = self.ui.borrow().highlight;
        let (glyph, size, color) = self.glyph(app);
        let leading = (!self.hide_leading_icon).then(|| {
            sidebar_leading_slot(
                Icon::new(glyph).with_size(size).with_color(color).finish(),
                size,
            )
        });
        let label = match label_width {
            Some(width) if width.is_finite() => {
                truncate_with_ellipsis(&self.label, SIDEBAR_TITLE_SIZE, SIDEBAR_TITLE_LINE, width)
            }
            _ => self.label.clone(),
        };
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(SIDEBAR_LABEL_GAP);
        if let Some(leading) = leading {
            row = row.with_child(leading);
        }
        // 1555: the project/folder NAME is a normal label, never the accent
        // ink the accent experiment gave it. Selected/hover state is the row's
        // band, not the text colour.
        let label_ink = app.theme.color(ColorToken::Text);
        let mut row = row.with_child(
            Expanded::new(
                Padding::new(
                    Text::new(label)
                        .with_font_size(SIDEBAR_TITLE_SIZE)
                        .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
                        .with_max_lines(1)
                        .with_color(label_ink)
                        .finish(),
                    EdgeInsets::new(0.0, 0.0, 0.0, 0.0),
                )
                .finish(),
            )
            .finish(),
        );
        // The strip's layout footprint: the label keeps clear of it while the
        // controls are shown, exactly as DSH's flex row does.
        let strip = self.strip_width();
        if strip > 0.0 {
            row = row.with_child(
                Empty::new()
                    .with_size(vec2f(strip, SIDEBAR_LEADING_SLOT_H))
                    .finish(),
            );
        }
        self.label_width = label_width.unwrap_or(0.0);
        self.child = Some(
            Container::new(row.finish())
                .with_padding(EdgeInsets::new(
                    SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_START,
                    (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0,
                    SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_END,
                    (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0,
                ))
                .finish(),
        );
        if menu_open {
            let mut rows = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
            for (index, item) in self.menu_items.iter().enumerate() {
                if index > 0 && item.separator_before {
                    rows = rows.with_child(Box::new(SidebarTraySeparator {
                        size: None,
                        origin: None,
                    }));
                }
                let ui = Rc::clone(&self.ui);
                let run = Rc::clone(&item.run);
                rows =
                    rows.with_child(sidebar_menu_row(app, item, highlight == index, move || {
                        ui.borrow_mut().close_menu();
                        (run.borrow_mut())();
                    }));
            }
            let tray = sidebar_menu_tray(app, rows.finish(), &self.menu_items);
            self.tray = Some(Rc::new(RefCell::new(tray)));
        }
    }
}

/// The chord-modifier shortcut chip a sidebar row draws while the modifier is
/// held: a compact keycap holding the platform's modifier and the key (`N` or
/// `1`..`9`) with no gap between them. On macOS the modifier is the Command
/// glyph (no `+` sign); on Linux/Windows it is `Ctrl+` text. Muted ink keeps it
/// a quiet hint beside the row's label; the hairline casing keeps it readable
/// on the sidebar's Surface and on its hover/selected bands in both themes.
pub(super) fn sidebar_shortcut_chip(key: &str, app: &AppContext) -> Box<dyn Element> {
    let platform = ShortcutPlatform::CURRENT;
    let modifier: Box<dyn Element> = if platform.is_mac() {
        Icon::new("key-command")
            .with_size(SIDEBAR_SHORTCUT_ICON)
            .with_theme_color(ColorToken::Muted, app)
            .finish()
    } else {
        Text::new(platform.command_prefix().to_string())
            .with_font_size(SIDEBAR_SHORTCUT_KEY_SIZE)
            .with_line_height(SIDEBAR_SHORTCUT_KEY_LINE / SIDEBAR_SHORTCUT_KEY_SIZE)
            .with_max_lines(1)
            .with_theme_color(ColorToken::Muted, app)
            .finish()
    };
    let content = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(0.0)
        .with_child(modifier)
        .with_child(
            Text::new(key.to_string())
                .with_font_size(SIDEBAR_SHORTCUT_KEY_SIZE)
                .with_line_height(SIDEBAR_SHORTCUT_KEY_LINE / SIDEBAR_SHORTCUT_KEY_SIZE)
                .with_max_lines(1)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .finish();
    Container::new(content)
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(Border::all(1.0).with_border_color(app.theme.color(ColorToken::Border)))
        .with_corner_radius(SIDEBAR_SHORTCUT_CHIP_RADIUS)
        .with_padding(EdgeInsets::new(
            SIDEBAR_SHORTCUT_CHIP_PAD_X,
            SIDEBAR_SHORTCUT_CHIP_PAD_Y,
            SIDEBAR_SHORTCUT_CHIP_PAD_X,
            SIDEBAR_SHORTCUT_CHIP_PAD_Y,
        ))
        .finish()
}

impl SidebarActionRow {
    pub fn new(icon: &'static str, label: impl Into<String>) -> Self {
        Self {
            icon,
            label: label.into(),
            label_token: ColorToken::Text,
            selected: false,
            shortcut: None,
            paint_inset: SIDEBAR_PAINT_INSET,
            hovered: false,
            hover_key: None,
            on_click: None,
            child: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    /// How far the painted card is inset from the row's own box on each side.
    ///
    /// The list rows are the default ([`SIDEBAR_PAINT_INSET`]); a sidebar-level
    /// action (the "New conversation" row under the search field) passes zero so
    /// its card fills the column's content width. The content keeps the list
    /// rows' inset whichever card it is painted on, so the glyph and label line
    /// up with the rows' glyphs and labels either way.
    pub fn with_paint_inset(mut self, inset: f32) -> Self {
        self.paint_inset = inset.max(0.0);
        self
    }

    pub fn with_hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// 773: draw the row as a selected chip rather than a plain action row.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Draw the Command shortcut chip with `key` (the `N` on the New
    /// conversation row) at the trailing edge. The app sets this only while
    /// the chord modifier is held.
    pub fn with_shortcut(mut self, key: impl Into<String>) -> Self {
        self.shortcut = Some(key.into());
        self
    }

    /// The label's ink; the default is the primary text colour.
    pub fn with_label_color(mut self, token: ColorToken) -> Self {
        self.label_token = token;
        self
    }

    pub fn with_hover_cell(
        mut self,
        cell: Rc<RefCell<Option<String>>>,
        key: impl Into<String>,
    ) -> Self {
        self.hover_key = Some((cell, key.into()));
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub(super) fn ensure_root(&mut self, app: &AppContext) {
        if self.child.is_some() {
            return;
        }
        let leading = sidebar_leading_slot(
            Icon::new(self.icon)
                .with_size(SIDEBAR_HEADER_ICON)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
            SIDEBAR_HEADER_ICON,
        );
        let label = Text::new(self.label.clone())
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_max_lines(1)
            .with_theme_color(self.label_token, app)
            .finish();
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(SIDEBAR_LABEL_GAP)
            .with_child(leading);
        row = match self.shortcut.as_deref() {
            // While Command is held the chip owns the trailing end: the label
            // shrinks inside what is left instead of pushing the chip off the
            // row in a narrow sidebar.
            Some(key) => row
                .with_child(Expanded::new(label).finish())
                .with_child(sidebar_shortcut_chip(key, app)),
            None => row.with_child(label),
        };
        let row = row.finish();
        self.child = Some(
            Container::new(row)
                .with_padding(EdgeInsets::new(
                    // The content sits where a list row's content sits: the
                    // rows paint their card 3 in from the sidebar edge and pad
                    // their content 9 in from the card, so an edge-to-edge card
                    // pads 12 to keep the glyphs in one column.
                    SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_START,
                    (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0,
                    SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_END,
                    (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0,
                ))
                .finish(),
        );
    }
}

impl SidebarSessionRow {
    pub fn with_leading_mark(mut self, leading: bool) -> Self {
        self.leading_mark = leading;
        self
    }

    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        time_label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            group: String::new(),
            title: title.into(),
            time_label: time_label.into(),
            status: ConversationStatus::default(),
            phase: 0.0,
            directory: None,
            updated_at: None,
            harness: "goble".to_string(),
            leading_mark: true,
            remote: false,
            starred: false,
            archived: false,
            menu_items: Vec::new(),
            viewport_height: 0.0,
            selected: false,
            hovered: false,
            focus: false,
            command_held: false,
            shortcut_digit: None,
            hover_key: None,
            drag: None,
            drop_handler: None,
            ui: Rc::new(RefCell::new(AgentCardUi::default())),
            on_click: None,
            on_toggle_star: None,
            on_delete: None,
            on_quick_archive: None,
            child: None,
            tray: None,
            tray_size: None,
            hover_card: None,
            hover_card_size: None,
            title_width: 0.0,
            row_size: None,
            state: InteractiveState::default(),
            size: None,
            origin: None,
        }
    }

    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = group.into();
        self
    }

    pub fn without_leading_mark(mut self) -> Self {
        self.leading_mark = false;
        self
    }

    pub fn with_status(mut self, status: ConversationStatus) -> Self {
        self.status = status;
        self
    }

    pub fn with_phase(mut self, phase: f32) -> Self {
        self.phase = phase;
        self
    }

    /// The directory the hover card shows. Empty draws no path line.
    pub fn with_directory(mut self, directory: impl Into<String>) -> Self {
        let directory = directory.into();
        self.directory = (!directory.trim().is_empty()).then_some(directory);
        self
    }

    /// The row's raw RFC3339 update stamp, so the hover card can word its time
    /// the way the web does ("1h ago") while the row keeps the compact label.
    pub fn with_updated_at(mut self, updated_at: impl Into<String>) -> Self {
        let updated_at = updated_at.into();
        self.updated_at = (!updated_at.trim().is_empty()).then_some(updated_at);
        self
    }

    pub fn with_harness(mut self, harness: impl Into<String>) -> Self {
        self.harness = harness.into();
        self
    }

    /// Mark the conversation as routed to a worker. The row then draws exactly
    /// one cloud, immediately after the title; the elapsed timer is unchanged.
    pub fn with_remote(mut self, remote: bool) -> Self {
        self.remote = remote;
        self
    }

    pub fn with_starred(mut self, starred: bool) -> Self {
        self.starred = starred;
        self
    }

    /// Draw the row as archived: muted title, blank leading slot, no resting
    /// pin. The app also leaves the Star and Archive/Unarchive rows out of
    /// [`Self::with_menu_items`] and blocks opening the row.
    pub fn with_archived(mut self, archived: bool) -> Self {
        self.archived = archived;
        self
    }

    /// The tray rows, in order. Replaces the legacy Star/Delete pair; the app
    /// owns every label and whether it is offered (archived rows show no Star,
    /// for example).
    pub fn with_menu_items(mut self, items: Vec<SidebarMenuItem>) -> Self {
        self.menu_items = items;
        self
    }

    /// Append one tray row (see [`Self::with_menu_items`]).
    pub fn with_menu_item(mut self, item: SidebarMenuItem) -> Self {
        self.menu_items.push(item);
        self
    }

    /// The window's height, so a tray opened by a row near the bottom flips
    /// above the row instead of running under the window's edge (0 = unknown,
    /// always opens below).
    pub fn with_viewport_height(mut self, height: f32) -> Self {
        self.viewport_height = height;
        self
    }

    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn with_hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Draw the keyboard focus ring.
    pub fn with_focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    /// Whether the platform's chord modifier is held: the row then shows its
    /// shortcut chip in place of the time and hides its hover actions.
    pub fn with_command_held(mut self, held: bool) -> Self {
        self.command_held = held;
        self
    }

    /// The card's 1-based shortcut digit while Command is held (`1`..=`9` in
    /// visible list order). Values outside `1..=9` draw no chip.
    pub fn with_shortcut_digit(mut self, digit: u8) -> Self {
        self.shortcut_digit = (1..=9).contains(&digit).then_some(digit);
        self
    }

    /// Optional form of [`Self::with_shortcut_digit`] for the app's counter.
    pub fn with_shortcut(mut self, digit: Option<u8>) -> Self {
        self.shortcut_digit = digit.filter(|digit| (1..=9).contains(digit));
        self
    }

    pub fn with_ui(mut self, ui: Rc<RefCell<AgentCardUi>>) -> Self {
        self.ui = ui;
        self
    }

    pub fn with_hover_cell(
        mut self,
        cell: Rc<RefCell<Option<String>>>,
        key: impl Into<String>,
    ) -> Self {
        self.hover_key = Some((cell, key.into()));
        self
    }

    pub fn with_drag(mut self, drag: Rc<RefCell<SidebarDrag>>) -> Self {
        self.drag = Some(drag);
        self
    }

    /// Called on drop with `(source id, target id, after target)`.
    pub fn with_drop_handler<F>(mut self, handler: F) -> Self
    where
        F: FnMut(&str, &str, bool) + 'static,
    {
        self.drop_handler = Some(Rc::new(RefCell::new(handler)));
        self
    }

    pub fn with_on_click<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_click = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_toggle_star<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_toggle_star = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn with_on_delete<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_delete = Some(Rc::new(RefCell::new(callback)));
        self
    }

    /// The hover strip's Archive control (DSH's `ArchiveSessionRowButton`): an
    /// archived row's control is the restore, so the app passes the action that
    /// matches the row's state.
    pub fn with_on_quick_archive<F: FnMut() + 'static>(mut self, callback: F) -> Self {
        self.on_quick_archive = Some(Rc::new(RefCell::new(callback)));
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

impl SidebarSessionRow {
    /// The room the cloud beside a remote title keeps: the glyph and the gap
    /// after the text. A local title gets none, so its clipping is unchanged.
    pub(super) fn title_cloud_slot(&self) -> f32 {
        if self.remote {
            SIDEBAR_CLOUD_SIZE + SIDEBAR_TITLE_CLOUD_GAP
        } else {
            0.0
        }
    }

    /// The trailing cell's width this frame: the resting cluster at rest, the
    /// action strip's reserved width while it is shown. Hover therefore narrows
    /// the title cell exactly as DSH's flex row does (the resting cells drop and
    /// the strip takes their room), while the row stays 32pt and its neighbours
    /// never move.
    pub(super) fn showing_actions(&self) -> bool {
        !self.command_held && (self.hovered || self.ui.borrow().menu_open)
    }

    pub(super) fn trailing_slot(&self) -> f32 {
        if self.command_held {
            if let Some(digit) = self.shortcut_digit {
                return sidebar_shortcut_chip_width(&digit.to_string());
            }
        }
        if self.showing_actions() {
            session_quick_strip_width(self.quick_kinds().len())
        } else {
            trailing_slot_width(&self.time_label, self.status, self.starred)
        }
    }
}

impl SidebarSessionRow {
    /// The glyph box and the hit box of each strip control, left to right. The
    /// glyphs sit inside the reserved strip; the 24pt hit boxes are centred on
    /// them, spilling 4pt into the gaps and never into a neighbour.
    pub(super) fn quick_action_boxes(&self) -> Vec<(SessionQuick, RectF, RectF)> {
        let (Some(origin), Some(size)) = (self.origin, self.size) else {
            return Vec::new();
        };
        if !self.showing_actions() {
            return Vec::new();
        }
        let kinds = self.quick_kinds();
        let count = kinds.len();
        let right = origin.x() + size.x - SIDEBAR_PAINT_INSET - SIDEBAR_ROW_PADDING_END;
        let mut boxes = Vec::with_capacity(count);
        for (index, kind) in kinds.into_iter().enumerate() {
            let from_right = (count - 1 - index) as f32;
            let glyph_x = right
                - SIDEBAR_QUICK_SLOT
                - from_right * (SIDEBAR_QUICK_SLOT + SIDEBAR_SESSION_QUICK_GAP);
            let glyph = rectf(
                glyph_x,
                origin.y() + (size.y - SIDEBAR_LEADING_SLOT_H) / 2.0,
                SIDEBAR_QUICK_SLOT,
                SIDEBAR_LEADING_SLOT_H,
            );
            let hit = rectf(
                glyph_x + (SIDEBAR_QUICK_SLOT - SIDEBAR_SESSION_QUICK_HIT) / 2.0,
                origin.y() + (size.y - SIDEBAR_SESSION_QUICK_HIT) / 2.0,
                SIDEBAR_SESSION_QUICK_HIT,
                SIDEBAR_SESSION_QUICK_HIT,
            );
            boxes.push((kind, glyph, hit));
        }
        boxes
    }
}

impl SidebarSessionRow {
    pub(super) fn tray_bounds(&self) -> Option<RectF> {
        let (origin, size) = (self.origin?, self.size?);
        let tray_size = self.tray_size?;
        self.tray.as_ref()?;
        // Open below the row when the tray fits the window; otherwise flip
        // above it (and clamp to the window) so a row low in the sidebar never
        // opens a tray the user cannot reach. A zero viewport height means
        // "unknown": open below, as before.
        let below = origin.y() + size.y + TRAY_GAP;
        let fits_below =
            self.viewport_height <= 0.0 || below + tray_size.y <= self.viewport_height - 4.0;
        let y = if fits_below {
            below
        } else {
            (origin.y() - TRAY_GAP - tray_size.y).max(4.0)
        };
        let x = (origin.x() + size.x - SIDEBAR_PAINT_INSET - tray_size.x).max(SIDEBAR_PAINT_INSET);
        Some(rectf(x, y, tray_size.x, tray_size.y))
    }

    /// The 4pt corridor between the row and its tray, on whichever side the
    /// tray opened: it stays part of the tray's hit area (and of the open-menu
    /// surface the root view reports), so walking the pointer from the dots down
    /// onto the tray never leaves the menu.
    pub(super) fn tray_corridor(&self) -> Option<RectF> {
        let bounds = self.tray_bounds()?;
        let row_bottom = match (self.origin, self.size) {
            (Some(origin), Some(size)) => origin.y() + size.y,
            _ => bounds.min_y(),
        };
        let (bridge_y, bridge_h) = if bounds.min_y() >= row_bottom {
            (bounds.min_y() - TRAY_GAP, TRAY_GAP)
        } else {
            (bounds.max_y(), TRAY_GAP)
        };
        Some(rectf(bounds.min_x(), bridge_y, bounds.width(), bridge_h))
    }
}

impl SidebarSessionRow {
    /// The dots' hit box, which the registry treats as the tray's anchor: a
    /// press there toggles the tray instead of reading as an outside dismiss.
    pub(super) fn tray_anchor(&self) -> Option<RectF> {
        self.quick_action_boxes()
            .into_iter()
            .find(|(kind, _, _)| *kind == SessionQuick::More)
            .map(|(_, _, hit)| hit)
    }
}

impl SidebarSessionRow {
    /// The live status the row carries in its trailing slot, where the elapsed
    /// time rests: a spinner while a turn runs, an amber dot while the user's
    /// attention is needed (approval/question), red for a failed turn and a
    /// plain dot in the live Appearance accent for one that finished. Idle,
    /// stopped or already-read rows have no status at all, so their slot keeps
    /// the elapsed time.
    pub(super) fn status_cell(&self, app: &AppContext) -> Option<Box<dyn Element>> {
        if self.archived {
            return None;
        }
        match self.status {
            ConversationStatus::Running => Some(
                crate::elements::RunningIndicator::new()
                    .with_size(SIDEBAR_RUNNING_RING)
                    .with_phase(self.phase)
                    .with_color_token(ColorToken::Muted)
                    .finish(),
            ),
            ConversationStatus::Waiting => Some(sidebar_status_dot(ColorToken::Warning, app)),
            ConversationStatus::Error => Some(sidebar_status_dot(ColorToken::Error, app)),
            // 1388: Done is one simple dot in the live Appearance accent, not
            // a success icon or a check.
            ConversationStatus::Success => Some(sidebar_status_dot(ColorToken::Accent, app)),
            ConversationStatus::Stopped | ConversationStatus::Default => None,
        }
    }

    pub(super) fn ensure_root(&mut self, app: &AppContext, title_width: Option<f32>) {
        if self.child.is_some() {
            return;
        }
        let ui = self.ui.borrow();
        let menu_open = ui.menu_open;
        let highlight = ui.highlight;
        drop(ui);

        // The trailing cell is one fixed width in every state: at rest it draws
        // today's cluster plus a spacer up to the slot; hovered and with the
        // tray open it is the action's 16pt layout footprint (the 24pt hit
        // target is painted from `action_bounds` and never participates in
        // layout). Content is therefore always 20pt tall and the row always 32,
        // and the title cell — with its baked ellipsis — never reflows.
        let slot = self.trailing_slot();
        let showing_actions = !self.command_held && (self.hovered || menu_open);
        let trailing: Box<dyn Element> = if let (true, Some(digit)) =
            (self.command_held, self.shortcut_digit)
        {
            // While Command is held the card's trailing cell is the shortcut
            // chip: the time (or status) is replaced, and no action strip is
            // drawn even when the pointer is over the card.
            sidebar_shortcut_chip(&digit.to_string(), app)
        } else if showing_actions {
            // The glyph itself is painted in `paint`, where the pointer's own
            // position is known: Muted at rest, Text while the button is hovered.
            Empty::new()
                .with_size(vec2f(slot, SIDEBAR_LEADING_SLOT_H))
                .finish()
        } else {
            let mut cluster = Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(SIDEBAR_TRAILING_GAP);
            // 1387: the status owns the far-right slot the elapsed time used to
            // hold; a row with nothing to report keeps the time there.
            cluster = match self.status_cell(app) {
                Some(status) => cluster.with_child(status),
                None => cluster.with_child(sidebar_time_text(self.time_label.clone(), app)),
            };
            if self.starred && !self.archived {
                cluster = cluster.with_child(
                    Icon::new(SIDEBAR_ICON_PIN_FILL)
                        .with_size(SIDEBAR_PIN_SIZE)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                );
            }
            let cluster = cluster.finish();
            let gap = (slot - resting_cluster_width(&self.time_label, self.status, self.starred))
                .max(0.0);
            if gap > 0.0 {
                Flex::row()
                    .with_cross_axis_alignment(CrossAxisAlignment::Center)
                    .with_child(
                        Empty::new()
                            .with_size(vec2f(gap, SIDEBAR_LEADING_SLOT_H))
                            .finish(),
                    )
                    .with_child(cluster)
                    .finish()
            } else {
                cluster
            }
        };

        let marquee = {
            let ui = self.ui.borrow();
            self.hovered && ui.marquee_offset > 0.0
        };
        let title_text: Box<dyn Element> = if marquee {
            SidebarMarqueeTitle {
                text: self.title.clone(),
                offset: self.ui.borrow().marquee_offset,
                width: self.title_width,
                size: None,
                origin: None,
            }
            .finish()
        } else {
            Text::new(title_width.map_or_else(
                || self.title.clone(),
                |width| {
                    truncate_with_ellipsis(
                        &self.title,
                        SIDEBAR_TITLE_SIZE,
                        SIDEBAR_TITLE_LINE,
                        width,
                    )
                },
            ))
            .with_font_size(SIDEBAR_TITLE_SIZE)
            .with_line_height(SIDEBAR_TITLE_LINE / SIDEBAR_TITLE_SIZE)
            .with_max_lines(1)
            .with_theme_color(
                if self.archived {
                    ColorToken::Muted
                } else {
                    ColorToken::Text
                },
                app,
            )
            .finish()
        };
        // A remote conversation carries the cloud immediately after its title,
        // in the room the text cell reserved for it. A local title has no icon
        // and no slot, so the cell keeps its old width and clipping point.
        let title: Box<dyn Element> = if self.remote {
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(SIDEBAR_TITLE_CLOUD_GAP)
                .with_child(title_text)
                .with_child(
                    Icon::new(SIDEBAR_ICON_CLOUD)
                        .with_size(SIDEBAR_CLOUD_SIZE)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .finish()
        } else {
            title_text
        };
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center);
        if self.leading_mark {
            // A project's conversation keeps the leading slot's indent so its
            // title lines up under the project's mark; the status itself now
            // lives in the trailing slot. A loose (no-project) conversation
            // drops the slot entirely and reads flush.
            row = row.with_child(
                Empty::new()
                    .with_size(vec2f(SIDEBAR_LEADING_SLOT_W, SIDEBAR_LEADING_SLOT_H))
                    .finish(),
            );
        }
        let row = row
            .with_child(
                Expanded::new(
                    Padding::new(
                        title,
                        EdgeInsets::new(
                            if self.leading_mark {
                                SIDEBAR_LABEL_GAP
                            } else {
                                0.0
                            },
                            0.0,
                            6.0,
                            0.0,
                        ),
                    )
                    .finish(),
                )
                .finish(),
            )
            .with_child(trailing)
            .finish();
        self.child = Some(
            Container::new(row)
                .with_padding(EdgeInsets::new(
                    SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_START,
                    (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0,
                    SIDEBAR_PAINT_INSET + SIDEBAR_ROW_PADDING_END,
                    (SIDEBAR_ROW_HEIGHT - SIDEBAR_LEADING_SLOT_H) / 2.0,
                ))
                .finish(),
        );

        if menu_open {
            let items = self.menu_items();
            let mut rows = Flex::column().with_cross_axis_alignment(CrossAxisAlignment::Stretch);
            for (index, item) in items.iter().enumerate() {
                if index > 0 && item.separator_before {
                    rows = rows.with_child(Box::new(SidebarTraySeparator {
                        size: None,
                        origin: None,
                    }));
                }
                let ui = Rc::clone(&self.ui);
                let run = Rc::clone(&item.run);
                rows =
                    rows.with_child(sidebar_menu_row(app, item, highlight == index, move || {
                        ui.borrow_mut().close_menu();
                        (run.borrow_mut())();
                    }));
            }
            let tray = sidebar_menu_tray(app, rows.finish(), &items);
            self.tray = Some(Rc::new(RefCell::new(tray)));
        }
        if self.ui.borrow().hover_card_open {
            let card_time = self
                .updated_at
                .as_deref()
                .map(sidebar_relative_time_long)
                .unwrap_or_else(|| self.time_label.clone());
            self.hover_card = Some(Rc::new(RefCell::new(sidebar_hover_card(
                app,
                &self.title,
                self.directory.as_deref(),
                &card_time,
                self.status,
                self.archived,
            ))));
        }
    }
}

impl SidebarList {
    pub fn new(child: Box<dyn Element>, drag: Rc<RefCell<SidebarDrag>>) -> Self {
        Self {
            child,
            drag,
            size: None,
            origin: None,
        }
    }
}

impl SidebarList {
    /// Box the wrapper for a parent's child list.
    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}
