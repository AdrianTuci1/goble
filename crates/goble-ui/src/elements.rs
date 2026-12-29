pub use agent_card::AgentCard;
pub use align::{Align, Alignment};
pub use app_mark::AppMark;
pub use approval_mode::ApprovalMode;
pub use ask_user::{AskUserCard, AskUserUi};
pub use avatar::{Avatar, AvatarShape};
pub use button::{Button, ButtonVariant};
pub use caption::Caption;
pub use caret::{caret_beam, CaretShape, CARET_HEIGHT};
pub use chat_composer::{
    command_program, ChatComposer, CommandProposalUi, DecisionBlock, DecisionKind, DecisionOutcome,
    DecisionRequestUi, DecisionScope, DecisionVariant, DiffFileStat, DiffSummary, QueuedInsertChip,
    AGENT_COMPOSER_BOTTOM_GUTTER, COMPOSER_CARD_GUTTER, COMPOSER_CARD_INSET, COMPOSER_CARD_RADIUS,
    COMPOSER_EDITOR_MAX_HEIGHT, COMPOSER_EDITOR_MIN_HEIGHT, COMPOSER_FOOTER_GAP,
    COMPOSER_FOOTER_HEIGHT, COMPOSER_INPUT_MIN_HEIGHT, COMPOSER_INPUT_RADIUS, COMPOSER_SEND_SIZE,
};
pub use chat_content::{
    tool_fold_key, ChatAction, ChatArtifact, ChatFragment, ChatFragmentKind, ChatMessage, ChatPlan,
    ChatRole, PlanStep, PlanStepStatus, RunningWorkItem, RunningWorkKind, RunningWorkPanelState,
    RunningWorkStatus, RunningWorkSummary, StatusMark, StatusMarkKind, SubAgentPanel, SubAgentRow,
    SubAgentRowStatus, SubAgentStatusCircle, ToolCall, ToolDisplayMode, WorkDock, WorkGroup,
    WorkRow, WorkSection,
};
pub use chat_header::ChatHeader;
pub use chat_layout::{ChatLayout, CHAT_RIGHT_SIDEBAR_WIDTH};
pub use chat_sidebar::{ChatSidebar, RoutineItem, CHAT_SIDEBAR_WIDTH};
pub use conversation_list_item::{
    harness_accent, harness_bar_mark, harness_icon, harness_mark, AgentCardUi,
    ConversationListItem, ConversationStatus,
};
pub use conversation_sidebar::{
    ConversationEntry, ConversationSidebar, CONVERSATION_SIDEBAR_WIDTH,
};
pub use dialog::{Dialog, DIALOG_DEFAULT_WIDTH};
pub use diff::{
    build_split_rows, parse_unified_diff, split_rows, Diff, DiffLayout, DiffLine, DiffLineKind,
    DiffRow, DiffSpec, DiffStats, FileDiffView, Hunk, PreparedDiff, ReviewHeader, ReviewTab,
    ReviewTabFile, ReviewTabHeader, ReviewTabState, SplitDiffRow, SplitRow,
};
pub mod markdown;
pub mod media_preview;
pub use accent::{
    chip_fill, contrast_ink, highlight_band, highlight_ink, readable_accent, CHIP_BG_MIX,
    HIGHLIGHT_BG_MIX, MIN_ACCENT_CONTRAST,
};
pub use chat_message_bubble::{
    decode_image_bytes_cancellable, decode_image_path, decode_image_path_cancellable,
    image_extension_supported, image_format_label,
    wait_for_image_decodes, ChatMessageBubble, DecodedImage, FileImageView, ImageCacheStats,
    ImageDecodeError, ImageFitMode, ImagePreview, ImagePreviewState,
};
pub use checkbox::Checkbox;
pub use chip::Chip;
pub use clipped::Clipped;
pub use code::Code;
pub use command_approval::{
    command_approval_card, decision_card, CommandApprovalState, DecisionHandler,
    APPROVAL_BODY_MAX_HEIGHT, APPROVAL_EDITOR_MAX_HEIGHT, APPROVAL_FOLLOW_UP_MAX_HEIGHT,
};
pub use composer_button::{ComposerButton, COMPOSER_CONTROL_RADIUS};
pub use composer_overlay::{ComposerOverlay, OverlayPanelState};
pub use connector_card::ConnectorCard;
pub use constrained_box::ConstrainedBox;
pub use container::Container;
pub use content_lane::{
    lane_column, lane_handle_width, lane_is_active, resolve_content_width, ContentLane, LaneEdge,
    CONTENT_LANE_HANDLE_GAP, CONTENT_LANE_HANDLE_HIDE_GUTTER, CONTENT_LANE_HANDLE_LINE_HEIGHT,
    CONTENT_LANE_HANDLE_LINE_WIDTH, CONTENT_LANE_HANDLE_WIDTH, CONTENT_LANE_MARGIN_BUDGET,
    CONTENT_LANE_MIN_ACTIVE_COLUMN, CONTENT_LANE_MIN_CONTENT_WIDTH, CONTENT_LANE_PASSIVE_MAX_WIDTH,
    CONTENT_LANE_PASSIVE_MIN_WIDTH, CONTENT_LANE_PASSIVE_RATIO,
};
pub use context_pill::{ContextPill, PillTraySide, CONTEXT_PILL_HEIGHT, CONTEXT_PILL_LABEL_SIZE};
pub use context_ring::{
    context_usage_fraction, format_context_tokens, ContextRing, ContextRingPopover, ContextUsage,
    CONTEXT_MESSAGES_COLOR, CONTEXT_PANEL_MAX_HEIGHT, CONTEXT_PANEL_MIN_WIDTH, CONTEXT_PANEL_WIDTH,
    CONTEXT_RING_HIT_PAD, CONTEXT_RING_SIZE, CONTEXT_RING_STROKE, CONTEXT_SYSTEM_COLOR,
    CONTEXT_TOOLS_COLOR, CONTEXT_USAGE_MENU_ID,
};
pub use conversation_card::{ConversationCard, ConversationCardStatus, CARD_RAIL_WIDTH};
pub use credential_card::{
    CredentialAction, CredentialActionCallback, CredentialCard, CredentialEnvironment,
    CredentialKind, CredentialRequest, CredentialScope, CREDENTIAL_CARD_MAX_WIDTH,
};
pub use divider::Divider;
pub use drawer::{Drawer, DrawerAnchor};
pub use dropdown_menu::{DropdownItem, DropdownMenu};
pub use edge_fade::{EdgeFade, EdgeFadeEdge, CHAT_EDGE_FADE_HEIGHT};
pub use empty::Empty;
pub use expanded::Expanded;
pub use file_attachment::{
    attachment_basename, FileAttachmentRow, FileAttachmentTag, FILE_ATTACHMENT_TAG_FONT_SIZE,
    FILE_ATTACHMENT_TAG_GAP, FILE_ATTACHMENT_TAG_HEIGHT, FILE_ATTACHMENT_TAG_ICON_GAP,
    FILE_ATTACHMENT_TAG_ICON_SIZE, FILE_ATTACHMENT_TAG_LINE_HEIGHT,
    FILE_ATTACHMENT_TAG_MAX_WIDTH, FILE_ATTACHMENT_TAG_PAD_X, FILE_ATTACHMENT_TAG_RADIUS,
};
pub use file_icon::{file_icon, file_icon_name, FileTypeIcon};
pub use flex::Flex;
pub use header::Header;
pub use history::HistoryLoadStatus;
pub use hover_button::HoverButton;
pub use hover_chip::{HoverChipLayer, HoverChipRegistry};
pub use hover_row::HoverRow;
pub(crate) use icon::icon_atlas_name;
pub use icon::{Icon, IconName};
pub use icon_button::IconButton;
pub use inline_text::{
    code_chip_background, resolve_span as resolve_inline_span, InlineText, TextSpan,
};
pub use key_handler::KeyHandler;
pub use label::{Label, LabelSize};
pub use markdown::parse_markdown;
pub use media_preview::{
    format_media_time, VideoCanvas, VideoPlaybackState, VideoSeekBar, VideoStatus,
};
pub use memo::MemoizedElement;
pub use modal::Modal;
pub use model_tray::{
    level_label, model_tray_display_label, model_tray_selections, provider_icon, ComposerModelTray,
    ModelTrayHarness, ModelTrayModel, ModelTrayPane, ModelTraySelection, ModelTrayState,
    MODEL_MENU_ICON_SIZE, MODEL_MENU_MAX_HEIGHT_FACTOR, MODEL_MENU_RADIUS, MODEL_MENU_WIDTH,
    MODEL_TRAY_MENU_ID, MODEL_TRAY_ROWS, TEAMWORK_PANE_DESCRIPTION, TEAMWORK_PANE_WIDTH,
};
pub use open_menu::{MenuClose, MenuId, MenuPointer, OpenMenus, DEFAULT_MENU_ID};
pub use padding::Padding;
pub use page::Page;
pub use photo_attachment::{
    composer_photo_tile, is_photo_attachment, photo_display_name, photo_lightbox, PhotoCloseButton,
    PhotoFrame, PhotoGrid, COMPOSER_PHOTO_CLOSE_SIZE, COMPOSER_PHOTO_GAP, COMPOSER_PHOTO_RADIUS,
    COMPOSER_PHOTO_SIZE, TRANSCRIPT_PHOTO_GAP, TRANSCRIPT_PHOTO_MAX_HEIGHT,
    TRANSCRIPT_PHOTO_MAX_WIDTH, TRANSCRIPT_PHOTO_RADIUS,
};
pub use pinned_scroll::PinnedScrollBody;
pub use pointer_menu::PointerMenu;
pub use popup_menu::{
    PanelScroll, PopupMenu, PopupMenuItem, PopupMenuPosition, PopupMenuSearch, PopupMenuStyle,
    MENU_MAX_VISIBLE_ROWS,
};
pub use progress_bar::ProgressBar;
pub use queued_messages::{
    queued_action_widths, QueuedMessagesCard, QUEUED_ACTIONS_WIDTH, QUEUED_ROW_HEIGHT,
};
pub use quick_action_button::QuickActionButton;
pub use rect::Rect;
pub use right_panel::RightPanel;
pub use row_cache::ChatRowCache;
pub use running_indicator::{RunningIndicator, SPINNER_FRAMES};
pub use scrollable::{ScrollState, Scrollable};
pub use search_input::SearchInput;
pub use select::{Select, SelectOption};
pub use settings::{
    SettingsButton, SettingsFold, SettingsNav, SettingsNavGroup, SettingsNavItem, SettingsNotice,
    SettingsNoticeKind, SettingsPathField, SettingsRow, SettingsRowStatus, SettingsRowStatusKind,
    SettingsSecretField, SettingsSection, SettingsSelect, SettingsSlider, SettingsTextField,
    SettingsToggle, SETTINGS_CONTROL_HEIGHT, SETTINGS_CONTROL_MIN_WIDTH, SETTINGS_CONTROL_RADIUS,
    SETTINGS_GROUP_RADIUS, SETTINGS_NAV_ROW_HEIGHT, SETTINGS_PAGE_MAX_WIDTH, SETTINGS_PAGE_PADDING,
    SETTINGS_RAIL_WIDTH, SETTINGS_ROW_HINT_LINE_HEIGHT, SETTINGS_ROW_HINT_SIZE,
    SETTINGS_ROW_H_PADDING, SETTINGS_ROW_LABEL_SIZE, SETTINGS_ROW_V_PADDING, SETTINGS_SECTION_GAP,
    SETTINGS_SELECT_RADIUS,
};
pub use sheet::{Sheet, SHEET_DEFAULT_WIDTH};
pub use shell::{ActiveView, SettingsTab, ShellState, ShellView, SidebarMode};
pub use shortcut_hints::{key_has_icon, ShortcutHint, ShortcutHints};
pub use sidebar::Sidebar;
pub use sidebar_item::SidebarItem;
pub use slash_menu::{
    slash_menu_open, DraftTrigger, ModelMenu, SlashMenu, SlashMenuItem, SlashMenuScroll,
    SLASH_MENU_ROWS,
};
pub use spacer::Spacer;
pub use split::SplitNode;
pub use stack::Stack;
pub use switch::Switch;
pub use switch_visual::{live_accent, reset_switch_animation, DEFAULT_SWITCH_ACCENT};
pub use tab_bar::{Tab, TabBar};
pub use teamwork_switch::{
    TeamworkSwitch, TEAMWORK_CONTROL_HEIGHT, TEAMWORK_TRACK_HEIGHT, TEAMWORK_TRACK_WIDTH,
};
pub use terminal_block::{
    filter_option_labels, terminal_block, terminal_block_styled, terminal_block_with_cursor_styled,
    terminal_block_with_selection, terminal_block_with_selection_styled, TerminalBlock,
    TerminalBlockCursor, TerminalBlockPlumbing, TerminalCopyHandler, TerminalCursorShape,
    TerminalData, TerminalFilter, TerminalLine, TerminalLineGeometry, TerminalLineKind,
    TerminalMeta, TerminalStatus, TerminalTextSelection, TerminalTextStyle,
};
pub use terminal_grid::{GridRange, TerminalGrid, DEFAULT_FONT_SIZE, DEFAULT_LINE_HEIGHT};
pub use text::Text;
pub use text_area::{LineRuns, TextArea};
pub use text_input::TextInput;
pub use text_selection::{
    RunMetrics, SelectableLine, SelectableText, SelectedFragment, SelectionMove, SelectionPoint,
    SelectionRun, TranscriptSelection,
};
pub use thread_list_item::ThreadListItem;
pub use titlebar::TitleBar;
pub use toggle_button::ToggleButton;
pub use toolbar::Toolbar;
pub use tooltip::{queue_message_tooltip, Tooltip, TooltipPosition};
pub use topbar::{Topbar, TopbarButton};
pub use turn_status::{TurnActivity, TurnStatus, TurnStatusFooter, WorkKind, WorkKindCount};
pub use wrap::Wrap;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::color::ColorU;
use crate::event::DispatchedEvent;
use crate::geometry::{vec2f, PointF, RectF, Size2F, Vector2F};
use crate::scene::ZIndex;

