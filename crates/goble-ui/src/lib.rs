pub mod color;
pub mod elements;
pub mod event;
pub mod geometry;
pub mod platform;
pub mod render;
pub mod scene;
pub mod style;
pub mod syntax;
pub mod test_util;
pub mod theme;
pub mod vim;

/// The provider-reported token accounting, re-exported so a host can hand the
/// transcript its conversation totals without naming `goble-core`.
pub use goble_core::llm::TokenUsage;
pub mod views;

pub use platform::current as platform_current;

pub use color::{hsv_to_rgb, rgb_to_hsv, ColorU};
pub use elements::{
    AgentCard, Align, Alignment, AppContext, ApprovalMode, AskUserCard, AskUserUi, Avatar, AvatarShape, Axis,
    Border, Button, ButtonVariant, Caption, ChatAction, ChatArtifact, ChatComposer, ChatFragment,
    ChatFragmentKind, ChatHeader, ChatLayout, ChatMessage, ChatMessageBubble, ChatRole, ChatSidebar,
    CommandProposalUi,
    Checkbox, Chip, Clipped,
    RoutineItem,
    AgentCardUi, Code, ConnectorCard, Container, ConversationEntry, ConversationListItem,
    ConversationSidebar,
    ConversationStatus, CrossAxisAlignment, Dialog, Diff, DiffLayout, DiffLine, DiffLineKind,
    DiffRow, DiffSpec, DiffStats, FileDiffView, Hunk, PreparedDiff, ReviewHeader, ReviewTab,
    ReviewTabFile, ReviewTabHeader, ReviewTabState, SplitDiffRow, SplitRow,
    Divider, Drawer, DrawerAnchor, DropdownItem,
    DropdownMenu, EdgeInsets, Element, EventContext, Expanded, Fill, Flex,
    Header as UiHeader,
    Icon, IconButton, IconName, KeyHandler, Label, LabelSize, LayoutContext, MainAxisAlignment,
    MainAxisSize,
    Margin, Modal, Padding, Page, PaintContext, Point, QuickActionButton, Rect, RightPanel,
    ProgressBar, RunningIndicator, ScrollState, Scrollable, SearchInput, Select, SelectOption,
    SelectableElement, Sidebar,
    SidebarItem, SizeConstraint, Sheet, Spacer, SplitNode, Stack, SubAgentPanel, SubAgentRow, SubAgentRowStatus,
    Switch, Tab, TabBar, TerminalBlock,
    RunningWorkItem, RunningWorkKind, TerminalData, TerminalFilter, TerminalLine,
    TerminalLineKind, TerminalStatus, Text, TextArea,
    TextInput,
    ToolCall, ToolDisplayMode, tool_fold_key,
    SelectionMove, ThreadListItem, ToggleButton, Toolbar, Topbar, TopbarButton, TranscriptSelection,
    TurnActivity, TurnStatus,
    TurnStatusFooter, Vector2FExt, WorkDock, WorkGroup, WorkKind, WorkKindCount, WorkRow,
    WorkSection,
    CHAT_RIGHT_SIDEBAR_WIDTH, CONVERSATION_SIDEBAR_WIDTH, DIALOG_DEFAULT_WIDTH, SHEET_DEFAULT_WIDTH,
};
pub use geometry::{rectf, size2f, vec2f, PointF, RectF, Size2F, Vector2F};
/// The model menu's data and its shared selection, next to the composer that
/// opens it: a host builds the provider groups and hands the composer the same
/// state the DSH-style card above the model chip draws from.
pub use elements::{ModelTray, ModelTrayHarness, ModelTrayModel, ModelTrayState};
pub use elements::diff::{ReviewTab as ReviewTabElement, ReviewTabState as ReviewTabOptions};
pub use syntax::highlight;
pub use views::chat_view::{ChatView, MessageReveal};
pub use views::chat_view::ComposerModelTray;
pub use views::settings_view::{SettingsPage, SettingsView};
pub use views::thread_list_view::{ThreadKind, ThreadListEntry, ThreadListView};
pub use views::thread_view::ThreadView;
pub use views::threads_container::ThreadsContainer;
