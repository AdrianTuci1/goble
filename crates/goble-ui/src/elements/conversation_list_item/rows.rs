use super::*;

pub(super) fn beside_square(row: Box<dyn Element>) -> Box<dyn Element> {
    Padding::new(row, EdgeInsets::new(TEXT_GUTTER, 0.0, 0.0, 0.0)).finish()
}

/// The inset a tray row gives its content. The tray has no horizontal padding
/// of its own, so the band a row paints spans the tray edge to edge; the label
/// keeps the inset the ghost button gave it — the tray's padding plus the
/// control's own horizontal padding.
pub(super) fn menu_row_padding(app: &AppContext) -> EdgeInsets {
    let horizontal = TRAY_PADDING + app.theme.spacing_px(SpacingToken::Md);
    let vertical = app.theme.spacing_px(SpacingToken::Sm);
    EdgeInsets::new(horizontal, vertical, horizontal, vertical)
}

/// The width a DSH sidebar context-menu card takes: its widest row's natural
/// width, held between DSH's 144pt menu minimum and the sidebar's own budget.
/// DSH's `.list` is `width: max-content` between those bounds, so a two-word
/// workspace menu stays narrow while a long session row grows the card.
pub(super) fn sidebar_menu_width(items: &[SidebarMenuItem]) -> f32 {
    let widest = items
        .iter()
        .map(|item| {
            let label = measure_text(
                &item.label,
                SIDEBAR_MENU_LABEL_SIZE,
                SIDEBAR_MENU_LABEL_LINE,
                f32::INFINITY,
            )
            .x;
            SIDEBAR_MENU_ROW_PADDING_X * 2.0
                + SIDEBAR_MENU_ICON_SIZE
                + SIDEBAR_MENU_ICON_GAP
                + label
        })
        .fold(0.0_f32, f32::max);
    (widest + 2.0 * SIDEBAR_MENU_PADDING).clamp(SIDEBAR_MENU_MIN_WIDTH, SIDEBAR_MENU_MAX_WIDTH)
}

/// One row of a DSH sidebar context-menu card: a 14pt leading icon, a 13/20
/// label, a 34pt row band with a 12pt radius, the label in `Text`, the icon in
/// `Muted`, and both in `Error` for a destructive row (DSH's `.danger`). The
/// band's fill is the visible `Selected` step on hover and for the keyboard
/// highlight, DSH's single interactive-hover fill.
pub(super) fn sidebar_menu_row<F>(
    app: &AppContext,
    item: &SidebarMenuItem,
    selected: bool,
    on_activate: F,
) -> Box<dyn Element>
where
    F: FnMut() + 'static,
{
    let (label_ink, icon_ink) = if item.danger {
        (ColorToken::Error, ColorToken::Error)
    } else {
        (ColorToken::Text, ColorToken::Muted)
    };
    let vertical = (SIDEBAR_MENU_ROW_HEIGHT - SIDEBAR_MENU_LABEL_LINE) / 2.0;
    let content = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(SIDEBAR_MENU_ICON_GAP)
        .with_child(
            Icon::new(item.icon)
                .with_size(SIDEBAR_MENU_ICON_SIZE)
                .with_theme_color(icon_ink, app)
                .finish(),
        )
        .with_child(
            Expanded::new(
                Text::new(item.label.clone())
                    .with_font_size(SIDEBAR_MENU_LABEL_SIZE)
                    .with_line_height(SIDEBAR_MENU_LABEL_LINE / SIDEBAR_MENU_LABEL_SIZE)
                    .with_max_lines(1)
                    .with_theme_color(label_ink, app)
                    .finish(),
            )
            .finish(),
        )
        .finish();
    HoverRow::new(content)
        .with_padding(EdgeInsets::new(
            SIDEBAR_MENU_ROW_PADDING_X,
            vertical,
            SIDEBAR_MENU_ROW_PADDING_X,
            vertical,
        ))
        .with_selected(selected)
        .with_hover_token(ColorToken::Selected)
        .with_corner_radius(SIDEBAR_MENU_ROW_RADIUS)
        .with_on_click(on_activate)
        .finish()
}