/// Constraints passed to an element during layout.
#[derive(Clone, Copy, Debug, Default)]
pub struct SizeConstraint {
    pub min: Vector2F,
    pub max: Vector2F,
}

impl SizeConstraint {
    pub fn new(min: Vector2F, max: Vector2F) -> Self {
        Self { min, max }
    }

    pub fn width(&self) -> f32 {
        self.max.x
    }

    pub fn height(&self) -> f32 {
        self.max.y
    }

    pub fn tight(size: Vector2F) -> Self {
        Self {
            min: size,
            max: size,
        }
    }

    pub fn loose(max: Vector2F) -> Self {
        Self {
            min: Vector2F::zero(),
            max,
        }
    }
}

/// Context available during layout.
#[derive(Default)]
pub struct LayoutContext;

/// Context available after layout.
#[derive(Default)]
pub struct AfterLayoutContext;

/// Context available during painting.
pub struct PaintContext {
    pub renderer: Option<crate::render::Renderer>,
    /// Logical pointer position (window coordinates). Hover is computed at
    /// paint time from this, because the tree is rebuilt every frame, so
    /// element-local hover state would otherwise be reset before it is drawn.
    pub cursor_position: Vector2F,
    /// Whether the pointer is currently over the window. When the pointer
    /// leaves the window there is no hover.
    pub cursor_inside: bool,
    /// The rectangles the open menu painted on the last frame, seeded by the
    /// root view before the tree paints. While the pointer is on one of them the
    /// menu owns it: hovering belongs to the menu, and nothing painted behind it
    /// (a row, a pill, a tooltip) may read the pointer as being over it. This is
    /// the immediate-mode counterpart of the web's topmost hit-testing for a
    /// portal-rendered menu.
    pub open_menu_surfaces: Vec<RectF>,
    /// How deep inside the open menu's own paint the current query is. The
    /// menu's panel, rows and tray paint with this raised so `hovered` still
    /// answers true for them; everything painted before it (the elements it
    /// covers) sees zero and is told the pointer is not over it.
    pub menu_surface_depth: u32,
}

