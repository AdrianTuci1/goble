pub mod color;
pub mod elements;
pub mod event;
pub mod geometry;
pub mod path_util;
pub mod platform;
pub mod render;
pub mod scene;
pub mod shortcut_platform;
pub mod style;
pub mod syntax;
pub mod test_util;
pub mod theme;
pub mod vim;

/// The provider-reported token accounting, re-exported so a host can hand the
/// transcript its conversation totals without naming `goble-core`.
pub use goble_core::llm::{ContextBreakdown, TokenUsage};
/// The composer context ring's usage snapshot (used tokens, window and the
/// estimated system/tools/messages breakdown its click-open popover draws).
pub use elements::ContextUsage;
pub mod views;

pub use platform::current as platform_current;
pub use shortcut_platform::ShortcutPlatform;

pub use color::{hsv_to_rgb, rgb_to_hsv, ColorU};
pub use elements::diff::{ReviewTab as ReviewTabElement, ReviewTabState as ReviewTabOptions};
pub use elements::{
    tool_fold_key, AgentCard, AgentCardUi, Align, Alignment, AppContext, ApprovalMode, AskUserCard,
    AskUserUi, Avatar, AvatarShape, Axis, Border, Button, ButtonVariant, Caption, ChatAction,
    ChatArtifact, ChatComposer, ChatFragment, ChatFragmentKind, ChatHeader, ChatLayout,
    ChatMessage, ChatMessageBubble, ChatRole, ChatSidebar, Checkbox, Chip, Clipped, Code,
    CommandProposalUi, ConnectorCard, Container, ConversationEntry, ConversationListItem,
    ConversationSidebar, ConversationStatus, CrossAxisAlignment, DecisionBlock, DecisionKind,
    DecisionOutcome, DecisionRequestUi, DecisionScope, DecisionVariant, Dialog, Diff, DiffLayout,
    DiffLine, DiffLineKind, DiffRow, DiffSpec, DiffStats, Divider, Drawer, DrawerAnchor,
    DropdownItem, DropdownMenu, EdgeInsets, Element, EventContext, Expanded, FileDiffView, Fill,
    Flex, Header as UiHeader, Hunk, Icon, IconButton, IconName, KeyHandler, Label, LabelSize,
    LayoutContext, MainAxisAlignment, MainAxisSize, Margin, Modal, Padding, Page, PaintContext,
    Point, PreparedDiff, ProgressBar, QuickActionButton, Rect, ReviewHeader, ReviewTab,
    ReviewTabFile, ReviewTabHeader, ReviewTabState, RightPanel, RoutineItem, RunningIndicator,
    RunningWorkItem, RunningWorkKind, RunningWorkStatus, ScrollState, Scrollable, SearchInput,
    Select, SelectOption, SelectableElement, SelectionMove, Sheet, Sidebar, SidebarItem,
    SizeConstraint, Spacer, SplitDiffRow, SplitNode, SplitRow, Stack, StatusMark, StatusMarkKind,
    SubAgentPanel, SubAgentRow, SubAgentRowStatus, SubAgentStatusCircle, Switch, Tab, TabBar,
    TerminalBlock, TerminalData, TerminalFilter, TerminalLine, TerminalLineKind, TerminalStatus,
    Text, TextArea, TextInput, ThreadListItem, ToggleButton, ToolCall, ToolDisplayMode, Toolbar,
    Topbar, TopbarButton, TranscriptSelection, TurnActivity, TurnStatus, TurnStatusFooter,
    Vector2FExt, WorkDock, WorkGroup, WorkKind, WorkKindCount, WorkRow, WorkSection,
    CHAT_RIGHT_SIDEBAR_WIDTH, CONVERSATION_SIDEBAR_WIDTH, DIALOG_DEFAULT_WIDTH,
    SHEET_DEFAULT_WIDTH,
};
/// The model menu's data and its shared selection, next to the composer that
/// opens it: a host builds the provider groups and hands the composer the same
/// state the DSH-style card above the model chip draws from.
pub use elements::{ModelTrayHarness, ModelTrayModel, ModelTrayState};
pub use geometry::{rectf, size2f, vec2f, PointF, RectF, Size2F, Vector2F};
pub use syntax::highlight;
pub use views::chat_view::ComposerModelTray;
pub use views::chat_view::{
    build_artifact_card, build_changed_files_card, ChatView, MessageReveal,
};
pub use views::settings_view::{SettingsPage, SettingsView};
pub use views::thread_list_view::{ThreadKind, ThreadListEntry, ThreadListView};
pub use views::thread_view::ThreadView;
pub use views::threads_container::ThreadsContainer;