/// The casing of a DSH sidebar context-menu: the raised surface with a hairline
/// border, the 16pt card radius and the 4pt padding that surrounds the rows.
pub(super) fn sidebar_menu_tray(
    app: &AppContext,
    rows: Box<dyn Element>,
    items: &[SidebarMenuItem],
) -> Box<dyn Element> {
    ConstrainedBox::new(
        Container::new(rows)
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_border(app.theme.color(ColorToken::Border).into())
            .with_corner_radius(SIDEBAR_MENU_RADIUS)
            .with_padding(EdgeInsets::uniform(SIDEBAR_MENU_PADDING))
            .finish(),
    )
    .with_width(sidebar_menu_width(items))
    .finish()
}

/// The hairline between two groups of a DSH sidebar context menu: a 0.5pt rule
/// with 3pt above and below, inset 8pt to the row content (12pt inside the
/// card once the casing's own padding is counted).
pub(super) struct SidebarTraySeparator {
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}

impl SidebarIconButton {
    /// Box the control for a parent's child list.
    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

/// One workspace group row's open-tray state: whether its menu is up and which
/// row the keyboard highlight is on. The app keeps one of these per group so the
/// tray survives the per-frame element rebuild (the session rows' [`AgentCardUi`]
/// is the same contract).

impl SidebarGroupRow {
    /// Whether the tray is up (it stays up while the pointer leaves the row).
    pub(super) fn menu_open(&self) -> bool {
        self.ui.borrow().menu_open
    }

    /// Whether the row is showing its action strip: hover, or the tray it keeps
    /// open after the pointer walked onto the tray (DSH's `menuOpen`).
    pub(super) fn showing_actions(&self) -> bool {
        self.hovered || self.menu_open()
    }

    /// The hover strip's width for this row (0 when it is not shown).
    pub(super) fn strip_width(&self) -> f32 {
        if self.showing_actions() && !self.menu_items.is_empty() {
            sidebar_quick_strip_width(WORKSPACE_QUICK_BUTTONS)
        } else {
            0.0
        }
    }

    /// The glyph box and the hit box of each strip control, left to right. The
    /// glyphs sit inside the strip's reserved width; the 24pt hit boxes are
    /// centred on them, spilling 4pt into the gaps (never into a neighbour).
    pub(super) fn quick_action_boxes(&self) -> Vec<(WorkspaceQuick, RectF, RectF)> {
        let (Some(origin), Some(size)) = (self.origin, self.size) else {
            return Vec::new();
        };
        if !self.showing_actions() {
            return Vec::new();
        }
        let count = WORKSPACE_QUICK_BUTTONS;
        let right = origin.x() + size.x - SIDEBAR_PAINT_INSET - SIDEBAR_ROW_PADDING_END;
        let kinds = [WorkspaceQuick::More, WorkspaceQuick::NewSession];
        let mut boxes = Vec::with_capacity(count);
        for (index, kind) in kinds.into_iter().enumerate() {
            let from_right = (count - 1 - index) as f32;
            let glyph_x =
                right - SIDEBAR_QUICK_SLOT - from_right * (SIDEBAR_QUICK_SLOT + SIDEBAR_QUICK_GAP);
            let glyph = rectf(
                glyph_x,
                origin.y() + (size.y - SIDEBAR_LEADING_SLOT_H) / 2.0,
                SIDEBAR_QUICK_SLOT,
                SIDEBAR_LEADING_SLOT_H,
            );
            let hit = rectf(
                glyph_x + (SIDEBAR_QUICK_SLOT - SIDEBAR_QUICK_HIT) / 2.0,
                origin.y() + (size.y - SIDEBAR_QUICK_HIT) / 2.0,
                SIDEBAR_QUICK_HIT,
                SIDEBAR_QUICK_HIT,
            );
            boxes.push((kind, glyph, hit));
        }
        boxes
    }
}

impl SidebarGroupRow {
    /// The actionable tray row a highlight index lands on (separators are flags
    /// on rows, not rows). [`NO_HIGHLIGHT`] lands on the first row: Enter on a
    /// freshly opened tray runs its first row, as DSH's focused first item does.
    pub(super) fn menu_row(&self, index: usize) -> usize {
        let count = self.menu_items.len();
        if count == 0 || index >= count {
            0
        } else {
            index
        }
    }
}

impl SidebarGroupRow {
    /// The close handle the window's open-menu registry runs: it is the tray's
    /// own close, so Escape, an outside press and another row opening its menu
    /// all land here.
    pub(super) fn tray_close(&self) -> MenuClose {
        let ui = Rc::clone(&self.ui);
        Rc::new(RefCell::new(move || ui.borrow_mut().close_menu()))
    }
}

impl SidebarGroupRow {
    pub(super) fn pointer_on_tray(&self, position: Vector2F) -> bool {
        let Some(bounds) = self.tray_bounds() else {
            return false;
        };
        contains(bounds, position)
            || self
                .tray_corridor()
                .is_some_and(|corridor| contains(corridor, position))
    }