impl PaintContext {
    pub fn new(renderer: crate::render::Renderer) -> Self {
        Self {
            renderer: Some(renderer),
            cursor_position: vec2f(0.0, 0.0),
            cursor_inside: false,
            open_menu_surfaces: Vec::new(),
            menu_surface_depth: 0,
        }
    }

    /// True when the given bounds contain the current pointer. Used at paint
    /// time for hover overlays; returns false when the pointer is outside.
    ///
    /// The open menu owns the pointer over its own surface: elements painted
    /// behind it (rows, pills, tooltips) are told the pointer is not over them,
    /// however their bounds overlap the menu. Elements painting *inside* the
    /// menu raise [`Self::enter_menu_surface`] first, so the menu itself keeps
    /// its hover.
    pub fn hovered(&self, bounds: RectF) -> bool {
        if !self.cursor_inside
            || !crate::elements::interactive::contains(bounds, self.cursor_position)
        {
            return false;
        }
        !(self.menu_surface_depth == 0 && self.pointer_on_open_menu())
    }

    /// Whether the pointer is on the open menu's surface.
    pub fn pointer_on_open_menu(&self) -> bool {
        self.cursor_inside
            && self.open_menu_surfaces.iter().any(|surface| {
                crate::elements::interactive::contains(*surface, self.cursor_position)
            })
    }

