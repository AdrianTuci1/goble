use super::*;

use crate::shortcut_platform::ShortcutPlatform;

/// Extra height above and below a card's rows. The card is a full-width band,
/// so without it the card's rows sit flush against the cards above and below
/// and the digest reads as one block of text.
pub(super) const CARD_EXTRA_HEIGHT: f32 = 4.0;

/// The 3-dot control's box, which is the glyph's own box: what the control
/// occupies and what the user sees are the same 16 points, so an inset measured
/// from the control is the gap the dots have to the surface's edge.
pub(super) const DOTS_SIZE: f32 = 16.0;

/// Room the row's content keeps clear to the left of the control. A card's text
/// is measured with no width to wrap against (it is one line, cut at the card's
/// edge), so the clip is what stops the title short of the dots.
pub(super) const DOTS_CLEARANCE: f32 = 6.0;

/// The inset the card's content keeps from the band's edges. The band itself
/// stays full width — its hover and selected fill spans the sidebar, and the
/// card's hit area with it — so this is what keeps the content off the
/// surface's edge, the 12 pt a warp-new list item keeps for its own content
/// (`Container::with_horizontal_padding(12.)`).
pub(super) const CARD_CONTENT_INSET: f32 = 12.0;

/// The harness mark the card leads with. It takes the space the status square
/// had, and the status becomes the badge on its corner.
pub(super) const HARNESS_SIZE: f32 = 16.0;

/// The gap between the harness mark and the subject.
pub(super) const HARNESS_GAP: f32 = 6.0;

/// The status badge's diameter. Small enough to read as a dot on the mark's
/// corner rather than a second glyph.
pub(super) const STATUS_BADGE_SIZE: f32 = 8.0;

/// How far the badge hangs past the mark's bottom-right corner, so it reads as
/// a badge on the corner rather than a dot inside the glyph.
pub(super) const STATUS_BADGE_OVERHANG: f32 = 2.0;

/// Where the badge's top-left sits relative to the mark's: the mark's corner
/// minus the badge's size plus the overhang.
pub(super) const STATUS_BADGE_OFFSET: f32 =
    HARNESS_SIZE - STATUS_BADGE_SIZE + STATUS_BADGE_OVERHANG;

/// The badge's ring, painted in the card's own background so the dot knocks a
/// clean hole out of the mark it sits on.
pub(super) const STATUS_BADGE_RING: f32 = 1.5;

/// The gutter the harness mark keeps before the subject: the mark and the gap
/// after it. It is what the rows under the title pad themselves by to line up
/// with the subject, the content inset coming from their container.
pub(super) const TEXT_GUTTER: f32 = HARNESS_SIZE + HARNESS_GAP;

/// The inset the card's text starts at: the content inset plus the gutter the
/// status square and its gap keep for themselves. The container supplies the
/// content inset and the title row the gutter, so only the tests need the sum.
#[cfg(test)]
pub(super) const TEXT_INSET: f32 = CARD_CONTENT_INSET + TEXT_GUTTER;

/// The widest the card's tray grows before its rows' own width is what it takes.
/// Wide enough for "Delete conversation" on one line with the row's own
/// padding, since the tray now opens beside the dots where that width is free.
pub(super) const TRAY_MAX_WIDTH: f32 = popover::WIDTH;

/// How far the tray's top sits below the card the control is on.
pub(super) const TRAY_GAP: f32 = 4.0;

/// The tray's own corner radius, inset and hairline: the card is the same one
/// the rich input's controls open beside themselves, so the two trays read as
/// one surface (see `PopupMenu`). The chat card's own tray keeps this; the
/// sidebar rows use the DSH context-menu metrics below.
pub(super) const TRAY_RADIUS: f32 = popover::RADIUS;
/// The tray's vertical padding, and the horizontal inset each of its rows keeps
/// for its own content. The tray itself has no horizontal padding: a row's band
/// spans the tray edge to edge.
pub(super) const TRAY_PADDING: f32 = popover::PADDING;

// -- the sidebar rows' context menus (DSH's `Menu` primitive) ----------------
//
// The sidebar's workspace and session trays are DSH context menus: the shared
// `Menu` card in `packages/client/ui-primitives/src/Menu.module.css` plus the
// `MenuSurface` radii/tokens in `MenuSurface.module.css` and
// `ui-theme/src/styles/{base,design-platform,gradient-shadow-text}.css`:
//   .list     padding 4px; min-width 144px; max-width 360px; radius-lg 16px
//   .item     min-height 34px; padding 6px 8px; gap 6px; radius-md 12px;
//             font-size 13px; line-height 20px
//   .itemIcon 14px, `--dsw-alias-menu-icon`
//   .separator height .5px; margin 3px 8px; `--dsw-alias-border-l2`
//   .danger   `--dsw-alias-state-error-primary` text/icon, danger hover fill
//   hover/focus fill `--dsw-alias-interactive-bg-hover` (the selected row's
//             `selectedFill` uses the same step: DSH has one visible hover fill)
// Goble maps those onto its own tokens: `SurfaceRaised` + `Border` casing,
// `Text` label / `Muted` icon, `Error` for danger, and `Selected` for the
// hover/selection band (the plain `Hover` token equals the raised surface's own
// colour, so it would paint no band on the card).

