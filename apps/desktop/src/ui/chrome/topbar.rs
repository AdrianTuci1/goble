use super::controls::{build_overview_popover_content, OverviewPopover, TopLayer};
use super::pills::{truncate_label, AnchorProbe, TabStripScroller};
use super::*;
use crate::ui::{AppTab, Pane, SplitDir};

/// The leading controls' small left inset on Linux/Windows (where no native
/// traffic lights occupy the edge). macOS keeps zero here because the traffic
/// band already includes its entire reserved inset.
#[cfg(target_os = "macos")]
const LEADING_SECTION_LEFT_PADDING: f32 = 0.0;
#[cfg(not(target_os = "macos"))]
const LEADING_SECTION_LEFT_PADDING: f32 = SIDE_SECTION_PADDING;

pub(super) fn glyph(app: &AppContext, name: &'static str) -> Box<dyn Element> {
    // The topbar's primary-ink controls (search, Overview, panel toggles).
    Icon::new(name)
        .with_size(CONTROL_ICON_SIZE)
        .with_theme_color(ColorToken::Text, app)
        .finish()
}

fn small_button(
    app: &AppContext,
    name: &'static str,
    tip: &'static str,
    ink: ColorToken,
) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(
            Icon::new(name)
                .with_size(SMALL_ICON_SIZE)
                .with_theme_color(ink, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

pub(super) fn button_small(
    app: &AppContext,
    name: &'static str,
    tip: &'static str,
) -> Box<dyn Element> {
    small_button(app, name, tip, ColorToken::Text)
}

/// The general topbar's More actions control: the lucide vertical ellipsis in
/// muted ink, the same 13.2 pt optical size as Overview beside it.
pub(super) fn muted_button(
    app: &AppContext,
    name: &'static str,
    tip: &'static str,
) -> Box<dyn Element> {
    small_button(app, name, tip, ColorToken::Muted)
}

pub(super) fn button_click<F: FnMut() + 'static>(
    app: &AppContext,
    name: &'static str,
    tip: &'static str,
    action: F,
) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(glyph(app, name))
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(action)
            .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

/// A split-right pane's close control in the general topbar. It focuses the
/// pane it names before closing it, so the action closes exactly that pane even
/// when the keyboard focus was in the other one.
pub(super) fn close_pane_button(
    app: &AppContext,
    actions: &UiActions,
    pane_id: u64,
) -> Box<dyn Element> {
    let activate = actions.on_pane_activate.clone();
    let close = actions.on_close_pane.clone();
    Tooltip::new(
        TopbarButton::new(
            Icon::new("x")
                .with_size(CONTROL_ICON_SIZE)
                .with_theme_color(ColorToken::Muted, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .with_on_click(move || {
            (activate.borrow_mut())(pane_id);
            (close.borrow_mut())();
        })
        .finish(),
        "Close pane",
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

/// The split a split-right puts in the general topbar: two side-by-side leaves
/// with one X each, and the ratio that places the boundary. Only the plain
/// two-leaf split right is handled here; nested trees keep their per-pane
/// headers' own controls.
#[derive(Clone, Copy)]
pub(super) struct TopbarPaneSplit {
    pub(super) first: u64,
    pub(super) second: u64,
    pub(super) ratio: f32,
}

pub(super) fn topbar_pane_split(state: &UiSnapshot) -> Option<TopbarPaneSplit> {
    if state.current_tab != AppTab::Chat
        || state.maximized_pane.is_some()
        || state.responsive.focused_only
    {
        return None;
    }
    let space = state.spaces.get(state.active_space)?;
    let Pane::Split {
        dir: SplitDir::Horizontal,
        ratio,
        first,
        second,
        ..
    } = &space.root
    else {
        return None;
    };
    if first.leaf_count() != 1 || second.leaf_count() != 1 {
        return None;
    }
    Some(TopbarPaneSplit {
        first: first.first_leaf_id(),
        second: second.first_leaf_id(),
        ratio: *ratio,
    })
}

/// Mirror the body's workspace-sheet geometry exactly: the sidebar's animated
/// column plus the shell margin's left inset is the sheet's origin, and the
/// remaining width minus the trailing `WORKSPACE_MARGIN` is the sheet width.
/// The side panel's split (and its hairline) is laid out inside this sheet, so
/// the chrome row uses the same numbers to place its separator on the body's
/// boundary — including when the sidebar is hidden (the sheet then starts at
/// the shell's left margin instead of the window edge).
fn body_workspace_geometry(state: &UiSnapshot, window_width: f32) -> (f32, f32) {
    let sidebar_fraction = if !state.responsive.sidebar_collapsed
        && (state.sidebar_visible || state.sidebar_fraction > 0.0)
    {
        state.sidebar_fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let sidebar_shown = sidebar_fraction > 0.001;
    let column_width = if sidebar_shown {
        state.sidebar_width * sidebar_fraction
    } else {
        0.0
    };
    let left_inset =
        crate::ui::shell::WORKSPACE_MARGIN * (1.0 - sidebar_fraction);
    let sheet_left = column_width + left_inset;
    let sheet_width = (window_width
        - column_width
        - left_inset
        - crate::ui::shell::WORKSPACE_MARGIN)
        .max(0.0);
    (sheet_left, sheet_width)
}

/// The side panel body's leading boundary (where its 1 px hairline/split sits)
/// for this frame's window width. Mirrors `SideSplitLayout` inside the body's
/// workspace sheet.
fn body_side_panel_boundary(state: &UiSnapshot, window_width: f32) -> f32 {
    let (sheet_left, sheet_width) = body_workspace_geometry(state, window_width);
    let side_width = sheet_width
        * crate::ui::build::resolved_side_split_ratio(state.side_split_ratio, sheet_width)
        * state.side_panel_fraction.clamp(0.0, 1.0);
    sheet_left + sheet_width - side_width
}

/// The general chrome row, partitioned left to right: the sidebar section
/// (lights, sidebar toggle and navigation), the main section (the active
/// conversation name, More and the side-panel toggle), and — while the side
/// panel is open — the side-panel section (its tab chips, add-tab and panel
/// controls). On Linux/Windows the dedicated title bar above owns the real
/// window buttons, so this row keeps the full width and every section boundary
/// still matches the body below it.
pub fn build_chrome_row(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
) -> Box<dyn Element> {
    // Remote SSH windows tint only the sidebar/topbar chrome; content surfaces
    // keep the plain content tokens.
    let chrome_surface = crate::ui::remote_tint::chrome_surface(app, state);
    // The body's first column is the sidebar when it is shown; the strip's first
    // section takes exactly that width so the rule falls on the same boundary.
    // With the sidebar retracted the section shrinks to its controls, and the
    // main section starts immediately after them.
    let sidebar_shown = state.responsive.sidebar_shown(state.sidebar_visible);
    let sidebar_width = if sidebar_shown {
        state.sidebar_width
    } else {
        sidebar_controls_width()
    };

    // A split-right and the side panel never coexist: while the panel owns the
    // trailing column it draws its own section, and the two pane Xs are only
    // shown once the split owns that column.
    let panel_open_for_split = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
    let pane_split = topbar_pane_split(state).filter(|_| !panel_open_for_split);

    // `traffic_lights` owns the whole leading band (the reserved inset plus the
    // lights' width), so the sidebar toggle and every nav control after it start
    // past the lights instead of underneath them. The nav controls live in their
    // own top-padded group: they center in the content band, while the lights
    // center on the full bar.
    let mut controls = Flex::row()
        .with_main_axis_size(MainAxisSize::Min)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(CONTROL_SPACING);
    let on_sidebar = actions.on_toggle_sidebar.clone();
    let sidebar_open = state.sidebar_visible;
    // Q: DSH's panel-left artwork, lit while the sidebar is open and muted
    // while closed (the same glyph carries both states).
    let sidebar_button = Tooltip::new(
        TopbarButton::new(
            Icon::new(if sidebar_open {
                "panel-left-filled"
            } else {
                "panel-left-outline"
            })
            .with_size(CONTROL_ICON_SIZE)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .with_on_click(move || (on_sidebar.borrow_mut())())
        .finish(),
        if sidebar_open {
            "Hide sidebar"
        } else {
            "Show sidebar"
        },
    )
    .with_position(TooltipPosition::Below)
    .finish();
    controls = controls.with_child(sidebar_button);
    // 772: per-window conversation/view history.
    let back = actions.on_nav_back.clone();
    let back_glyph = Icon::new("arrow-left")
        .with_size(ARROW_ICON_SIZE)
        .with_theme_color(
            if state.can_nav_back {
                ColorToken::Text
            } else {
                ColorToken::Muted
            },
            app,
        )
        .finish();
    controls = controls.with_child(
        Tooltip::new(
            TopbarButton::new(back_glyph)
                .with_size(CONTROL_BUTTON_SIZE)
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_disabled(!state.can_nav_back)
                .with_on_click(move || (back.borrow_mut())())
                .finish(),
            "Back",
        )
        .with_position(TooltipPosition::Below)
        .finish(),
    );
    let forward = actions.on_nav_forward.clone();
    let forward_glyph = Icon::new("arrow-right")
        .with_size(ARROW_ICON_SIZE)
        .with_theme_color(
            if state.can_nav_forward {
                ColorToken::Text
            } else {
                ColorToken::Muted
            },
            app,
        )
        .finish();
    controls = controls.with_child(
        Tooltip::new(
            TopbarButton::new(forward_glyph)
                .with_size(CONTROL_BUTTON_SIZE)
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_disabled(!state.can_nav_forward)
                .with_on_click(move || (forward.borrow_mut())())
                .finish(),
            "Forward",
        )
        .with_position(TooltipPosition::Below)
        .finish(),
    );
    let on_search = actions.on_spotlight.clone();
    controls = controls.with_child(
        Tooltip::new(
            TopbarButton::new(glyph(app, "search"))
                .with_size(CONTROL_BUTTON_SIZE)
                .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
                .with_on_click(move || {
                    (on_search.borrow_mut())(crate::ui::spotlight::SpotlightAction::Open)
                })
                .finish(),
            "Search",
        )
        .with_position(TooltipPosition::Below)
        .finish(),
    );
    let controls = Container::new(controls.finish())
        .with_padding(EdgeInsets::new(
            LEADING_SECTION_LEFT_PADDING,
            SECTION_TOP_PADDING,
            0.0,
            SECTION_VERTICAL_PADDING,
        ))
        .finish();
    let mut leading_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(CONTROL_SPACING);
    // macOS keeps the reserved band for the real OS-drawn traffic lights;
    // Linux/Windows have no lights at the leading edge (the real window
    // controls live at the far right), so the sidebar toggle starts at the
    // row's small leading inset.
    #[cfg(target_os = "macos")]
    {
        leading_row = leading_row.with_child(traffic_lights(app));
    }
    leading_row = leading_row.with_child(controls);
    let leading = ConstrainedBox::new(leading_row.finish())
        .with_width(sidebar_width)
        .finish();

    // The main section names the active conversation in a rounded pill (V).
    // Clicking it turns the same pill into an inline editor; the modal rename
    // surface is suppressed for this inline mode.
    let selected_id = state.selected_id.clone();
    let inline_rename = state
        .sidebar_rename
        .as_ref()
        .filter(|rename| rename.inline && Some(&rename.id) == selected_id.as_ref());
    let title: Box<dyn Element> = if let Some(rename) = inline_rename {
        let on_change = actions.on_session_rename_draft.clone();
        let on_submit = actions.on_session_rename_commit.clone();
        let on_cancel = actions.on_session_rename_cancel.clone();
        let on_blur = actions.on_session_rename_commit.clone();
        let on_caret = actions.on_session_rename_caret.clone();
        // Editing keeps the title's exact footprint: no input frame, surface
        // or border — the bare text line is drawn in place, with only the
        // caret appearing to show that it is editable.
        let input = TextInput::new()
            .with_value(rename.draft.clone())
            .with_placeholder("Conversation name")
            .with_focused(rename.focused)
            .with_select_all(rename.select_all)
            .with_plain(true)
            // Fill exactly the narrowed editor box, but keep the value on one
            // natural-width line inside it: the line scrolls/clips rather
            // than wrapping to a second row or painting under More.
            .with_full_width(true)
            .with_line_scroll(true)
            .with_caret(rename.caret)
            .with_scroll(rename.scroll)
            .with_font_size(14.5)
            .with_font_weight(FontWeight::Regular)
            .with_on_change(move |value| (on_change.borrow_mut())(value))
            .with_on_caret_change(move |caret, scroll, select_all| {
                (on_caret.borrow_mut())(caret, scroll, select_all)
            })
            .with_on_submit(move || (on_submit.borrow_mut())())
            .with_on_focus_change(move |focused| {
                if !focused {
                    (on_blur.borrow_mut())();
                }
            })
            .finish();
        // Exactly the resting pill's box: same 10 pt side padding, same 26 pt
        // height, no vertical padding of its own, so the text does not move or
        // resize when editing starts.
        let editor = Container::new(input)
            .with_padding(EdgeInsets::new(10.0, 1.5, 10.0, 0.0))
            .finish();
        let panel_open_now = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
        let controls = if !state.active_conversation_empty {
            2 + usize::from(!panel_open_now)
        } else {
            0
        };
        let update_w = if state.update.available.is_some() || state.update.ready_version.is_some() {
            110.0
        } else {
            0.0
        };
        let reserved = controls as f32 * CONTROL_BUTTON_SIZE
            + (controls as f32 + 1.0) * CONTROL_SPACING
            + update_w
            + 12.0;
        // The editor uses the SAME narrowed box and the SAME visible width as
        // the resting pill: the truncated label plus its 10 pt insets. At a
        // narrow width it must not jump to a wide minimum.
        let known_width = state.window_size.x > 0.0;
        let box_max = if known_width {
            (state.window_size.x - sidebar_width - reserved).max(40.0)
        } else {
            10_000.0
        };
        let max_chars = if known_width {
            (box_max / 8.5).floor() as usize
        } else {
            64
        };
        let shown = if max_chars < 4 {
            String::new()
        } else {
            truncate_label(&rename.draft, max_chars)
        };
        let natural_width = if shown.is_empty() {
            20.0
        } else {
            advance_width(&shown, 14.5, FontWeight::Regular, FontFamily::System, false) + 20.0
        };
        let editor_width = natural_width.min(box_max);
        let editor = ConstrainedBox::new(editor)
            .with_width(editor_width)
            .with_height(26.0)
            .finish();
        let key = actions.on_session_rename_commit.clone();
        let cancel = actions.on_session_rename_cancel.clone();
        KeyHandler::new(editor, move |pressed, modifiers| {
            if modifiers.command || modifiers.ctrl || modifiers.alt {
                return false;
            }
            match pressed {
                "Enter" => {
                    (key.borrow_mut())();
                    true
                }
                "Escape" => {
                    (cancel.borrow_mut())();
                    true
                }
                _ => false,
            }
        })
        .finish()
    } else {
        let name = active_conversation_name(state);
        let on_start = actions.on_inline_title_rename.clone();
        let id = selected_id.clone().unwrap_or_default();
        // The title gets only the width the trailing controls leave it; it
        // truncates (and then disappears) before it could run under them.
        let panel_open_now = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
        let mut controls = if pane_split.is_some() {
            // The split keeps the global More and Overview in panel 1 and adds
            // its own X; the secondary pane's section holds its X at the end.
            usize::from(!state.active_conversation_empty) * 2 + 1
        } else if !state.active_conversation_empty {
            2 + usize::from(!panel_open_now)
        } else {
            0
        };
        let update_w = if state.update.available.is_some() || state.update.ready_version.is_some() {
            110.0
        } else {
            0.0
        };
        // Only the controls' own boxes plus the normal control gap and one
        // margin: the title may run right up to the row, like the icons do.
        let reserved = controls as f32 * CONTROL_BUTTON_SIZE
            + (controls as f32 + 1.0) * CONTROL_SPACING
            + update_w
            + 12.0;
        let known_width = state.window_size.x > 0.0;
        let box_max = if known_width {
            (state.window_size.x - sidebar_width - reserved).max(40.0)
        } else {
            10_000.0
        };
        let max_chars = if known_width {
            (box_max / 8.5).floor() as usize
        } else {
            64
        };
        let label_text = if max_chars < 4 {
            String::new()
        } else {
            truncate_label(&name, max_chars)
        };
        // The same measured visible width the inline editor uses, so entering
        // edit mode does not move the text or resize the box.
        let pill_width = if label_text.is_empty() {
            20.0
        } else {
            advance_width(
                &label_text,
                14.5,
                FontWeight::Regular,
                FontFamily::System,
                false,
            ) + 20.0
        }
        .min(box_max);
        let label: Box<dyn Element> = if label_text.is_empty() {
            Empty::new().finish()
        } else {
            Clipped::new(
                Text::new(label_text)
                    .with_font_size(14.5)
                    .with_weight(FontWeight::Regular)
                    .with_theme_color(ColorToken::Text, app)
                    .with_max_lines(1)
                    .finish(),
            )
            .finish()
        };
        // No chip at rest: the title is plain text and the rounded band only
        // appears under the pointer (where the tooltip names the action).
        let pill = HoverRow::new(label)
            .with_fill_width()
            .with_hover_token(ColorToken::Selected)
            // Same total vertical padding: the text sits 3px higher inside the
            // pill without changing the pill's box.
            // The pill stretches to the More chip; the text keeps the same
            // small inset on both sides.
            .with_padding(EdgeInsets::new(10.0, 5.0, 10.0, 7.0))
            .with_corner_radius(6.0)
            .with_on_click(move || (on_start.borrow_mut())(id.clone()))
            .finish();
        // No Tooltip wrapper here: a tooltip lays its child out at its natural
        // width, which would stop the pill short of the More chip. The whole
        // stretched pill remains the click target.
        // Natural width, capped at the space the trailing controls leave: on a
        // narrow window the pill shrinks (and its label clips) instead of
        // running under the buttons.
        let pill = ConstrainedBox::new(pill)
            .with_width(pill_width)
            .with_height(26.0)
            .finish();
        Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(pill)
            .finish()
    };
    let on_rename = actions.on_inline_title_rename.clone();
    let on_archive = actions.on_archive_conversation.clone();
    let on_copy = actions.on_copy_conversation_id.clone();
    let on_pin = actions.on_toggle_star.clone();
    let on_split_right = actions.on_split_right.clone();
    let on_split_down = actions.on_split_down.clone();
    let on_close = actions.on_close_pane.clone();
    let on_create = actions.on_create_submit.clone();
    let selected = state.selected_id.clone().unwrap_or_default();
    let pinned = state
        .conversations
        .iter()
        .find(|entry| entry.id == selected)
        .is_some_and(|entry| entry.starred);
    let pin_label = if pinned { "Unpin" } else { "Pin" };
    let id = selected.clone();
    let close_id = selected.clone();
    // The top level keeps only leaf actions and the two rows that open
    // flyouts; their options live in the flyout, not inline (DSH's behaviour).
    let entry = state
        .conversations
        .iter()
        .find(|entry| entry.id == selected)
        .cloned();
    let conversation_name = entry
        .as_ref()
        .map(|entry| entry.name.clone())
        .unwrap_or_default();
    let project_name = entry
        .as_ref()
        .map(|entry| {
            if !entry.folder.trim().is_empty() {
                entry.folder.clone()
            } else {
                std::path::Path::new(&entry.directory)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default()
            }
        })
        .unwrap_or_default();
    let copy_value = actions.on_copy_menu_value.clone();
    let copy_split_right = on_split_right.clone();
    let copy_split_down = on_split_down.clone();
    let copy_create = on_create.clone();
    let copy_name_action = copy_value.clone();
    let copy_id_action = copy_value.clone();
    let copy_project_action = copy_value;
    let name_for_copy = conversation_name.clone();
    let id_for_copy = selected.clone();
    let project_for_copy = project_name.clone();
    let split_children = vec![
        PopupMenuItem::new("Split right")
            .with_shortcut("⌘ Space")
            .with_on_select(move || (copy_split_right.borrow_mut())()),
        PopupMenuItem::new("Split down")
            .with_shortcut("⌘ ⇧ D")
            .with_on_select(move || (copy_split_down.borrow_mut())()),
        PopupMenuItem::new("Replace with new").with_on_select(move || (copy_create.borrow_mut())()),
    ];
    let mut name_item = PopupMenuItem::new("Conversation name").with_on_select(move || {
        (copy_name_action.borrow_mut())("Conversation name".to_string(), name_for_copy.clone())
    });
    if conversation_name.trim().is_empty() {
        name_item = name_item.disabled();
    }
    let id_available = !id_for_copy.trim().is_empty();
    let mut id_item = PopupMenuItem::new("Conversation id").with_on_select(move || {
        (copy_id_action.borrow_mut())("Conversation id".to_string(), id_for_copy.clone())
    });
    if !id_available {
        id_item = id_item.disabled();
    }
    let mut project_item = PopupMenuItem::new("Project name").with_on_select(move || {
        (copy_project_action.borrow_mut())("Project name".to_string(), project_for_copy.clone())
    });
    if project_name.trim().is_empty() {
        project_item = project_item.disabled();
    }
    let copy_children = vec![name_item, id_item, project_item];
    let more_items = vec![
        PopupMenuItem::new("Rename")
            .with_icon("pencil")
            .with_shortcut("⌘ R"),
        PopupMenuItem::new(pin_label).with_icon("pin"),
        PopupMenuItem::new("Archive")
            .with_icon("archive-arrow-down")
            .with_shortcut("⌘ ⇧ A"),
        PopupMenuItem::new("Split")
            .with_icon("square-split-horizontal")
            .with_children(split_children)
            .with_separator_before(),
        PopupMenuItem::new("Copy")
            .with_icon("files")
            .with_children(copy_children),
        PopupMenuItem::new("Close pane").with_separator_before(),
    ];
    let (submenu_index, submenu_highlight, submenu_keyboard) = more_submenu_state();
    let more = PopupMenu::new(muted_button(app, "ellipsis-vertical", "More"), more_items)
        .with_open(state.chrome_more_open.clone())
        .with_position(PopupMenuPosition::BelowEnd)
        .with_max_height(popover::max_height(state.window_size.y))
        .with_window_width(state.window_size.x)
        .with_submenu_state(submenu_index, submenu_highlight, submenu_keyboard)
        .with_on_select(move |index| match index {
            0 => (on_rename.borrow_mut())(id.clone()),
            1 => (on_pin.borrow_mut())(id.clone()),
            2 => (on_archive.borrow_mut())(close_id.clone()),
            3 => (on_close.borrow_mut())(),
            _ => {}
        })
        .finish();
    // The panel must not be covered by the panes painted after the chrome.
    let mut more = Some(TopLayer::new(more).finish());
    // The panel section stays while the width transition is still landing, so
    // an opening/closing panel does not pop its own topbar before the sheet
    // has finished travelling.
    let panel_open = state.right_sidebar_open || state.side_panel_fraction > 0.0001;
    let panel_maximized = state.right_sidebar_open && state.side_panel_maximized;

    // Panel 1's trailing controls are the More menu and the Overview popover
    // only. Maximize/collapse and the side-panel toggle moved into panel 2's
    // section below (the panel's own section owns its window controls).
    let overview_anchor = Rc::new(RefCell::new(None::<RectF>));
    let overview_open = state.chrome_overview_open.clone();
    let overview_active = *overview_open.borrow();
    let toggle_overview = overview_open.clone();
    let overview_button = Tooltip::new(
        TopbarButton::new(
            Icon::new("overview")
                .with_size(SMALL_ICON_SIZE)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .with_active(overview_active)
        .with_on_click(move || {
            let mut open = toggle_overview.borrow_mut();
            *open = !*open;
        })
        .finish(),
        "Overview",
    )
    .with_position(TooltipPosition::Below)
    .finish();
    let overview_button = AnchorProbe::new(overview_button, overview_anchor.clone()).finish();

    // Panel 1 always keeps its trailing controls — the 3-dot More menu and the
    // Overview launcher — whether the side panel is open or not: the agent's
    // own topbar must never lose them.
    let title_row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(8.0)
        .with_child(title);
    let mut main_section = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(CONTROL_SPACING)
        .with_child(Expanded::new(title_row.finish()).finish());
    // The update offer sits first in the trailing group, before More/Overview:
    // a compact accent pill with equal space above and below its label, shown
    // only when an update is actually available.
    if state.update.available.is_some() || state.update.ready_version.is_some() {
        let dispatch = actions.settings.dispatch.clone();
        let label = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(6.0)
            .with_child(
                Text::new("Update now")
                    .with_font_size(12.0)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Icon::new("download")
                    .with_size(14.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .finish();
        // The live accent (a custom one from Settings, else the preset's own
        // accent), not the neutral UI token.
        let accent = app.theme.custom_accent.unwrap_or_else(|| {
            // Appearance's default Accent channel is #2f71e3; the neutral
            // built-in accent is not what the page shows for an unset accent.
            let base = app.theme.accent.color();
            if base == goble_ui::ColorU::hex(0x9a9a9a) {
                goble_ui::ColorU::hex(0x2f71e3)
            } else {
                base
            }
        });
        let pill = Container::new(label)
            .with_background(Fill::Solid(accent))
            .with_corner_radius(12.0)
            .with_padding(EdgeInsets::new(10.0, 3.0, 10.0, 3.0))
            .finish();
        let hover = accent.mix(&app.theme.color(ColorToken::Text), 0.18);
        let update = HoverRow::new(pill)
            .with_padding(EdgeInsets::default())
            .with_corner_radius(12.0)
            .with_hover_color(hover)
            .with_on_click(move || {
                (dispatch.borrow_mut())(crate::ui::settings::state::SettingsAction::InstallUpdate)
            })
            .finish();
        main_section = main_section.with_child(update);
    }
    // Panel 1's trailing controls are always its own two icons — the More menu
    // and the Overview launcher — whether the side panel is open or closed.
    // An empty conversation is the welcome surface: it carries no More,
    // Overview or panel launchers in the general topbar.
    if !state.active_conversation_empty {
        main_section = main_section
            .with_child(more.take().expect("the More menu"))
            .with_child(overview_button);
    }
    // Split-right: panel 1's own X closes the main pane and keeps the other.
    if let Some(split) = pane_split {
        main_section = main_section.with_child(close_pane_button(app, actions, split.first));
    }
    // Panel 1 keeps the control that OPENS the side panel: with the panel
    // closed nothing in the strip could bring it back (the close control lives
    // in panel 2's section, which is only built while the panel is open). A
    // split-right replaces that panel, so its column carries the pane Xs
    // instead of a side-panel launcher.
    if !panel_open && pane_split.is_none() && !state.active_conversation_empty {
        let on_open = actions.on_toggle_right_sidebar.clone();
        let open_button = Tooltip::new(
            TopbarButton::new(
                Icon::new("panel-right-outline")
                    .with_size(CONTROL_ICON_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(move || (on_open.borrow_mut())())
            .finish(),
            "Open side panel",
        )
        .with_position(TooltipPosition::Below)
        .finish();
        main_section = main_section.with_child(open_button);
    }
    let main_section = main_section.finish();
    let main_section = Container::new(main_section)
        .with_padding(EdgeInsets::new(
            MAIN_SECTION_LEFT_PADDING,
            SECTION_TOP_PADDING,
            MAIN_SECTION_RIGHT_PADDING,
            SECTION_VERTICAL_PADDING,
        ))
        .finish();

    // The title starts at its panel's own left edge: the separator that
    // used to sit between the sidebar section and the main section is gone.
    let mut strip = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_child(leading);
    // No rule between the sidebar and the conversation title (owner): the
    // sheet and the title's own gap do the separating.
    let _ = sidebar_shown;
    // 771: Automations/Customizations only hide the CONTENT topbar. The
    // sidebar column's own strip (traffic lights, nav, search) stays.
    if state.automations_open || state.customizations_open {
        // 771: only the sidebar-width strip is chrome. The rest of the row is
        // the page's own background, so the content reads as owning the area.
        let sidebar_bar = ConstrainedBox::new(
            Container::new(strip.finish())
                .with_background(Fill::Solid(chrome_surface))
                .finish(),
        )
        .with_width(sidebar_width)
        .finish();
        let mut row = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(sidebar_bar)
            .with_child(
                Expanded::new(
                    // The band stays the general topbar's Surface; only the
                    // title and its trailing controls are absent.
                    Container::new(Empty::new().finish())
                        .with_background(Fill::Solid(chrome_surface))
                        .finish(),
                )
                .finish(),
            );
        let row = row.finish();
        let row = Container::new(row)
            .with_background(Fill::Solid(chrome_surface))
            .with_border(Border::bottom(1.0).with_border_color(app.theme.color(ColorToken::Border)))
            .finish();
        return ConstrainedBox::new(row).with_height(CHROME_HEIGHT).finish();
    }
    if panel_open {
        let maximized = panel_maximized;
        // The chip strip and its `+` are one measured row: the `+` sits
        // immediately after the last chip and travels/scrolls with it, so it is
        // never pinned over the window controls. Only the maximize/toggle
        // controls stay at the far right. With no open tab the section shows
        // nothing but those controls: Overview is the panel-1 launcher, not a
        // chip.
        let has_tabs = state
            .side_tabs
            .iter()
            .any(|kind| !matches!(*kind, SideTabKind::Overview | SideTabKind::NewTab));
        let tab_strip: Box<dyn Element> = if has_tabs {
            // A plain scrollable row of chips: every chip keeps its own press
            // handling (select / close), so a mouse click reaches it directly.
            // Drag-reorder and the measured auto-scroll scroller are disabled
            // until that path stops stealing the clicks.
            // No scroll container between the pointer and the chips: the row
            // is laid out directly in the bar so the chips own every press.
            TabStripScroller::new(app, state, actions).finish()
        } else {
            // With no open tab the panel shows the Overview menu in its body;
            // the "+" is not part of the bar in that state.
            Empty::new().finish()
        };
        let on_close = actions.on_toggle_right_sidebar.clone();
        // The general topbar keeps only the chips plus maximize and the
        // side-panel toggle; the review's own icons live in the review row.
        let on_max = actions.on_toggle_side_panel_maximized.clone();
        let max_button = Tooltip::new(
            TopbarButton::new(
                Icon::new(if maximized {
                    "fullscreen-exit"
                } else {
                    "fullscreen-enter"
                })
                .with_size(CONTROL_ICON_SIZE)
                .with_theme_color(ColorToken::Text, app)
                .finish(),
            )
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(move || (on_max.borrow_mut())())
            .finish(),
            if maximized {
                "Restore side panel"
            } else {
                "Maximize side panel"
            },
        )
        .with_position(TooltipPosition::Below)
        .finish();
        let close_button = Tooltip::new(
            TopbarButton::new(
                Icon::new("panel-right-filled")
                    .with_size(CONTROL_ICON_SIZE)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_size(CONTROL_BUTTON_SIZE)
            .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
            .with_on_click(move || (on_close.borrow_mut())())
            .finish(),
            "Toggle side panel",
        )
        .with_position(TooltipPosition::Below)
        .finish();
        // The window controls are one trailing group. The tab strip's
        // section ends on the group's leading edge, so when the chips
        // overflow the `+` measures its exact 30 pt gap from that edge.
        let trailing_group = Flex::row()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(CONTROL_SPACING)
            .with_child(max_button)
            .with_child(close_button)
            .finish();
        let side_section = Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(0.0)
            .with_child(Expanded::new(tab_strip).finish())
            .with_child(trailing_group)
            .finish();
        let side_section = Container::new(side_section)
            .with_padding(EdgeInsets::new(
                SIDE_SECTION_PADDING,
                SECTION_TOP_PADDING,
                SIDE_SECTION_PADDING,
                SECTION_VERTICAL_PADDING,
            ))
            .finish();
        // The strip's panel-2 section must start on the body's own split
        // boundary, so the topbar rule and the panel hairline are the same
        // vertical line. Mirror the body's workspace-sheet geometry exactly
        // (including a hidden sidebar's left shell margin), then reserve the
        // trailing window-controls lane WITHOUT moving the boundary: the side
        // section's width ends at the lane's leading edge.
        let window_width = state.window_size.x;
        let (sheet_left, sheet_width) =
            body_workspace_geometry(state, window_width);
        let side_width = if maximized {
            sheet_width
        } else {
            sheet_width
                * crate::ui::build::resolved_side_split_ratio(state.side_split_ratio, sheet_width)
                * state.side_panel_fraction.clamp(0.0, 1.0)
        };
        let boundary_x = sheet_left + sheet_width - side_width;
        let side_section_width = if window_width <= 0.0 {
            0.0
        } else if maximized {
            // Maximized panel: the section fills everything after the leading
            // sidebar/nav controls and before the window-controls lane.
            (window_width - sidebar_width).max(0.0)
        } else {
            // The separator's 9 pt hit band starts 4 pt left of the body
            // boundary and the section's leading edge sits 5 pt right of it
            // (SIDE_SECTION_LEFT_OFFSET). Ending the section at the lane's
            // leading edge keeps the painted rule exactly on the boundary.
            (window_width - boundary_x - SIDE_SECTION_LEFT_OFFSET).max(0.0)
        };
        // The first frame (and a headless test) can build before the window
        // measures itself: fall back to the flexible section until the width is
        // known, so the chips are never laid out at zero width.
        let side_section = if window_width > 0.0 {
            ConstrainedBox::new(side_section)
                .with_width(side_section_width)
                .finish()
        } else {
            Expanded::new(side_section).finish()
        };
        if maximized {
            // 282: panel 2 owns the whole content column; the sidebar column
            // and its rule stay in place and the panel-1 title is not drawn.
            strip = strip.with_child(side_section);
        } else {
            strip = strip.with_child(Expanded::new(main_section).finish());
            // The panel-1/panel-2 rule is also the split's drag handle: the
            // same resize the body's hairline performs, in the topbar.
            strip = strip
                .with_child(split_separator(app, state, actions, sheet_width))
                .with_child(side_section);
        }
    } else {
        strip = strip.with_child(Expanded::new(main_section).finish());
        if let Some(split) = pane_split {
            // The secondary pane replaces the side panel: its column starts on
            // the body's split seam and its only general-topbar control is its
            // own X — no maximize and no side-panel toggle.
            let window_width = state.window_size.x;
            let (sheet_left, sheet_width) =
                body_workspace_geometry(state, window_width);
            let boundary_x =
                sheet_left + sheet_width * split.ratio.clamp(0.0, 1.0);
            let secondary_width = (window_width - boundary_x).max(0.0);
            let secondary = Flex::row()
                .with_main_axis_size(MainAxisSize::Max)
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_child(Expanded::new(Empty::new().finish()).finish())
                .with_child(close_pane_button(app, actions, split.second))
                .finish();
            let secondary = Container::new(secondary)
                .with_padding(EdgeInsets::new(
                    SIDE_SECTION_PADDING,
                    SECTION_TOP_PADDING,
                    SIDE_SECTION_PADDING,
                    SECTION_VERTICAL_PADDING,
                ))
                .finish();
            let secondary: Box<dyn Element> = if window_width > 0.0 {
                ConstrainedBox::new(secondary)
                    .with_width(secondary_width)
                    .finish()
            } else {
                Expanded::new(secondary).finish()
            };
            strip = strip.with_child(secondary);
        }
    }
    // The strip is the full bar height; each section carries the 2 pt quiet band
    // as its own top inset, so its controls center in the 40 pt content band.
    // The traffic lights span the full bar and center on its middle line.
    let strip = ConstrainedBox::new(strip.finish())
        .with_height(CHROME_HEIGHT)
        .finish();
    let row = Container::new(strip)
        .with_background(Fill::Solid(chrome_surface))
        .finish();

    // The Overview panel is a real anchored popover, not a menu bolted onto the
    // button: the button records its rect and the popover lays itself below it.
    // It is queued into the window's last-painted hover layer, so it paints
    // above the body, the sidebar and the side panel rather than being covered
    // by the next sibling.
    let close_overview: Rc<RefCell<dyn FnMut()>> = {
        let open = state.chrome_overview_open.clone();
        Rc::new(RefCell::new(move || *open.borrow_mut() = false))
    };
    let (popover_content, popover_actions) =
        build_overview_popover_content(app, state, actions, close_overview.clone());
    let popover = OverviewPopover::new(
        state.chrome_overview_open.clone(),
        overview_anchor,
        popover_content,
        popover_actions,
        close_overview,
    )
    .finish();
    Stack::new()
        .with_children(vec![TopbarDragSurface::new(row).finish()])
        .with_overlay(popover, vec2f(0.0, 0.0))
        .finish()
}

/// The reserved macOS leading band for the real OS-drawn traffic lights. The
/// OS draws the lights itself over this strip, so the app paints no dots; the
/// band only keeps the sidebar toggle and navigation clear of them. Linux and
/// Windows have no such leading band.
#[cfg(target_os = "macos")]
pub(super) fn traffic_lights(app: &AppContext) -> Box<dyn Element> {
    let mut row = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(TRAFFIC_LIGHT_GAP);
    // A zero-width sizer fixes the row's height at the dot size on macOS,
    // where no preview dots are drawn, so the band is always CHROME_HEIGHT tall.
    row = row.with_child(
        Empty::new()
            .with_size(vec2f(0.0, TRAFFIC_LIGHT_SIZE))
            .finish(),
    );
    let _ = app;
    let vertical = (CHROME_HEIGHT - TRAFFIC_LIGHT_SIZE) / 2.0;
    ConstrainedBox::new(
        Container::new(row.finish())
            .with_padding(EdgeInsets::new(TRAFFIC_INSET, vertical, 0.0, vertical))
            .finish(),
    )
    .with_width(TRAFFIC_INSET)
    .finish()
}

/// The width the leading section needs when the sidebar is hidden: the
/// reserved macOS traffic band (when present), the four controls, and the gaps
/// between the children.
pub(super) fn sidebar_controls_width() -> f32 {
    let controls = CONTROL_BUTTON_SIZE * 4.0 + CONTROL_SPACING * 3.0;
    #[cfg(target_os = "macos")]
    {
        TRAFFIC_INSET + CONTROL_SPACING + controls
    }
    #[cfg(not(target_os = "macos"))]
    {
        LEADING_SECTION_LEFT_PADDING + controls
    }
}

/// The bar's empty surface starts the native window drag. Interactive children
/// get the press first; only an unconsumed press moves the window, so the split
/// handle and every control keep their gesture.
pub(super) struct TopbarDragSurface {
    child: Box<dyn Element>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl TopbarDragSurface {
    fn new(child: Box<dyn Element>) -> Self {
        Self {
            child,
            size: None,
            origin: None,
        }
    }
    fn finish(self) -> Box<dyn Element> {
        Box::new(self)
    }
}

impl Element for TopbarDragSurface {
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
        if let DispatchedEvent::MouseDown { position, button } = event {
            if *button == BUTTON_PRIMARY {
                if let (Some(size), Some(origin)) = (self.size, self.origin) {
                    let inside = position.x >= origin.x()
                        && position.x <= origin.x() + size.x
                        && position.y >= origin.y()
                        && position.y <= origin.y() + size.y;
                    if inside {
                        let consumed = self.child.dispatch_event(event, ctx, app);
                        if consumed {
                            return true;
                        }
                        app.window_control.start_window_drag();
                        return true;
                    }
                }
            }
        }
        // Non-macOS borderless windows have no OS titlebar to handle the
        // double click on its title area: double-clicking an empty area of the
        // chrome row maximizes/restores the real window through the same
        // WindowControl seam as the maximize button. macOS keeps the native
        // window gesture untouched.
        #[cfg(not(target_os = "macos"))]
        if let DispatchedEvent::MouseDoubleClick { position, button } = event {
            if *button == BUTTON_PRIMARY {
                if let (Some(size), Some(origin)) = (self.size, self.origin) {
                    let inside = position.x >= origin.x()
                        && position.x <= origin.x() + size.x
                        && position.y >= origin.y()
                        && position.y <= origin.y() + size.y;
                    if inside {
                        if self.child.dispatch_event(event, ctx, app) {
                            return true;
                        }
                        app.window_control.toggle_maximize();
                        return true;
                    }
                }
            }
        }
        self.child.dispatch_event(event, ctx, app)
    }
}

/// A 1 px section rule that is also the side split's drag handle: hovering it
/// shows the east-west resize cursor and dragging changes `side_split_ratio`,
/// exactly like the hairline in the body. The rule itself is a short, centred
/// line; the hit area is a few pixels wider so the handle is grabbable.
pub(super) struct TopbarSplitSeparator {
    app_rule: goble_ui::ColorU,
    ratio: f32,
    span: f32,
    on_start: Rc<RefCell<dyn FnMut()>>,
    on_move: Rc<RefCell<dyn FnMut(f32)>>,
    on_end: Rc<RefCell<dyn FnMut()>>,
    dragging: bool,
    start_x: f32,
    start_ratio: f32,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

pub(super) fn split_separator(
    app: &AppContext,
    state: &UiSnapshot,
    actions: &UiActions,
    span: f32,
) -> Box<dyn Element> {
    Box::new(TopbarSplitSeparator {
        app_rule: app.theme.color(ColorToken::Border),
        ratio: state.side_split_ratio,
        span: span.max(1.0),
        on_start: actions.on_side_split_drag_start.clone(),
        on_move: actions.on_side_split_drag_move.clone(),
        on_end: actions.on_side_split_drag_end.clone(),
        dragging: false,
        start_x: 0.0,
        start_ratio: state.side_split_ratio,
        size: None,
        origin: None,
    })
}

impl Element for TopbarSplitSeparator {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(
            TOPBAR_SPLIT_HIT.min(constraint.max.x.max(0.0)),
            CHROME_HEIGHT.min(constraint.max.y.max(0.0)),
        );
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(size) = self.size else { return };
        let bounds = rectf(origin.x, origin.y, size.x, size.y);
        let hovered = ctx.hovered(bounds);
        if hovered || self.dragging {
            app.window_control
                .set_cursor(goble_ui::platform::window::CursorKind::EwResize);
        }
        if let Some(renderer) = ctx.renderer.as_mut() {
            let inset = 7.0;
            let height = (CHROME_CONTENT_HEIGHT - inset * 2.0).max(1.0);
            let top = origin.y + (CHROME_HEIGHT - height) / 2.0;
            renderer.fill_rounded_rect(
                rectf(
                    origin.x + (size.x - SEPARATOR_WIDTH) / 2.0,
                    top,
                    SEPARATOR_WIDTH,
                    height,
                ),
                self.app_rule,
                0.0,
            );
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
        event: &DispatchedEvent,
        _ctx: &mut EventContext,
        app: &AppContext,
    ) -> bool {
        let (Some(size), Some(origin)) = (self.size, self.origin) else {
            return false;
        };
        let bounds = rectf(origin.x(), origin.y(), size.x, size.y);
        let inside = |x: f32, y: f32| {
            x >= bounds.min_x() && x <= bounds.max_x() && y >= bounds.min_y() && y <= bounds.max_y()
        };
        match event {
            DispatchedEvent::MouseDown { position, button } if *button == BUTTON_PRIMARY => {
                if inside(position.x, position.y) {
                    self.dragging = true;
                    self.start_x = position.x;
                    self.start_ratio = self.ratio;
                    (self.on_start.borrow_mut())();
                    return true;
                }
            }
            DispatchedEvent::MouseMove { position }
                if app.pointer_down.get()
                    && (position.x - origin.x()).abs() <= 32.0
                    && position.y >= origin.y()
                    && position.y <= origin.y() + CHROME_HEIGHT =>
            {
                // The tree is rebuilt every frame, so the drag is derived from
                // the global pointer state and the live boundary, not from a
                // field that a repaint would reset.
                let ratio = (self.ratio + (origin.x() - position.x) / self.span).clamp(0.25, 0.75);
                self.ratio = ratio;
                self.dragging = true;
                (self.on_move.borrow_mut())(ratio);
                return true;
            }
            DispatchedEvent::MouseUp { button, .. }
                if *button == BUTTON_PRIMARY && self.dragging =>
            {
                self.dragging = false;
                (self.on_end.borrow_mut())();
                return true;
            }
            _ => {}
        }
        false
    }
}

/// A nav control whose action is not available yet: the muted glyph reads as
/// disabled, while the tooltip still names the eventual control.
pub(super) fn disabled_button(
    app: &AppContext,
    name: &'static str,
    tip: &'static str,
) -> Box<dyn Element> {
    Tooltip::new(
        TopbarButton::new(
            Icon::new(name)
                .with_size(CONTROL_ICON_SIZE)
                .with_theme_color(ColorToken::Border, app)
                .finish(),
        )
        .with_size(CONTROL_BUTTON_SIZE)
        .with_corner_radius(CONTROL_BUTTON_SIZE / 2.0)
        .finish(),
        tip,
    )
    .with_position(TooltipPosition::Below)
    .finish()
}

/// The active conversation's display name, or the fresh-pane placeholder. The
/// strip shows only this run; the folder crumb is deliberately gone.
pub(super) fn active_conversation_name(state: &UiSnapshot) -> String {
    let id = state.selected_id.as_deref();
    id.and_then(|id| state.conversations.iter().find(|entry| entry.id == id))
        .map(|entry| entry.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "New Agent".to_string())
}