    /// Mark the start of painting an open menu's own surface. While raised,
    /// `hovered` answers for the menu instead of treating the surface as an
    /// obstacle. Balanced by [`Self::leave_menu_surface`].
    pub fn enter_menu_surface(&mut self) {
        self.menu_surface_depth = self.menu_surface_depth.saturating_add(1);
    }

    /// Mark the end of painting an open menu's own surface.
    pub fn leave_menu_surface(&mut self) {
        self.menu_surface_depth = self.menu_surface_depth.saturating_sub(1);
    }
}

impl Default for PaintContext {
    fn default() -> Self {
        Self {
            renderer: Some(crate::render::Renderer::new()),
            cursor_position: vec2f(0.0, 0.0),
            cursor_inside: false,
            open_menu_surfaces: Vec::new(),
            menu_surface_depth: 0,
        }
    }
}

/// Context available during event dispatch.
#[derive(Default)]
pub struct EventContext;

/// Generic application context.
#[derive(Clone)]
pub struct AppContext {
    pub theme: crate::theme::Theme,
    /// A handle the UI uses to request window-level changes (e.g. toggling
    /// fullscreen). The platform event loop installs a real handler once the
    /// window exists; calls before that are no-ops.
    pub window_control: crate::platform::window::WindowControl,
    /// Whole-app zoom factor (1.0 = 100%). Shared (`Rc`) so the platform event
    /// loop can adjust it on Cmd+Plus/Minus/0 while each frame reads the value
    /// for the layout constraint and render scale. Clamped to `0.5..=2.0`.
    pub ui_zoom: Rc<RefCell<f32>>,
    /// The hover chips queued while painting the current frame.
    ///
    /// An element that hovers a box over itself (see `Tooltip`) queues it here
    /// instead of drawing it in its own paint pass, where anything painted after
    /// that element would cover it, and the root's last-painted layer
    /// (`HoverChipLayer`) draws the queue. Shared (`Rc`) so the clones the
    /// platform hands each frame reach the same registry, and drained by that
    /// layer every frame so a chip cannot survive into a later one.
    pub hover_chips: Rc<RefCell<hover_chip::HoverChipRegistry>>,
    /// Counts the scroll regions that actually moved while events were
    /// dispatched. The platform reads it around a wheel event: a delta with
    /// nowhere to go (a region already at its end) needs no frame, and a
    /// momentum glide that stops moving has run out of content to travel.
    pub scroll_moves: Rc<Cell<u64>>,
    /// Whether a mouse button is held. The window keeps this current while it
    /// dispatches pointer input; an element that is rebuilt every frame reads
    /// it to know a press that started on it is still dragging.
    pub pointer_down: Rc<Cell<bool>>,
    /// A backdrop press that dismissed a modal dialog. The matching release is
    /// swallowed even after the dialog's frame was rebuilt and the dialog is
    /// closed, so it cannot click the control or row the scrim uncovered.
    pub modal_dismiss_press: Rc<Cell<bool>>,
    /// Where the pointer was when the last pointer event ran, when the host
    /// reports one. A wheel event carries its own position in the real window;
    /// this is the fallback a momentum glide (which has no pointer of its own)
    /// and a host that only publishes moves can read.
    pub pointer_position: Rc<Cell<Option<Vector2F>>>,
    /// The window's one open-menu state: which menu is up, how to close it and
    /// the surface it owns. Shared (`Rc`) so every menu element, the root view
    /// and the app state that mirrors it see the same state. See
    /// [`OpenMenus`](crate::elements::OpenMenus).
    pub open_menus: OpenMenus,
    /// The window's logical size in points, published by the root view before
    /// the tree lays out and by the platform before a frame. Shared (`Rc`) so a
    /// menu rebuilt deep in the tree can re-measure, flip and clamp against the
    /// real window on a resize instead of the local box a pane gave it. A zero
    /// size means "not known yet" (an element laid out loose in a test).
    pub window_size: Rc<Cell<Vector2F>>,
    /// Device pixels per logical point for the frame being laid out: the
    /// display's scale factor times the app zoom. Text is rasterized at
    /// `font_size * render_scale` and fontdue rounds every glyph's advance up
    /// to a whole device pixel, so a caret measured in logical points has to
    /// use that same physical budget to land on the glyph boundary. Published
    /// by the platform before layout (and by the headless preview rasterizer);
    /// `1.0` is the logical/1x answer every host that does not publish one
    /// gets.
    pub render_scale: Rc<Cell<f32>>,
    /// Decoded-image LRU and off-thread decode channels shared by every clone
    /// of this context: transcript bubbles and the file viewer use one cache.
    /// Public so `..AppContext::default()` builds outside this crate; its
    /// internals stay private to the UI crate.
    pub image_cache: ImageCacheHandle,
}