/// DSH's menu minimum width (`.list { min-width: 144px }`).
pub(super) const SIDEBAR_MENU_MIN_WIDTH: f32 = 144.0;
/// The widest a sidebar tray grows: DSH's `.list` caps at 360px, a sidebar row's
/// menu keeps inside the sidebar's own budget.
pub(super) const SIDEBAR_MENU_MAX_WIDTH: f32 = popover::WIDTH;
/// The casing's own padding: the shared popover inset.
pub(super) const SIDEBAR_MENU_PADDING: f32 = popover::PADDING;
/// The casing's radius: the Overview popover's 12pt.
pub(super) const SIDEBAR_MENU_RADIUS: f32 = popover::RADIUS;
/// A row band's radius.
pub(super) const SIDEBAR_MENU_ROW_RADIUS: f32 = popover::ROW_RADIUS;
/// A row's height: the Overview popover's measured row.
pub(super) const SIDEBAR_MENU_ROW_HEIGHT: f32 = popover::ROW_HEIGHT;
/// A row's label: the Overview popover's label scale.
pub(super) const SIDEBAR_MENU_LABEL_SIZE: f32 = popover::LABEL_SIZE;
pub(super) const SIDEBAR_MENU_LABEL_LINE: f32 = 15.0;
/// The gap between a row's icon and its label.
pub(super) const SIDEBAR_MENU_ICON_GAP: f32 = 6.0;
/// A row's leading icon box.
pub(super) const SIDEBAR_MENU_ICON_SIZE: f32 = popover::ICON_SIZE;
/// A row's own horizontal padding inside the casing.
pub(super) const SIDEBAR_MENU_ROW_PADDING_X: f32 = popover::ROW_PADDING_X;
/// A separator's rule and breathing room (DSH `.separator { height: .5px;
/// margin: 3px 8px }`).
pub(super) const SIDEBAR_MENU_SEPARATOR_HEIGHT: f32 = 0.5;
pub(super) const SIDEBAR_MENU_SEPARATOR_MARGIN: f32 = 3.0;
pub(super) const SIDEBAR_MENU_SEPARATOR_INSET: f32 = 8.0;

/// The tray's rows, in paint order: the star toggle first, then delete.
pub(super) const STAR_ROW: usize = 0;
pub(super) const DELETE_ROW: usize = 1;

/// The sidebar trays' "no row highlighted yet" marker. DSH opens a context
/// menu with its first row focused but not filled (the menu's hover fill only
/// appears for a pointer hover or a keyboard walk), so the app opens a sidebar
/// tray with no painted highlight; Enter still runs the first row.
pub(super) const NO_HIGHLIGHT: usize = usize::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ConversationStatus {
    #[default]
    Default,
    /// A turn is writing into the conversation: the sidebar row draws the
    /// running ring in its leading slot.
    Running,
    /// The agent is waiting on the user (an approval or a question): the
    /// sidebar row draws the amber dot.
    Waiting,
    Success,
    Error,
    Stopped,
}

impl ConversationStatus {
    /// The colour the card's status square carries: gray for the quiet states,
    /// yellow while the agent is waiting on the user, red for a failed turn and
    /// the live Appearance accent for one that finished. The running ring draws
    /// muted (DSH's spinner uses the tertiary ink).
    pub fn color_token(self) -> ColorToken {
        match self {
            Self::Running => ColorToken::Muted,
            Self::Waiting => ColorToken::Warning,
            Self::Success => ColorToken::Accent,
            Self::Error => ColorToken::Error,
            Self::Stopped | Self::Default => ColorToken::Muted,
        }
    }
}

/// The atlas glyph for a harness key. Provider names (`anthropic`, `openai`,
/// `xai`, `google`) are accepted beside the harness ids so a conversation that
/// only recorded its model provider still gets its family's mark, and every id
/// in the shared catalog gets its own; an unknown key draws Goble's own.
pub fn harness_icon(harness: &str) -> &'static str {
    goble_core::harness::harness_for(harness).map_or("harness-goble", |spec| spec.icon)
}

/// A harness's mark at `size`, as a surface that leads with it (a sidebar card)
/// draws it: Goble's own artwork for the native harness — the atlas glyph for it
/// is a rounded square, which one tint flattens to a block — and the catalog
/// glyph in the family's accent for every other harness. A key this build does
/// not know draws the native mark, like the sidebar card does.
pub fn harness_mark(harness: &str, size: f32, app: &AppContext) -> Box<dyn Element> {
    let spec = goble_core::harness::harness_for(harness);
    if spec.map_or(true, |spec| spec.id == "goble") {
        return AppMark::new(size).finish();
    }
    Icon::new(harness_icon(harness))
        .with_size(size)
        .with_color(harness_accent(harness, app))
        .finish()
}

/// The same mark for a bar that names the harness beside a title: the octopus
/// alone for the native harness, with none of the app's square frame around it,
/// and the catalog glyph in the family's accent for every other harness.
pub fn harness_bar_mark(harness: &str, size: f32, app: &AppContext) -> Box<dyn Element> {
    let spec = goble_core::harness::harness_for(harness);
    if spec.map_or(true, |spec| spec.id == "goble") {
        return AppMark::octopus(size).finish();
    }
    Icon::new(harness_icon(harness))
        .with_size(size)
        .with_color(harness_accent(harness, app))
        .finish()
}

/// The colour a harness's mark is drawn in: the harness family's own accent, so
/// a bar carrying the mark reads which agent it is without naming it.
///
/// The marks are single-tint glyphs, so this is the one colour each of them
/// takes. A harness with no brand colour of its own — and one this build does
/// not know — draws in the theme's muted ink.
pub fn harness_accent(harness: &str, app: &AppContext) -> crate::ColorU {
    let id = goble_core::harness::harness_for(harness).map_or("goble", |spec| spec.id);
    match id {
        "goble" => app.theme.color(ColorToken::Accent),
        "claude" => crate::ColorU::new(0xD9, 0x77, 0x57, 255),
        "codex" => crate::ColorU::new(0x74, 0xAA, 0x9C, 255),
        "gemini" => crate::ColorU::new(0x42, 0x85, 0xF4, 255),
        "grok" => app.theme.color(ColorToken::Text),
        "cursor" => crate::ColorU::new(0xB4, 0xB4, 0xB4, 255),
        "copilot" => crate::ColorU::new(0x8B, 0x5C, 0xF6, 255),
        _ => app.theme.color(ColorToken::Muted),
    }
}