    pub(super) fn menu_takes_event(&self, event: &DispatchedEvent) -> bool {
        match pointer_position(event) {
            None => true,
            Some(position) => self.pointer_on_tray(position),
        }
    }

    /// The tray's keys, answered only while it is open.
    pub(super) fn menu_key(&mut self, event: &DispatchedEvent) -> bool {
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt || !self.menu_open() {
            return false;
        }
        let count = self.menu_items.len();
        if count == 0 {
            return false;
        }
        match key.as_str() {
            "ArrowUp" | "ArrowDown" => {
                let stored = self.ui.borrow().highlight;
                let next = match (key.as_str(), stored >= count) {
                    // Nothing is highlighted yet: Down enters at the first row,
                    // Up enters at the last (DSH's menu walk).
                    ("ArrowDown", true) => 0,
                    ("ArrowUp", true) => count - 1,
                    ("ArrowDown", false) => (stored + 1).min(count - 1),
                    (_, false) => stored.saturating_sub(1),
                    _ => unreachable!(),
                };
                self.ui.borrow_mut().highlight = next;
                true
            }
            "Enter" => {
                let highlighted = self.menu_row(self.ui.borrow().highlight);
                self.run_menu_row(highlighted);
                true
            }
            "Escape" => {
                self.ui.borrow_mut().close_menu();
                true
            }
            _ => false,
        }
    }

    pub(super) fn run_menu_row(&self, index: usize) {
        self.ui.borrow_mut().close_menu();
        if let Some(item) = self.menu_items.get(index) {
            (item.run.borrow_mut())();
        }
    }