/// Shared handle to one app context's decoded-image LRU and decode channels.
/// It is opaque to hosts: read it through [`AppContext::image_cache_stats`] or
/// wait on it through [`AppContext::wait_for_image_decodes`].
#[derive(Clone)]
pub struct ImageCacheHandle {
    cache: Rc<RefCell<chat_message_bubble::image::ImageRuntime>>,
    pending: Rc<Cell<usize>>,
}

impl ImageCacheHandle {
    fn new() -> Self {
        let pending = Rc::new(Cell::new(0));
        let cache = Rc::new(RefCell::new(
            chat_message_bubble::image::ImageRuntime::new(Rc::clone(&pending)),
        ));
        Self { cache, pending }
    }
}

impl Default for AppContext {
    fn default() -> Self {
        Self {
            theme: crate::theme::Theme::default(),
            window_control: crate::platform::window::WindowControl::default(),
            ui_zoom: Rc::new(RefCell::new(1.0)),
            hover_chips: Rc::new(RefCell::new(hover_chip::HoverChipRegistry::default())),
            scroll_moves: Rc::new(Cell::new(0)),
            pointer_down: Rc::new(Cell::new(false)),
            modal_dismiss_press: Rc::new(Cell::new(false)),
            pointer_position: Rc::new(Cell::new(None)),
            open_menus: OpenMenus::default(),
            window_size: Rc::new(Cell::new(Vector2F::zero())),
            render_scale: Rc::new(Cell::new(1.0)),
            image_cache: ImageCacheHandle::new(),
        }
    }
}