pub struct ConversationListItem {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) timestamp: String,
    /// The directory the conversation works in, drawn under its subject. `None`
    /// (or empty) draws no row, so a conversation that has not run anywhere yet
    /// keeps the single-line card.
    pub(super) directory: Option<String>,
    pub(super) selected: bool,
    /// Whether the conversation is starred, which the card marks and the
    /// sidebar's Starred section lists.
    pub(super) starred: bool,
    /// What the badge on the harness mark reports. [`ConversationStatus::Default`]
    /// and [`ConversationStatus::Stopped`] draw the neutral gray dot.
    pub(super) status: ConversationStatus,
    /// Which harness the conversation runs on. The card leads with its mark.
    pub(super) harness: String,
    /// Loose conversations drop the leading mark so their text is flush.
    pub(super) leading_mark: bool,
    /// Spinner phase for the running status glyph.
    pub(super) phase: f32,
    pub(super) ui: Rc<RefCell<AgentCardUi>>,
    pub(super) on_select: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    pub(super) on_delete: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    pub(super) on_toggle_star: Option<Rc<RefCell<dyn FnMut() + 'static>>>,
    /// How far the 3-dot control's trailing edge sits from the card's trailing
    /// edge, in logical points. The caller subtracts its own padding from the
    /// gap it wants from the surface's edge: the sidebar passes `5 - 4`, so the
    /// dots sit 5 pt inside the sidebar's width whatever the card's own inset
    /// from that edge is.
    pub(super) dots_inset: f32,
    /// The row: the status square and the conversation's own text, painted
    /// clipped clear of the control.
    pub(super) row: Option<Box<dyn Element>>,
    /// The card's tray: star/unstar and delete, in a card of its own anchored to
    /// the 3-dot control. Held as a shared handle because the frame's last paint
    /// layer draws it (so the cards painted after this one cannot cover it)
    /// while this element keeps the same handle to lay it out and to dispatch
    /// clicks into it.
    pub(super) menu: Option<Rc<RefCell<Box<dyn Element>>>>,
    /// The tray's size from the last layout: what its anchored position is
    /// computed from.
    pub(super) menu_size: Option<Vector2F>,
    /// The 3-dot control, drawn while the card is hovered or its menu is open.
    /// Held out of the row's flex children on purpose: a child at the end of the
    /// row is placed after whatever the title measured, and a title wider than
    /// the card carries the control off the card's trailing edge.
    pub(super) dots: Option<Box<dyn Element>>,
    /// The row's height from the last layout: where the menu starts and what the
    /// control is centred against.
    pub(super) row_height: f32,
    pub(super) bg: crate::color::ColorU,
    pub(super) state: InteractiveState,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}

// ---------------------------------------------------------------------------
// DSH-parity "Workspaces" sidebar rows
// ---------------------------------------------------------------------------
//
// The 32-point rows the left sidebar draws under its "Workspaces" header. They
// are deliberately separate from `ConversationListItem` (the older, richer
// card): that element and its tests are used by the demo shell and stay
// untouched, while the app sidebar builds these rows instead.
//
// The layout numbers are lifted from DeepSeek Harness 0.2.2-rc.3 and are the
// ones the shared spec (`/tmp/goble-work/sidebar-design-spec.md`) pins down:
// 32pt rows, a card inset 3pt from the row box with a 12pt radius, a 16x20
// leading slot, a 6pt label gap, a 10/16 relative time and a 24x24 action
// button. They are constants (not density-scaled) so the preview scene and the
// tests can assert the same numbers.