    /// Open or close the tray. Opening claims the window's one open menu (which
    /// closes whatever was open) and tells the app, so every other menu it owns
    /// goes away first (DSH's context-menu contract).
    pub(super) fn toggle_menu(&mut self, app: &AppContext) {
        let open = self.menu_open();
        if open {
            // Through the registry, so the dismissal path is the same one
            // Escape and an outside press take.
            app.open_menus.close();
            return;
        }
        if self.menu_items.is_empty() {
            return;
        }
        app.open_menus
            .open(WORKSPACE_TRAY_MENU_ID, self.tray_close());
        if let Some(callback) = self.on_menu_open.clone() {
            (callback.borrow_mut())();
        }
        let mut ui = self.ui.borrow_mut();
        if !ui.menu_open {
            ui.menu_open = true;
            ui.highlight = NO_HIGHLIGHT;
        }
    }
}

impl SidebarActionRow {
    /// Box the row for a parent's child list.
    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl SidebarMenuItem {
    pub fn new(label: impl Into<String>, icon: &'static str, run: impl FnMut() + 'static) -> Self {
        Self {
            label: label.into(),
            icon,
            danger: false,
            separator_before: false,
            run: Rc::new(RefCell::new(run)),
        }
    }

    /// Draw the row as destructive (the error colour).
    pub fn with_danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// Start a new visual group above this row with a hairline.
    pub fn with_separator_before(mut self, separator_before: bool) -> Self {
        self.separator_before = separator_before;
        self
    }
}

/// One session row: leading status slot, title, and a trailing cluster that
/// swaps between the resting cells (harness mark, relative time, pin) and the

impl SidebarSessionRow {
    /// The hover strip's controls, left to right, in DSH's order: the
    /// context-menu trigger, the Archive toggle, then the Pin toggle. A control
    /// whose action the app did not supply is not drawn (DSH's slot list
    /// resolves the same way when access refuses a toggle).
    pub(super) fn quick_kinds(&self) -> Vec<SessionQuick> {
        let mut kinds = vec![SessionQuick::More];
        if self.on_quick_archive.is_some() {
            kinds.push(SessionQuick::Archive);
        }
        if self.on_quick_pin.is_some() && !self.archived {
            kinds.push(SessionQuick::Pin);
        }
        kinds
    }
}

impl SidebarSessionRow {
    /// The tray rows, in their order. The explicit app-supplied list wins; the
    /// legacy callback pair (Star + Delete) is kept for the preview example and
    /// callers that predate the generic menu, with Star offered only on a listed
    /// (non-archived) row.
    pub(super) fn menu_items(&self) -> Vec<SidebarMenuItem> {
        if !self.menu_items.is_empty() {
            return self.menu_items.clone();
        }
        let mut items = Vec::new();
        if let Some(on_toggle_star) = self.on_toggle_star.clone() {
            if !self.archived {
                let starred = self.starred;
                items.push(SidebarMenuItem::new(
                    if starred { "Unstar" } else { "Star" },
                    if starred {
                        SIDEBAR_ICON_PIN_FILL
                    } else {
                        SIDEBAR_ICON_PIN_OUTLINE
                    },
                    move || (on_toggle_star.borrow_mut())(),
                ));
            }
        }
        if let Some(on_delete) = self.on_delete.clone() {
            items.push(
                SidebarMenuItem::new("Delete conversation", "trash-02", move || {
                    (on_delete.borrow_mut())()
                })
                .with_danger(true),
            );
        }
        items
    }

    /// The actionable row a highlight index lands on (all tray rows are
    /// actionable; separators are flags on them, not rows).
    pub(super) fn menu_row(&self, index: usize) -> usize {
        let count = self.menu_items().len();
        if count == 0 || index >= count {
            0
        } else {
            index
        }
    }
}

impl SidebarSessionRow {
    /// The close handle the window's open-menu registry runs when another menu
    /// opens, Escape is pressed, or a press lands outside: it is the tray's own
    /// close, so every dismissal path lands here.
    pub(super) fn tray_close(&self) -> MenuClose {
        let ui = Rc::clone(&self.ui);
        Rc::new(RefCell::new(move || ui.borrow_mut().close_menu()))
    }
}

impl SidebarSessionRow {
    pub(super) fn pointer_on_tray(&self, position: Vector2F) -> bool {
        let Some(bounds) = self.tray_bounds() else {
            return false;
        };
        contains(bounds, position)
            || self
                .tray_corridor()
                .is_some_and(|corridor| contains(corridor, position))
    }

    pub(super) fn menu_takes_event(&self, event: &DispatchedEvent) -> bool {
        match pointer_position(event) {
            None => true,
            Some(position) => self.pointer_on_tray(position),
        }
    }

    /// The tray's keys, answered only while it is open.
    pub(super) fn menu_key(&mut self, event: &DispatchedEvent) -> bool {
        let DispatchedEvent::KeyDown { key, modifiers } = event else {
            return false;
        };
        if modifiers.command || modifiers.ctrl || modifiers.alt || !self.ui.borrow().menu_open {
            return false;
        }
        let count = self.menu_items().len();
        if count == 0 {
            return false;
        }
        match key.as_str() {
            "ArrowUp" | "ArrowDown" => {
                let stored = self.ui.borrow().highlight;
                let next = match (key.as_str(), stored >= count) {
                    // Nothing is highlighted yet: Down enters at the first row,
                    // Up enters at the last (DSH's menu walk).
                    ("ArrowDown", true) => 0,
                    ("ArrowUp", true) => count - 1,
                    ("ArrowDown", false) => (stored + 1).min(count - 1),
                    (_, false) => stored.saturating_sub(1),
                    _ => unreachable!(),
                };
                self.ui.borrow_mut().highlight = next;
                true
            }
            "Enter" => {
                let highlighted = self.menu_row(self.ui.borrow().highlight);
                self.run_menu_row(highlighted);
                true
            }
            "Escape" => {
                self.ui.borrow_mut().close_menu();
                true
            }
            _ => false,
        }
    }