impl AppContext {
    /// The decoded-image cache counters for this context.
    pub fn image_cache_stats(&self) -> ImageCacheStats {
        self.image_cache.cache.borrow().stats()
    }

    /// Whether any image decode requested on this context is still pending.
    pub fn image_decodes_pending(&self) -> bool {
        self.image_cache.cache.borrow().has_pending()
    }

    /// A shared counter of pending image decodes, for the frame clock.
    pub fn image_pending_counter(&self) -> Rc<Cell<usize>> {
        Rc::clone(&self.image_cache.pending)
    }

    /// Wait until every image decode requested on this context has landed.
    /// Returns `false` on timeout; deterministic for tests and shutdown.
    pub fn wait_for_image_decodes(&self, timeout: std::time::Duration) -> bool {
        wait_for_image_decodes(self, timeout)
    }

    pub(crate) fn image_runtime(&self) -> &Rc<RefCell<chat_message_bubble::image::ImageRuntime>> {
        &self.image_cache.cache
    }

    /// The window's one open-menu state.
    pub fn menus(&self) -> &OpenMenus {
        &self.open_menus
    }

    /// The window's logical size, when the host has measured one. A zero axis
    /// means the frame has not published a size yet.
    pub fn window_size(&self) -> Option<Vector2F> {
        let size = self.window_size.get();
        (size.x > 0.0 && size.y > 0.0).then_some(size)
    }

    /// Publish the window's logical size for the menus and hover cards that
    /// flip and clamp against it.
    pub fn set_window_size(&self, size: Vector2F) {
        if size.x.is_finite() && size.y.is_finite() && size.x > 0.0 && size.y > 0.0 {
            self.window_size.set(size);
        }
    }

    /// Device pixels per logical point for the frame being laid out.
    ///
    /// The renderer rasterizes text at `font_size * render_scale`, so elements
    /// that place a caret or chain separately drawn runs must measure their pen
    /// at that same physical size and divide back. A host that never publishes
    /// a scale gets the 1x logical answer.
    pub fn render_scale(&self) -> f32 {
        let scale = self.render_scale.get();
        if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        }
    }

    /// Publish the frame's device-pixel ratio (display scale times app zoom).
    pub fn set_render_scale(&self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            self.render_scale.set(scale);
        }
    }

    /// Where the pointer last was, if the host reports pointer events.
    pub fn pointer_position(&self) -> Option<Vector2F> {
        self.pointer_position.get()
    }

    /// Publish the pointer's latest position for wheel and momentum routing.
    pub fn set_pointer_position(&self, position: Vector2F) {
        if position.x.is_finite() && position.y.is_finite() {
            self.pointer_position.set(Some(position));
        }
    }

    /// The pointer left the window: no surface under it owns the next wheel.
    pub fn clear_pointer_position(&self) {
        self.pointer_position.set(None);
    }
}

impl AppContext {
    /// How many scroll regions have moved so far. A caller compares this around
    /// an event to know whether the event changed anything on screen.
    pub fn scroll_moves(&self) -> u64 {
        self.scroll_moves.get()
    }

    /// Record that a scroll region moved while handling an event.
    pub fn note_scroll_move(&self) {
        self.scroll_moves.set(self.scroll_moves.get() + 1);
    }
}

/// A point in element-space, including a z-index for stacking.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    xy: Vector2F,
    z_index: ZIndex,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self {
            xy: vec2f(x, y),
            z_index: ZIndex(0),
        }
    }

    pub fn from_vec2f(xy: Vector2F, z_index: ZIndex) -> Self {
        Self { xy, z_index }
    }

    pub fn x(&self) -> f32 {
        self.xy.x
    }

    pub fn y(&self) -> f32 {
        self.xy.y
    }

    pub fn xy(&self) -> Vector2F {
        self.xy
    }

    pub fn z_index(&self) -> ZIndex {
        self.z_index
    }

    pub fn with_z_index(mut self, z_index: ZIndex) -> Self {
        self.z_index = z_index;
        self
    }
}