/// Height of one session or group row.
pub const SIDEBAR_ROW_HEIGHT: f32 = 32.0;
/// Height of the section header (title + actions).
pub const SIDEBAR_HEADER_HEIGHT: f32 = 36.0;
/// The empty inset the section leaves below the search field / toolbelt.
pub const SIDEBAR_SECTION_TOP_INSET: f32 = 8.0;
/// How far the row's painted card is inset from the row's own box on each side.
pub const SIDEBAR_PAINT_INSET: f32 = 3.0;
/// The rows' corner radius (fixed, not the user's radius setting).
pub const SIDEBAR_ROW_RADIUS: f32 = 12.0;
/// Content inset from the painted card's leading edge.
pub const SIDEBAR_ROW_PADDING_START: f32 = 9.0;
/// Content inset from the painted card's trailing edge.
pub const SIDEBAR_ROW_PADDING_END: f32 = 8.0;
/// Gap between the leading slot and the label.
pub const SIDEBAR_LABEL_GAP: f32 = 6.0;
/// The leading status/folder slot.
pub const SIDEBAR_LEADING_SLOT_W: f32 = 16.0;
pub const SIDEBAR_LEADING_SLOT_H: f32 = 20.0;
/// Gap between the resting trailing cells.
pub const SIDEBAR_TRAILING_GAP: f32 = 6.0;
/// The hover action button's box (the hit target DSH paints the ellipsis in).
pub const SIDEBAR_ACTION_BUTTON: f32 = 24.0;
/// The layout footprint of a hover-strip control: DSH's 24 pt button carries a
/// -4 pt margin, so it occupies 16 pt in the row and the 32 pt row never grows.
/// At rest a session row holds just the dots' cell; while its strip is shown the
/// title cell hands the strip's reserved room over (DSH's flex row does the
/// same when `rowResting` drops for `rowActions`).
pub const SIDEBAR_ACTION_SLOT: f32 = 16.0;
/// The hover strip's button: DSH's 24pt iconButton carries a -4pt margin, so
/// each control occupies 16pt of the row and its 24pt hit box spills into the
/// 13pt gap beside it (24 < 16 + 13, so neighbouring targets never overlap).
pub const SIDEBAR_QUICK_SLOT: f32 = SIDEBAR_ACTION_SLOT;
/// Gap between the hover strip's controls (DSH `rowActions` gap: 13px).
pub const SIDEBAR_QUICK_GAP: f32 = 13.0;
/// The hit target of one hover-strip control (DSH's 24pt iconButton).
pub const SIDEBAR_QUICK_HIT: f32 = SIDEBAR_ACTION_BUTTON;
/// The quick actions' glyph size: DSH's Archive/NewSession buttons draw
/// their icons at 14 (the ellipsis trigger keeps the 16pt default).
pub const SIDEBAR_QUICK_ICON: f32 = 14.0;
/// The hover strip's width for `buttons` controls, right-aligned in the row.
pub fn sidebar_quick_strip_width(buttons: usize) -> f32 {
    let n = buttons.max(1) as f32;
    n * SIDEBAR_QUICK_SLOT + (n - 1.0) * SIDEBAR_QUICK_GAP
}
/// LW (TODOs 2354): the conversation card's Archive and vertical-ellipsis
/// controls read as one compact cluster, so their gap is tighter than the
/// workspace row's DSH-measured 13pt. The 20pt hit boxes still touch without
/// overlapping: 20 = 16pt slot + 4pt gap.
pub const SIDEBAR_SESSION_QUICK_GAP: f32 = 4.0;
/// The hit target of a session row's quick control: the 16pt slot plus the
/// 4pt gap it shares with its neighbour, so the two targets meet cleanly.
pub const SIDEBAR_SESSION_QUICK_HIT: f32 = 20.0;
/// The conversation card's hover-strip width for `buttons` controls.
pub fn session_quick_strip_width(buttons: usize) -> f32 {
    let n = buttons.max(1) as f32;
    n * SIDEBAR_QUICK_SLOT + (n - 1.0) * SIDEBAR_SESSION_QUICK_GAP
}
/// The chord-modifier shortcut chip's metrics: a small bordered keycap holding
/// the platform's chord modifier (`⌘` as an icon on macOS, `Ctrl+` as text on
/// Linux/Windows) and the shortcut key with no space between them.
pub const SIDEBAR_SHORTCUT_ICON: f32 = 11.0;
pub const SIDEBAR_SHORTCUT_KEY_SIZE: f32 = 11.0;
pub const SIDEBAR_SHORTCUT_KEY_LINE: f32 = 14.0;
pub const SIDEBAR_SHORTCUT_CHIP_PAD_X: f32 = 4.0;
pub const SIDEBAR_SHORTCUT_CHIP_PAD_Y: f32 = 1.0;
pub const SIDEBAR_SHORTCUT_CHIP_RADIUS: f32 = 4.0;

/// The width of the chip's modifier cell: the Command icon on macOS, the
/// `Ctrl+` prefix text on the platforms whose chord modifier is Ctrl.
pub fn sidebar_shortcut_modifier_width() -> f32 {
    if ShortcutPlatform::CURRENT.is_mac() {
        SIDEBAR_SHORTCUT_ICON
    } else {
        measure_text(
            ShortcutPlatform::CURRENT.command_prefix(),
            SIDEBAR_SHORTCUT_KEY_SIZE,
            SIDEBAR_SHORTCUT_KEY_LINE / SIDEBAR_SHORTCUT_KEY_SIZE,
            f32::INFINITY,
        )
        .x
    }
}

/// The shortcut chip's layout width for `key` (`"N"` or `"1"`..`"9"`).
pub fn sidebar_shortcut_chip_width(key: &str) -> f32 {
    2.0 * SIDEBAR_SHORTCUT_CHIP_PAD_X
        + sidebar_shortcut_modifier_width()
        + measure_text(
            key,
            SIDEBAR_SHORTCUT_KEY_SIZE,
            SIDEBAR_SHORTCUT_KEY_LINE / SIDEBAR_SHORTCUT_KEY_SIZE,
            f32::INFINITY,
        )
        .x
}
/// One session row's hover strip: Archive (or Unarchive), then the vertical
/// ellipsis tray trigger. An archived row's archive control is the restore, so
/// every session strip carries the same two controls; Pin/Unpin lives in the
/// tray instead of a quick button.
pub fn session_quick_buttons(_archived: bool) -> usize {
    2
}
/// One Workspace row's hover strip: its context-menu trigger (More) and the
/// New-session button (DSH's `ProjectRow` `rowActions`: the menu trigger, then
/// the create control).
pub const WORKSPACE_QUICK_BUTTONS: usize = 2;