    pub(super) fn run_menu_row(&self, index: usize) {
        self.ui.borrow_mut().close_menu();
        let items = self.menu_items();
        if let Some(item) = items.get(index) {
            (item.run.borrow_mut())();
        }
    }
}

impl SidebarSessionRow {
    /// Box the row for a parent's child list.
    pub fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl SidebarSessionRow {
    /// The drag half of `dispatch_event`. Returns `Some(true)` when the event
    /// was consumed by the gesture, `None` when it should fall through to the
    /// row's own click handling.
    pub(super) fn handle_drag(
        &self,
        event: &DispatchedEvent,
        bounds: RectF,
        drag: &Rc<RefCell<SidebarDrag>>,
        app: &AppContext,
    ) -> Option<bool> {
        // Archived conversations are history, not reorderable rows (DSH gates
        // `draggable` on `!row.archived`): the press never arms a reorder.
        if self.archived {
            return None;
        }
        match event {
            DispatchedEvent::MouseDown { position, .. } if contains(bounds, *position) => {
                let mut state = drag.borrow_mut();
                if !state.active {
                    state.press = Some(SidebarDragPress {
                        id: self.id.clone(),
                        group: self.group.clone(),
                        at: *position,
                    });
                }
                None
            }
            DispatchedEvent::MouseMove { position } => {
                let mut state = drag.borrow_mut();
                let Some(press) = state.press.clone() else {
                    return None;
                };
                if press.id != self.id || !app.pointer_down.get() {
                    return None;
                }
                let dx = position.x - press.at.x;
                let dy = position.y - press.at.y;
                if !state.active && (dx * dx + dy * dy).sqrt() > 4.0 {
                    state.active = true;
                }
                if state.active && contains(bounds, *position) {
                    let origin = self.origin?;
                    let size = self.size?;
                    let after = position.y > origin.y() + size.y / 2.0;
                    state.marker = Some((self.id.clone(), after));
                    return Some(false);
                }
                None
            }
            DispatchedEvent::MouseUp { position, .. } => {
                let mut state = drag.borrow_mut();
                if state.active {
                    if contains(bounds, *position) {
                        let source = state
                            .press
                            .as_ref()
                            .map(|press| press.id.clone())
                            .unwrap_or_default();
                        let after = position.y
                            > self.origin.unwrap_or_default().y()
                                + self.size.unwrap_or_default().y / 2.0;
                        if let Some(handler) = self.drop_handler.as_ref() {
                            (handler.borrow_mut())(&source, &self.id, after);
                        }
                        state.clear();
                        return Some(true);
                    }
                    return None;
                }
                if state
                    .press
                    .as_ref()
                    .is_some_and(|press| press.id == self.id)
                {
                    state.press = None;
                }
                None
            }
            _ => None,
        }
    }
}

pub(super) fn pointer_position(event: &DispatchedEvent) -> Option<Vector2F> {
    match event {
        DispatchedEvent::MouseDown { position, .. }
        | DispatchedEvent::MouseUp { position, .. }
        | DispatchedEvent::MouseMove { position } => Some(*position),
        _ => None,
    }
}

pub(super) fn pointer_inside(event: &DispatchedEvent, bounds: RectF) -> bool {
    pointer_position(event).is_some_and(|position| contains(bounds, position))
}

/// Replace a leading home directory with `~`, so a hover card's path reads like
/// the rest of the desktop's paths.
pub(super) fn abbreviate_home(path: &str) -> String {
    if let Some(home) = std::env::var_os("HOME") {
        let home = home.to_string_lossy();
        if !home.is_empty() {
            if let Some(rest) = path.strip_prefix(home.as_ref()) {
                return format!("~{rest}");
            }
        }
    }
    path.to_string()
}