impl Default for Point {
    fn default() -> Self {
        Self::new(0.0, 0.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axis {
    #[default]
    Horizontal,
    Vertical,
}

impl Axis {
    pub fn invert(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }

    pub fn to_point(self, main: f32, cross: f32) -> Vector2F {
        match self {
            Self::Horizontal => vec2f(main, cross),
            Self::Vertical => vec2f(cross, main),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisOrientation {
    Normal,
    Reverse,
}

impl Default for AxisOrientation {
    fn default() -> Self {
        Self::Normal
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MainAxisAlignment {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CrossAxisAlignment {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MainAxisSize {
    #[default]
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Fill {
    #[default]
    None,
    Solid(ColorU),
}

impl From<ColorU> for Fill {
    fn from(color: ColorU) -> Self {
        Fill::Solid(color)
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Margin {
    top: f32,
    left: f32,
    bottom: f32,
    right: f32,
}

impl Margin {
    pub const fn uniform(margin: f32) -> Self {
        Self {
            top: margin,
            left: margin,
            bottom: margin,
            right: margin,
        }
    }

    pub const fn with_left(mut self, margin: f32) -> Self {
        self.left = margin;
        self
    }

    pub const fn with_right(mut self, margin: f32) -> Self {
        self.right = margin;
        self
    }

    pub const fn with_top(mut self, margin: f32) -> Self {
        self.top = margin;
        self
    }

    pub const fn with_bottom(mut self, margin: f32) -> Self {
        self.bottom = margin;
        self
    }

    pub fn top(&self) -> f32 {
        self.top
    }
    pub fn left(&self) -> f32 {
        self.left
    }
    pub fn bottom(&self) -> f32 {
        self.bottom
    }
    pub fn right(&self) -> f32 {
        self.right
    }
}

pub use crate::style::EdgeInsets;

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub struct Border {
    width: f32,
    color: Fill,
    top: bool,
    left: bool,
    bottom: bool,
    right: bool,
}

impl Border {
    pub const fn new(width: f32) -> Self {
        Self {
            width,
            color: Fill::None,
            top: false,
            left: false,
            bottom: false,
            right: false,
        }
    }

    pub fn all(width: f32) -> Self {
        Self {
            width,
            color: Fill::None,
            top: true,
            left: true,
            bottom: true,
            right: true,
        }
    }

    /// Only the trailing edge: the seam under a topbar band.
    pub fn bottom(width: f32) -> Self {
        Self {
            width,
            color: Fill::None,
            top: false,
            left: false,
            bottom: true,
            right: false,
        }
    }

    /// Only the leading edge: the rule that separates an inner rail from the
    /// content beside it.
    pub fn left(width: f32) -> Self {
        Self {
            width,
            color: Fill::None,
            top: false,
            left: true,
            bottom: false,
            right: false,
        }
    }

    pub fn with_border_fill<F: Into<Fill>>(mut self, fill: F) -> Self {
        self.color = fill.into();
        self
    }

    pub fn with_border_color(mut self, color: ColorU) -> Self {
        self.color = Fill::Solid(color);
        self
    }
}

impl From<ColorU> for Border {
    fn from(value: ColorU) -> Self {
        Border::all(1.0).with_border_color(value)
    }
}

pub trait Vector2FExt {
    fn along(self, axis: Axis) -> f32;
    fn project_onto(self, axis: Axis) -> Vector2F;
}

impl Vector2FExt for Vector2F {
    fn along(self, axis: Axis) -> f32 {
        match axis {
            Axis::Horizontal => self.x,
            Axis::Vertical => self.y,
        }
    }

    fn project_onto(self, axis: Axis) -> Vector2F {
        match axis {
            Axis::Horizontal => vec2f(self.x, 0.0),
            Axis::Vertical => vec2f(0.0, self.y),
        }
    }
}

/// The core UI element trait.
pub trait Element {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F;

    fn after_layout(&mut self, _ctx: &mut AfterLayoutContext, _app: &AppContext) {}

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext);

    fn size(&self) -> Option<Vector2F>;

    fn origin(&self) -> Option<Point>;

    fn z_index(&self) -> Option<ZIndex> {
        self.origin().map(|p| p.z_index())
    }

    fn bounds(&self) -> Option<RectF> {
        self.origin().and_then(|p| {
            self.size()
                .map(|s| RectF::new(PointF::new(p.x(), p.y()), Size2F::new(s.x, s.y)))
        })
    }

    fn parent_data(&self) -> Option<&dyn Any> {
        None
    }

    /// Optional accessible name a host can expose to assistive technology.
    ///
    /// This is never painted: hover/focus surfaces are visual chips and
    /// tooltips, while a compact file mention or attachment tag may carry its
    /// full path and line position here for screen readers without showing it
    /// visibly.
    fn accessibility_label(&self) -> Option<&str> {
        None
    }

    /// Whether the element has a reason to be redrawn without any new input: a
    /// live turn, a command still printing, a spinner. The platform keeps the
    /// frame clock running while anything answers `true` and lets the window
    /// idle otherwise, so an unchanged screen is not repainted at the display's
    /// refresh rate.
    fn wants_animation(&self) -> bool {
        false
    }

    fn flex_grow(&self) -> Option<f32> {
        None
    }

    fn as_selectable_element(&self) -> Option<&dyn SelectableElement> {
        None
    }

    fn dispatch_event(
        &mut self,
        _event: &DispatchedEvent,
        _ctx: &mut EventContext,
        _app: &AppContext,
    ) -> bool {
        false
    }

    fn finish(self) -> Box<dyn Element>
    where
        Self: 'static + Sized,
    {
        Box::new(self)
    }
}

/// Marker trait for elements that support text selection.
pub trait SelectableElement {
    fn selection_bounds(&self) -> Option<RectF>;
}

/// Helper trait for elements that can contain children.
pub trait ParentElement: Element {
    fn add_child(&mut self, child: Box<dyn Element>);
    fn add_children(&mut self, children: impl IntoIterator<Item = Box<dyn Element>>);
}

impl<T> ParentElement for T
where
    T: Element + Extend<Box<dyn Element>>,
{
    fn add_child(&mut self, child: Box<dyn Element>) {
        self.extend(Some(child));
    }

    fn add_children(&mut self, children: impl IntoIterator<Item = Box<dyn Element>>) {
        self.extend(children);
    }
}

pub mod accent;
pub mod agent_card;
pub mod align;
pub mod app_mark;
pub mod approval_mode;
pub mod ask_user;
pub mod avatar;
pub mod button;
pub mod caption;
pub mod caret;
pub mod chat_composer;
pub mod chat_content;
pub mod chat_header;
pub mod chat_layout;
pub mod chat_message_bubble;
pub mod chat_sidebar;
pub mod chat_typography;
pub mod checkbox;
pub mod chip;
pub mod clipped;
pub mod code;
pub mod command_approval;
pub mod composer_button;
pub mod composer_overlay;
pub mod connector_card;
pub mod constrained_box;
pub mod container;
pub mod content_lane;
pub mod context_pill;
pub mod context_ring;
pub mod conversation_card;
pub mod conversation_list_item;
pub mod conversation_sidebar;
pub mod credential_card;
pub mod dialog;
pub mod diff;
pub mod divider;
pub mod drawer;
pub mod dropdown_menu;
pub mod empty;
pub mod expanded;
pub mod file_attachment;
pub mod file_icon;
pub mod flex;
pub mod group_chat_message;
pub mod group_chat_message_group;
mod history;
mod memo;
pub use group_chat_message::GroupChatMessage;
pub use group_chat_message_group::GroupChatMessageGroup;
pub mod edge_fade;
pub mod header;
pub mod hover_button;
pub mod hover_chip;
pub mod hover_row;
pub mod icon;
pub mod icon_button;
pub mod inline_text;
pub mod interactive;
pub mod key_handler;
pub mod label;
pub mod modal;
pub mod model_tray;
pub mod open_menu;
pub mod padding;
pub mod page;
pub mod pinned_scroll;
pub mod photo_attachment;
pub mod pointer_menu;
pub mod popover;
pub mod popup_menu;
pub mod progress_bar;
pub mod queued_messages;
pub mod quick_action_button;
pub mod rect;
pub mod right_panel;
mod row_cache;
pub mod running_indicator;
pub mod scrollable;
pub mod search_input;
pub mod select;
pub mod settings;
pub mod sheet;
pub mod shell;
pub mod shortcut_hints;
pub mod sidebar;
pub mod sidebar_item;
pub mod slash_menu;
pub mod spacer;
pub mod split;
pub mod stack;
pub mod switch;
pub mod switch_visual;
pub mod tab_bar;
mod table_grid;
pub mod teamwork_switch;
pub mod terminal_block;
pub mod terminal_grid;
pub mod text;
pub mod text_area;
pub mod text_input;
pub mod text_selection;
pub mod thread_list_item;
pub mod titlebar;
pub mod toggle_button;
pub mod toolbar;
pub mod tooltip;
pub mod topbar;
pub mod turn_status;
pub mod wrap;