/// The open-menu registry's id for a session row's tray. The window keeps one
/// menu at a time (see [`crate::elements::OpenMenus`]), and the rows claim,
/// report and close their trays through it like every other menu.
pub const SESSION_TRAY_MENU_ID: MenuId = "sidebar.session_row";
/// The open-menu registry's id for a workspace row's tray.
pub const WORKSPACE_TRAY_MENU_ID: MenuId = "sidebar.workspace_row";
/// The section header's icon buttons.
pub const SIDEBAR_HEADER_BUTTON: f32 = 28.0;
/// The section header's glyphs.
pub const SIDEBAR_HEADER_ICON: f32 = 16.0;
/// The section header's title inset from the painted card's edge.
pub const SIDEBAR_HEADER_PADDING_START: f32 = 12.0;
/// Gap between rows inside one group.
pub const SIDEBAR_ROW_GAP: f32 = 2.0;
/// Extra gap between two groups.
pub const SIDEBAR_GROUP_GAP: f32 = 4.0;
/// The "View all"/"Show less" button.
pub const SIDEBAR_OVERFLOW_HEIGHT: f32 = 28.0;
/// The overflow button's label indent (12 + 16 + 6).
pub const SIDEBAR_OVERFLOW_INDENT: f32 = 34.0;
/// Bottom padding under the last row.
pub const SIDEBAR_LIST_BOTTOM_PAD: f32 = 16.0;
/// The session title's font size and line height.
pub const SIDEBAR_TITLE_SIZE: f32 = 14.0;
pub const SIDEBAR_TITLE_LINE: f32 = 20.0;
/// The sidebar's muted description/hint type: empty-row hints, hover-card
/// details and other secondary copy beside a 14 pt label. The right side
/// panel's Overview/list reuses this pair so its muted text is never a smaller
/// caption than the surface it sits next to.
pub const SIDEBAR_MUTED_SIZE: f32 = 12.0;
pub const SIDEBAR_MUTED_LINE: f32 = 16.0;
/// The relative time's font size and line height. The compact trailing time is
/// deliberately smaller than the muted description type above; it is a
/// trailing cell, not a row description.
pub const SIDEBAR_TIME_SIZE: f32 = 10.0;
pub const SIDEBAR_TIME_LINE: f32 = 16.0;
/// The older card's harness-mark box. The Workspaces session row no longer
/// draws a harness mark in its trailing cluster; the cloud slot uses
/// [`SIDEBAR_CLOUD_SIZE`].
pub const SIDEBAR_HARNESS_MARK: f32 = 12.0;
/// The pin glyph in the resting trailing cluster.
pub const SIDEBAR_PIN_SIZE: f32 = 14.0;
/// The status dot's box and core.
pub const SIDEBAR_STATUS_DOT: f32 = 10.0;
/// The running spinner ring's size.
pub const SIDEBAR_RUNNING_RING: f32 = 14.0;
/// The section header's title copy.
pub const SIDEBAR_SECTION_TITLE: &str = "Projects";

/// Atlas glyphs the Workspaces rows draw.
pub const SIDEBAR_ICON_FOLDER_CLOSE: &str = "folder-close";
pub const SIDEBAR_ICON_FOLDER_OPEN: &str = "folder-open";
pub const SIDEBAR_ICON_TRIANGLE_RIGHT: &str = "triangle-right-fill";
pub const SIDEBAR_ICON_TRIANGLE_DOWN: &str = "triangle-down-fill";
/// The workspace row's context-menu trigger; Goble already ships the same
/// three dots.
pub const SIDEBAR_ICON_ELLIPSIS: &str = "dots-horizontal";
/// The conversation row's tray trigger: the vertical ellipsis (three dots).
pub const SIDEBAR_ICON_ELLIPSIS_VERTICAL: &str = "ellipsis-vertical";
pub const SIDEBAR_ICON_PIN_FILL: &str = "pin-fill";
pub const SIDEBAR_ICON_PIN_OUTLINE: &str = "pin-outline";
/// The hover strip's Archive control, and its restore face on an archived row.
pub const SIDEBAR_ICON_ARCHIVE: &str = "archive";
pub const SIDEBAR_ICON_UNARCHIVE: &str = "unarchive";
pub const SIDEBAR_ICON_STATUS_RUNNING: &str = "status-running";
pub const SIDEBAR_ICON_SLIDERS: &str = "sliders-two";
pub const SIDEBAR_ICON_PROJECT_ADD: &str = "project-add";
pub const SIDEBAR_ICON_NEW_CHAT: &str = "new-chat";
pub const SIDEBAR_ICON_CLOUD: &str = "cloud";
/// The cloud mark a remote conversation draws beside its title. The elapsed
/// timer never carries a second one.
pub const SIDEBAR_CLOUD_SIZE: f32 = 12.0;
/// The gap between a remote conversation's title and its title cloud.
pub const SIDEBAR_TITLE_CLOUD_GAP: f32 = 4.0;

/// A compact, DSH-style relative time: `now`, `4min`, `17h`, `22h`, `2d`,
/// `3mo`, `1y`. Falls back to the raw string when it cannot be read.
pub fn sidebar_relative_time(updated_at: &str) -> String {
    sidebar_relative_time_at(Utc::now(), updated_at)
}

/// [`sidebar_relative_time`] against an explicit clock, for tests.
pub fn sidebar_relative_time_at(now: DateTime<Utc>, updated_at: &str) -> String {
    let Ok(ts) = DateTime::parse_from_rfc3339(updated_at.trim()) else {
        return updated_at.to_string();
    };
    let secs = now
        .signed_duration_since(ts.with_timezone(&Utc))
        .num_seconds()
        .max(0);
    if secs < 60 {
        "now".to_string()
    } else if secs < 3_600 {
        format!("{}min", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3_600)
    } else if secs < 2_592_000 {
        format!("{}d", secs / 86_400)
    } else if secs < 31_536_000 {
        format!("{}mo", secs / 2_592_000)
    } else {
        format!("{}y", secs / 31_536_000)
    }
}

/// The hover card's relative time, worded like the web's: `just now`, `5m ago`,
/// `1h ago`, `3d ago`, and a date for older rows.
pub fn sidebar_relative_time_long(updated_at: &str) -> String {
    sidebar_relative_time_long_at(Utc::now(), updated_at)
}

/// [`sidebar_relative_time_long`] against an explicit clock, for tests.
pub fn sidebar_relative_time_long_at(now: DateTime<Utc>, updated_at: &str) -> String {
    let Ok(ts) = chrono::DateTime::parse_from_rfc3339(updated_at.trim()) else {
        return updated_at.to_string();
    };
    let secs = now
        .signed_duration_since(ts.with_timezone(&Utc))
        .num_seconds()
        .max(0);
    if secs < 45 {
        "just now".to_string()
    } else if secs < 3_600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else if secs < 7 * 86_400 {
        format!("{}d ago", secs / 86_400)
    } else {
        ts.format("%b %-d").to_string()
    }
}

/// Cut `text` to `max_width`, ending in an ellipsis when anything had to go.
/// `Text` only hard-clips, so the sidebar rows measure and truncate the title
/// in the builder — the spec's recommendation for the sidebar only.
pub fn truncate_with_ellipsis(
    text: &str,
    font_size: f32,
    line_height: f32,
    max_width: f32,
) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if !max_width.is_finite() {
        return text.to_string();
    }
    let natural = measure_text(text, font_size, line_height, f32::INFINITY).x;
    if natural <= max_width {
        return text.to_string();
    }
    let ellipsis = "…";
    let ellipsis_width = measure_text(ellipsis, font_size, line_height, f32::INFINITY).x;
    if max_width <= ellipsis_width {
        return ellipsis.to_string();
    }
    let mut kept = String::new();
    for ch in text.chars() {
        let mut candidate = kept.clone();
        candidate.push(ch);
        let width =
            measure_text(&candidate, font_size, line_height, f32::INFINITY).x + ellipsis_width;
        if width > max_width {
            break;
        }
        kept = candidate;
    }
    kept.push('…');
    kept
}

/// The row a drag started on, and where it was pressed.
#[derive(Clone, Debug)]
pub struct SidebarDragPress {
    pub id: String,
    pub group: String,
    pub at: Vector2F,
}

/// The app-owned drag state of the sidebar list. The tree is rebuilt every
/// frame, so the press/active/marker state lives here (shared through
/// `Rc<RefCell<_>>`), exactly like the editor's other per-frame state.
#[derive(Clone, Debug, Default)]
pub struct SidebarDrag {
    /// The row the pointer went down on, before it travelled far enough to
    /// count as a drag.
    pub press: Option<SidebarDragPress>,
    /// Whether the press has become a drag (the pointer moved past the slop).
    pub active: bool,
    /// The row the insert marker sits on and whether it is below that row.
    pub marker: Option<(String, bool)>,
}

pub(super) fn sidebar_leading_slot(glyph: Box<dyn Element>, size: f32) -> Box<dyn Element> {
    let horizontal = ((SIDEBAR_LEADING_SLOT_W - size) / 2.0).max(0.0);
    let vertical = ((SIDEBAR_LEADING_SLOT_H - size) / 2.0).max(0.0);
    Container::new(glyph)
        .with_padding(EdgeInsets::new(horizontal, vertical, horizontal, vertical))
        .finish()
}

/// The 10pt status dot DSH draws for warning/error states: a 6pt core in a
/// 10pt box. A finished conversation's dot is the live Appearance accent: the
/// same value the Update pill and the Teamwork track fill with, so a custom
/// accent from Settings follows it instead of falling back to the neutral
/// built-in `Accent` token or the fixed success green.
pub(super) fn sidebar_status_dot(color: ColorToken, app: &AppContext) -> Box<dyn Element> {
    let core = SIDEBAR_STATUS_DOT * 0.6;
    let inset = (SIDEBAR_STATUS_DOT - core) / 2.0;
    let ink = if color == ColorToken::Accent {
        crate::elements::live_accent(app)
    } else {
        app.theme.color(color)
    };
    Container::new(
        Container::new(Empty::new().with_size(vec2f(core, core)).finish())
            .with_background(Fill::Solid(ink))
            .with_corner_radius(core / 2.0)
            .finish(),
    )
    .with_padding(EdgeInsets::uniform(inset))
    .finish()
}

/// Render one trailing resting cell.
pub(super) fn sidebar_time_text(text: String, app: &AppContext) -> Box<dyn Element> {
    Text::new(text)
        .with_font_size(SIDEBAR_TIME_SIZE)
        .with_line_height(SIDEBAR_TIME_LINE / SIDEBAR_TIME_SIZE)
        .with_theme_color(ColorToken::Muted, app)
        .finish()
}

/// The width the trailing status cell takes. A row with no status falls back to
/// its elapsed-time label, so the slot is measured the same way in either case.
pub(super) fn status_cell_width(status: ConversationStatus, time_label: &str) -> f32 {
    match status {
        ConversationStatus::Running => SIDEBAR_RUNNING_RING,
        ConversationStatus::Waiting | ConversationStatus::Error | ConversationStatus::Success => {
            SIDEBAR_STATUS_DOT
        }
        ConversationStatus::Stopped | ConversationStatus::Default => {
            measure_text(
                time_label,
                SIDEBAR_TIME_SIZE,
                SIDEBAR_TIME_LINE,
                f32::INFINITY,
            )
            .x
        }
    }
}

/// The width the resting trailing cluster takes for a measured time label or
/// the status that replaces it.
pub(super) fn resting_cluster_width(
    time_label: &str,
    status: ConversationStatus,
    starred: bool,
) -> f32 {
    let mut width = status_cell_width(status, time_label);
    if starred {
        width += SIDEBAR_TRAILING_GAP + SIDEBAR_PIN_SIZE;
    }
    width
}

/// The session row's trailing cell width: the row's own resting cluster width,
/// floored at the action button's box. The same value is used in **every**
/// state — rest, hover and tray-open — so the title cell keeps one width and
/// the baked ellipsis never reflows (and the row never changes height). The
/// resting state renders today's cluster plus a spacer up to this slot, so the
/// rest layout stays pixel-identical to before.
pub(super) fn trailing_slot_width(
    time_label: &str,
    status: ConversationStatus,
    starred: bool,
) -> f32 {
    resting_cluster_width(time_label, status, starred).max(SIDEBAR_ACTION_BUTTON)
}

/// One 28x28 icon button of the section header (or the sidebar toolbelt).
///
/// Hover is app-owned (the tree is rebuilt every frame): the caller passes the
/// shared cell and this row's key, reads the cell while building the next frame
/// to pick ink and fill, and the element writes its own hover into the cell at

pub struct SidebarIconButton {
    pub(super) icon: &'static str,
    pub(super) radius: Option<f32>,
    pub(super) button_size: f32,
    pub(super) icon_size: f32,
    pub(super) hovered: bool,
    /// Whether this control is the selected one (the toolbelt's current view).
    pub(super) active: bool,
    pub(super) hover_key: Option<(Rc<RefCell<Option<String>>>, String)>,
    pub(super) on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    pub(super) child: Option<Box<dyn Element>>,
    pub(super) state: InteractiveState,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}

/// One workspace group row's open-tray state: whether its menu is up and which
/// row the keyboard highlight is on. The app keeps one of these per group so the
/// tray survives the per-frame element rebuild (the session rows' [`AgentCardUi`]
/// is the same contract).
#[derive(Clone, Debug, Default)]
pub struct SidebarGroupUi {
    /// Whether the row's workspace tray is open.
    pub menu_open: bool,
    /// The tray row the keyboard highlight is on.
    pub highlight: usize,
}

/// One workspace row: the folder (or the disclosure triangle while hovered) and
/// the workspace's label. Clicking it toggles the group.
///
/// The hover strip is DSH's `ProjectRow` `rowActions`, in its order: the
/// context-menu trigger (the three dots) and the New-session button (the
/// `new-chat` glyph). Both sit in 16pt slots with a 13pt gap and a 24pt hit
/// target, at the row's trailing edge; the label cell keeps clear of the strip
/// while it is shown, so the row never grows past its 32pt band. The tray the
/// dots open carries the workspace's own actions (Rename / Show in Finder /
/// Delete workspace), supplied by the app exactly like the session row's tray
/// rows.
pub struct SidebarGroupRow {
    pub(super) label: String,
    /// A fixed leading glyph (the Starred group's pin). `None` draws the
    /// folder, swapped for the disclosure triangle while hovered.
    pub(super) leading_icon: Option<&'static str>,
    /// A plain heading with no leading glyph at all (the label starts where
    /// the icon slot used to be).
    pub(super) hide_leading_icon: bool,
    pub(super) expanded: bool,
    /// Whether the group holds the selected conversation: its folder takes the
    /// theme accent, the way DSH blues the folder of the active workspace.
    pub(super) active: bool,
    pub(super) hovered: bool,
    /// The workspace tray's rows, supplied by the app (labels, icons,
    /// separators, actions). Empty means no dots control is drawn.
    pub(super) menu_items: Vec<SidebarMenuItem>,
    /// The tray's open/highlight state, kept by the app across rebuilds.
    pub(super) ui: Rc<RefCell<SidebarGroupUi>>,
    /// The window's height, for the tray's flip-above clamp (0 = unknown).
    pub(super) viewport_height: f32,
    pub(super) hover_key: Option<(Rc<RefCell<Option<String>>>, String)>,
    pub(super) on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    /// The New-session control: start a conversation inside this workspace.
    pub(super) on_create_session: Option<Rc<RefCell<dyn FnMut()>>>,
    /// Called when the strip opens the tray, so the app can close every other
    /// menu it owns (one menu is open at a time).
    pub(super) on_menu_open: Option<Rc<RefCell<dyn FnMut()>>>,
    pub(super) child: Option<Box<dyn Element>>,
    pub(super) tray: Option<Rc<RefCell<Box<dyn Element>>>>,
    pub(super) tray_size: Option<Vector2F>,
    pub(super) label_width: f32,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
    pub(super) state: InteractiveState,
}

/// A session row's hover-strip controls, left to right: Archive (or Unarchive),
/// then the vertical-ellipsis tray trigger. Pin/Unpin lives in the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SessionQuick {
    /// The vertical three-dot context-menu trigger.
    More,
    /// Archive the conversation (or restore an archived one).
    Archive,
}

/// The workspace row's hover-strip controls, left to right (DSH's
/// `ProjectRow`: the context-menu trigger, then the create control).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorkspaceQuick {
    /// The three-dot context-menu trigger.
    More,
    /// Start a conversation in this workspace.
    NewSession,
}

/// A 32pt sidebar action row (the "New conversation" entry point): a leading
/// glyph and a label, hovering like a group row.
///
/// Its painted card is inset from the row's own box by [`SIDEBAR_PAINT_INSET`]
/// like the list rows, so it lines up with them; a caller that wants the row to
/// span the sidebar column edge to edge passes [`Self::with_paint_inset`] zero.
pub struct SidebarActionRow {
    pub(super) icon: &'static str,
    pub(super) label: String,
    pub(super) label_token: ColorToken,
    pub(super) selected: bool,
    /// The key glyph drawn in the Command shortcut chip at the row's trailing
    /// edge while Command is held (`None` draws no chip).
    pub(super) shortcut: Option<String>,
    /// How far the painted card is inset from the row's own box on each side.
    pub(super) paint_inset: f32,
    pub(super) hovered: bool,
    pub(super) hover_key: Option<(Rc<RefCell<Option<String>>>, String)>,
    pub(super) on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    pub(super) child: Option<Box<dyn Element>>,
    pub(super) state: InteractiveState,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}

/// One row of the session row's tray, supplied by the app so the app owns the
/// labels and their availability (DSH's session context menu is assembled from
/// registered contributions the same way).
///
/// A row is actionable: separators are not rows of their own but a
/// `separator_before` flag, so the keyboard walk never lands on one and every
/// [`SidebarMenuItem::run`] fires exactly once per activation.
#[derive(Clone)]
pub struct SidebarMenuItem {
    /// The row's label, e.g. "Rename conversation".
    pub label: String,
    /// The atlas glyph the row leads with.
    pub icon: &'static str,
    /// Destructive rows draw in the error colour (Goble's Delete).
    pub danger: bool,
    /// Draw a hairline separator above this row (DSH's menu groups).
    pub separator_before: bool,
    /// The action the row runs when clicked or Entered.
    pub run: Rc<RefCell<dyn FnMut()>>,
}

/// One session row: leading status slot, title, and a trailing cluster that
/// swaps between the resting cells (harness mark, relative time, pin) and the
/// action button while the row is hovered or its tray is open.
pub struct SidebarSessionRow {
    pub(super) id: String,
    pub(super) group: String,
    pub(super) title: String,
    pub(super) time_label: String,
    pub(super) status: ConversationStatus,
    /// The running spinner's phase, from the app's live-work clock.
    pub(super) phase: f32,
    /// The directory the conversation works in, shown on the hover card.
    pub(super) directory: Option<String>,
    /// The row's raw RFC3339 `updated_at`, for the hover card's long relative
    /// time (the row itself uses the compact label).
    pub(super) updated_at: Option<String>,
    pub(super) harness: String,
    /// A project's conversation leads with the harness mark; a loose
    /// conversation in the "Conversations" group is flush with its card.
    pub(super) leading_mark: bool,
    pub(super) remote: bool,
    pub(super) starred: bool,
    /// Archived rows keep the row's geometry but read as history: muted title,
    /// blank leading slot, no pin, no Star row, and the app blocks opening them.
    pub(super) archived: bool,
    /// The tray rows the app supplies (labels, icons, separators, actions).
    /// Empty means the legacy Star/Delete pair built from the callbacks below.
    pub(super) menu_items: Vec<SidebarMenuItem>,
    /// The window's height, for the tray's flip-above clamp (0 = unknown).
    pub(super) viewport_height: f32,
    pub(super) selected: bool,
    pub(super) hovered: bool,
    pub(super) focus: bool,
    /// Whether the platform's chord modifier is held. While it is, the row
    /// draws its `shortcut_digit` chip in place of the time and hides the
    /// hover strip so the shortcut chip and the actions never share the slot.
    pub(super) command_held: bool,
    /// The 1-based position of this card in the visible list order, when it
    /// advertises a Command-digit shortcut. Only `1..=9` render a chip.
    pub(super) shortcut_digit: Option<u8>,
    pub(super) hover_key: Option<(Rc<RefCell<Option<String>>>, String)>,
    pub(super) drag: Option<Rc<RefCell<SidebarDrag>>>,
    pub(super) drop_handler: Option<Rc<RefCell<dyn FnMut(&str, &str, bool)>>>,
    pub(super) ui: Rc<RefCell<AgentCardUi>>,
    pub(super) on_click: Option<Rc<RefCell<dyn FnMut()>>>,
    pub(super) on_toggle_star: Option<Rc<RefCell<dyn FnMut()>>>,
    pub(super) on_delete: Option<Rc<RefCell<dyn FnMut()>>>,
    /// The hover strip's Archive control: archive the conversation, or restore
    /// it when the row is archived. Absent on a row that offers no archive.
    pub(super) on_quick_archive: Option<Rc<RefCell<dyn FnMut()>>>,
    pub(super) child: Option<Box<dyn Element>>,
    pub(super) tray: Option<Rc<RefCell<Box<dyn Element>>>>,
    pub(super) tray_size: Option<Vector2F>,
    /// The hover card, built when its dwell has elapsed.
    pub(super) hover_card: Option<Rc<RefCell<Box<dyn Element>>>>,
    pub(super) hover_card_size: Option<Vector2F>,
    /// The row's measured title cell, so the marquee knows its travel range.
    pub(super) title_width: f32,
    pub(super) row_size: Option<Vector2F>,
    pub(super) state: InteractiveState,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}

/// The hover card's width (DSH's 244pt card).
pub(super) const HOVER_CARD_WIDTH: f32 = 244.0;

/// The hover card's content inset, inside its [`HOVER_CARD_WIDTH`] box.
pub(super) const HOVER_CARD_PADDING: f32 = 16.0;

/// The title while its row is hovered: the full run, clipped to the row's
/// title cell and scrolled by the marquee offset (DSH's crawl to the far edge).
pub(super) struct SidebarMarqueeTitle {
    pub(super) text: String,
    pub(super) offset: f32,
    pub(super) width: f32,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}

/// The list wrapper that clears a drag the rows never saw released (the pointer
/// let go over the header, or outside the list entirely).
pub struct SidebarList {
    pub(super) child: Box<dyn Element>,
    pub(super) drag: Rc<RefCell<SidebarDrag>>,
    pub(super) size: Option<Vector2F>,
    pub(super) origin: Option<Point>,
}
