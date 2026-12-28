//! Real operating-system notifications and sounds for agent events.
//!
//! The settings page has always owned the notification switches
//! (`app.agent_notifications`, `app.agent_sounds`, `app.agent_sound_volume`);
//! this module makes them drive real delivery:
//!
//! * agent events (approval/question = action needed, turn/sub-agent end) are
//!   turned into a [`NotificationRequest`] with the app name, title, body and
//!   the conversation it belongs to;
//! * [`NotificationPolicy`] decides whether the event should reach the user at
//!   all — gated by settings, suppressed for the focused/visible conversation,
//!   deduplicated and throttled per conversation and event kind;
//! * a [`NotificationBackend`] performs the actual delivery. The production
//!   backend is [`CommandBackend`] (macOS `UNUserNotificationCenter` / native
//!   sound, Linux `notify-send` / freedesktop sound player, Windows native
//!   toast / WPF sound), and it fails honestly with [`DeliveryResult::Unsupported`]
//!   or [`DeliveryResult::Failed`] when the platform/tool/session is missing.
//!   Tests inject [`RecordingBackend`] or a `CommandBackend` pointed at fake
//!   executables on `PATH`.
//!
//! The notification click queue is drained by the frame loop
//! ([`UiState::poll_notification_clicks`]), which opens and focuses the
//! conversation named by the clicked notification.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use goble_desktop_service::DesktopState;

use crate::state::{InboxItem, InboxKind, SideTabKind, UiState, SIDE_AGENT_PANE_ID};

/// The application name shown by the OS notification.
pub const APP_NAME: &str = "Goble";
/// Default agent sound volume, matching the settings schema.
pub const DEFAULT_VOLUME: u8 = 100;
/// Minimum interval between notifications for the same conversation and event.
pub const DEFAULT_THROTTLE: Duration = Duration::from_secs(10);
/// Duplicate suppression window for the exact same event text.
pub const DEFAULT_DEDUPE: Duration = Duration::from_secs(30);

/// What an agent event means to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotificationKind {
    /// An approval or a question needs the user before the agent can continue.
    ActionNeeded,
    /// The agent finished a turn/conversation.
    TurnFinished,
    /// The agent's turn ended in an error.
    TurnFailed,
}

impl NotificationKind {
    /// Map an Inbox report to the notification kind it implies. Every kind the
    /// Inbox can raise is user-visible: approvals/questions need an action, a
    /// failed sub-agent needs attention, and finished turns/sub-agents report
    /// completion.
    pub fn from_inbox(kind: InboxKind) -> Option<Self> {
        match kind {
            InboxKind::Approval | InboxKind::Question | InboxKind::Agent => {
                Some(Self::ActionNeeded)
            }
            InboxKind::Done | InboxKind::Task => Some(Self::TurnFinished),
            InboxKind::Error => Some(Self::TurnFailed),
        }
    }

    /// A short stable slug used for OS grouping and identifiers.
    pub fn slug(self) -> &'static str {
        match self {
            Self::ActionNeeded => "action-needed",
            Self::TurnFinished => "turn-finished",
            Self::TurnFailed => "turn-failed",
        }
    }
}

/// The persisted Settings → Notifications values, normalized to their product
/// defaults when absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationPreferences {
    pub notifications_enabled: bool,
    pub sounds_enabled: bool,
    pub volume: u8,
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            notifications_enabled: true,
            sounds_enabled: false,
            volume: DEFAULT_VOLUME,
        }
    }
}

impl NotificationPreferences {
    /// Clamp the persisted volume to the supported 0–100 range.
    pub fn normalized(self) -> Self {
        Self {
            volume: self.volume.min(100),
            ..self
        }
    }
}

/// One notification to hand to the OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRequest {
    pub app_name: String,
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub conversation_id: String,
    pub kind: NotificationKind,
}

impl NotificationRequest {
    /// The stable grouping key: one notification group per conversation, with
    /// the event kind in the dedupe key so a finish never replaces an approval.
    pub fn group_id(&self) -> String {
        if self.conversation_id.trim().is_empty() {
            format!("goble-{}", self.kind.slug())
        } else {
            format!("goble-conversation-{}", sanitize_id(&self.conversation_id))
        }
    }

    fn dedupe_key(&self) -> String {
        format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}",
            self.kind.slug(),
            self.conversation_id,
            self.title,
            self.body
        )
    }
}

/// One sound playback request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundRequest {
    pub kind: NotificationKind,
    pub volume: u8,
}

/// What a delivery attempt actually achieved. There is deliberately no "sent"
/// variant for an unsupported or failed platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeliveryResult {
    Delivered,
    Unsupported(String),
    Failed(String),
}

impl DeliveryResult {
    pub fn is_delivered(&self) -> bool {
        matches!(self, Self::Delivered)
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Delivered => None,
            Self::Unsupported(reason) | Self::Failed(reason) => Some(reason),
        }
    }
}

/// The injectable delivery seam. A real backend shells out / drives the OS; a
/// test backend records the requests and returns a chosen result.
pub trait NotificationBackend {
    fn send_notification(&mut self, request: &NotificationRequest) -> DeliveryResult;
    fn play_sound(&mut self, request: &SoundRequest) -> DeliveryResult;
    /// Conversation ids the OS reported as clicked since the last call.
    fn take_clicks(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn name(&self) -> &'static str;
}

/// In-memory backend used by unit tests, previews and the benign mock state.
#[derive(Clone)]
pub struct RecordingBackend {
    inner: Rc<RefCell<RecordingState>>,
}

#[derive(Default)]
struct RecordingState {
    notifications: Vec<NotificationRequest>,
    sounds: Vec<SoundRequest>,
    clicks: Vec<String>,
    notification_result: Option<DeliveryResult>,
    sound_result: Option<DeliveryResult>,
}

impl Default for RecordingBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordingBackend {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(RecordingState::default())),
        }
    }

    pub fn notifications(&self) -> Vec<NotificationRequest> {
        self.inner.borrow().notifications.clone()
    }

    pub fn sounds(&self) -> Vec<SoundRequest> {
        self.inner.borrow().sounds.clone()
    }

    pub fn clicks(&self) -> Vec<String> {
        self.inner.borrow().clicks.clone()
    }

    pub fn notification_count(&self) -> usize {
        self.inner.borrow().notifications.len()
    }

    pub fn sound_count(&self) -> usize {
        self.inner.borrow().sounds.len()
    }

    pub fn set_notification_result(&self, result: DeliveryResult) {
        self.inner.borrow_mut().notification_result = Some(result);
    }

    pub fn set_sound_result(&self, result: DeliveryResult) {
        self.inner.borrow_mut().sound_result = Some(result);
    }

    pub fn push_click(&self, conversation_id: impl Into<String>) {
        self.inner.borrow_mut().clicks.push(conversation_id.into());
    }

    pub fn clear(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.notifications.clear();
        inner.sounds.clear();
        inner.clicks.clear();
    }
}

impl NotificationBackend for RecordingBackend {
    fn send_notification(&mut self, request: &NotificationRequest) -> DeliveryResult {
        let mut inner = self.inner.borrow_mut();
        inner.notifications.push(request.clone());
        inner
            .notification_result
            .clone()
            .unwrap_or(DeliveryResult::Delivered)
    }

    fn play_sound(&mut self, request: &SoundRequest) -> DeliveryResult {
        let mut inner = self.inner.borrow_mut();
        inner.sounds.push(request.clone());
        inner
            .sound_result
            .clone()
            .unwrap_or(DeliveryResult::Delivered)
    }

    fn take_clicks(&mut self) -> Vec<String> {
        std::mem::take(&mut self.inner.borrow_mut().clicks)
    }

    fn name(&self) -> &'static str {
        "recording"
    }
}

/// The focus/visibility facts the policy consults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationContext {
    pub window_focused: bool,
    pub visible_conversations: Vec<String>,
}

impl NotificationContext {
    pub fn is_visible(&self, conversation_id: &str) -> bool {
        !conversation_id.is_empty()
            && self
                .visible_conversations
                .iter()
                .any(|visible| visible == conversation_id)
    }
}

/// Why an alert was not shown/played, if it was skipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// Both the notification and sound switches are off.
    Disabled,
    /// The app is focused on (or showing) the conversation the event belongs to.
    FocusedVisibleConversation,
    /// The exact same event was already announced within the dedupe window.
    Duplicate,
    /// This event kind for this conversation is inside its throttle window.
    Throttled,
}

/// What the policy decided for one event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertDecision {
    pub notify: bool,
    pub sound: bool,
    pub skip: Option<SkipReason>,
}

/// The complete result of dispatching one agent event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertOutcome {
    pub decision: AlertDecision,
    pub notification: Option<DeliveryResult>,
    pub sound: Option<DeliveryResult>,
}

impl Default for AlertDecision {
    fn default() -> Self {
        Self {
            notify: false,
            sound: false,
            skip: Some(SkipReason::Disabled),
        }
    }
}

/// Gating, deduplication and throttling for agent alerts. The clock is passed
/// in (`now`) so tests can prove throttle expiry without sleeping.
#[derive(Clone, Debug)]
pub struct NotificationPolicy {
    throttle_window: Duration,
    dedupe_window: Duration,
    last_sent: HashMap<String, Instant>,
    recent: HashMap<String, Instant>,
}

impl Default for NotificationPolicy {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationPolicy {
    pub fn new() -> Self {
        Self::with_windows(DEFAULT_THROTTLE, DEFAULT_DEDUPE)
    }

    pub fn with_windows(throttle: Duration, dedupe: Duration) -> Self {
        Self {
            throttle_window: throttle,
            dedupe_window: dedupe,
            last_sent: HashMap::new(),
            recent: HashMap::new(),
        }
    }

    pub fn set_throttle_window(&mut self, throttle: Duration) {
        self.throttle_window = throttle;
    }

    pub fn set_dedupe_window(&mut self, dedupe: Duration) {
        self.dedupe_window = dedupe;
    }

    pub fn clear(&mut self) {
        self.last_sent.clear();
        self.recent.clear();
    }

    /// Decide whether `request` should produce an OS notification and/or a
    /// sound at `now`. The settings gate all delivery first: with both switches
    /// off the event is skipped without consuming the throttle window, so
    /// turning a switch on lets the next event through. Notifications and
    /// sounds are independent after that — disabling notifications still plays
    /// sounds when sounds are on, and vice versa.
    pub fn decide(
        &mut self,
        preferences: &NotificationPreferences,
        context: &NotificationContext,
        request: &NotificationRequest,
        now: Instant,
    ) -> AlertDecision {
        let preferences = preferences.normalized();
        if !preferences.notifications_enabled && !preferences.sounds_enabled {
            return AlertDecision {
                notify: false,
                sound: false,
                skip: Some(SkipReason::Disabled),
            };
        }
        if context.window_focused && context.is_visible(&request.conversation_id) {
            return AlertDecision {
                notify: false,
                sound: false,
                skip: Some(SkipReason::FocusedVisibleConversation),
            };
        }
        let dedupe_key = request.dedupe_key();
        if self
            .recent
            .get(&dedupe_key)
            .is_some_and(|last| now.saturating_duration_since(*last) < self.dedupe_window)
        {
            return AlertDecision {
                notify: false,
                sound: false,
                skip: Some(SkipReason::Duplicate),
            };
        }
        let throttle_key = format!(
            "{}\u{1f}{}\u{1f}{}",
            request.kind.slug(),
            request.conversation_id,
            request.title
        );
        if self
            .last_sent
            .get(&throttle_key)
            .is_some_and(|last| now.saturating_duration_since(*last) < self.throttle_window)
        {
            return AlertDecision {
                notify: false,
                sound: false,
                skip: Some(SkipReason::Throttled),
            };
        }

        self.last_sent.insert(throttle_key, now);
        self.recent.insert(dedupe_key, now);
        // Keep the maps bounded without changing semantics for live windows.
        let keep = self.throttle_window.max(self.dedupe_window);
        self.last_sent
            .retain(|_, last| now.saturating_duration_since(*last) < keep);
        self.recent
            .retain(|_, last| now.saturating_duration_since(*last) < keep);

        AlertDecision {
            notify: preferences.notifications_enabled,
            sound: preferences.sounds_enabled,
            skip: None,
        }
    }
}

/// The production backend: real OS notification/sound commands on each
/// platform. `path_override` lets tests/previews supply fake executables
/// without mutating the process-wide `PATH`.
pub struct CommandBackend {
    path_env: Option<OsString>,
    clicks: Arc<Mutex<Vec<String>>>,
}

impl Default for CommandBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandBackend {
    pub fn new() -> Self {
        Self {
            path_env: None,
            clicks: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Use exactly `path` as the child processes' `PATH` (tests/e2e).
    pub fn with_path_override(path: impl Into<OsString>) -> Self {
        Self {
            path_env: Some(path.into()),
            clicks: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Prepend `dir` to the inherited `PATH` for child processes.
    pub fn with_path_prefix(dir: impl AsRef<Path>) -> Self {
        let mut parts = vec![dir.as_ref().to_path_buf()];
        if let Some(existing) = std::env::var_os("PATH") {
            parts.extend(std::env::split_paths(&existing));
        }
        let joined = std::env::join_paths(parts).unwrap_or_default();
        Self::with_path_override(joined)
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        if let Some(path) = &self.path_env {
            command.env("PATH", path);
        }
        command
    }
}

impl NotificationBackend for CommandBackend {
    fn send_notification(&mut self, request: &NotificationRequest) -> DeliveryResult {
        #[cfg(target_os = "linux")]
        {
            linux::send_notification(self, request)
        }
        #[cfg(target_os = "macos")]
        {
            mac::send_notification(request)
        }
        #[cfg(target_os = "windows")]
        {
            windows::send_notification(self, request)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = request;
            DeliveryResult::Unsupported(
                "OS notifications are not supported on this platform".to_string(),
            )
        }
    }

    fn play_sound(&mut self, request: &SoundRequest) -> DeliveryResult {
        #[cfg(target_os = "linux")]
        {
            linux::play_sound(self, request)
        }
        #[cfg(target_os = "macos")]
        {
            mac::play_sound(self, request)
        }
        #[cfg(target_os = "windows")]
        {
            windows::play_sound(self, request)
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            let _ = request;
            DeliveryResult::Unsupported(
                "notification sounds are not supported on this platform".to_string(),
            )
        }
    }

    fn take_clicks(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(mut queue) = self.clicks.lock() {
            out.append(&mut *queue);
        }
        #[cfg(target_os = "macos")]
        out.extend(mac::take_clicks());
        out
    }

    fn name(&self) -> &'static str {
        "system-command"
    }
}

/// The platform's real backend, installed by app state and `main`.
pub fn platform_backend() -> Rc<RefCell<dyn NotificationBackend>> {
    Rc::new(RefCell::new(CommandBackend::new()))
}

// ---------------------------------------------------------------------------
// UiState integration
// ---------------------------------------------------------------------------

impl UiState {
    /// The notification preferences currently in force, synced from
    /// `config.toml` on every settings refresh/write.
    pub fn notification_preferences(&self) -> NotificationPreferences {
        NotificationPreferences {
            notifications_enabled: self.agent_notifications,
            sounds_enabled: self.agent_sounds,
            volume: self.agent_sound_volume,
        }
        .normalized()
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused.set(focused);
    }

    pub fn is_window_focused(&self) -> bool {
        self.window_focused.get()
    }

    /// Conversations the user can currently see in the window. Focus
    /// suppression uses this so an event for another conversation still
    /// notifies even while the app is focused.
    pub fn visible_conversation_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        let mut push = |id: Option<String>| {
            if let Some(id) = id.filter(|id| !id.trim().is_empty()) {
                if !ids.iter().any(|known: &String| known == &id) {
                    ids.push(id);
                }
            }
        };
        push(self.pane_conversation_id(self.active_pane_id));
        push(self.selected_id.clone());
        if self.right_sidebar_open
            && self
                .side_tabs
                .get(self.active_side_tab)
                .is_some_and(|tab| *tab == SideTabKind::Agent)
        {
            push(self.pane_conversation_id(SIDE_AGENT_PANE_ID));
        }
        ids
    }

    pub fn notification_context(&self) -> NotificationContext {
        NotificationContext {
            window_focused: self.is_window_focused(),
            visible_conversations: self.visible_conversation_ids(),
        }
    }

    /// Build the OS request for an Inbox item, or `None` for a kind that does
    /// not map to an agent alert.
    pub fn notification_request_for_item(&self, item: &InboxItem) -> Option<NotificationRequest> {
        let kind = NotificationKind::from_inbox(item.kind)?;
        let conversation_id = item.conversation_id.trim().to_string();
        let subject = if conversation_id.is_empty() {
            String::new()
        } else {
            let name = self.conversation_name(&conversation_id);
            if name.trim().is_empty() || name == conversation_id {
                // A conversation the sidebar has not loaded yet still carries
                // its id in the body, so the user can tell which one it is.
                conversation_id.clone()
            } else {
                name.trim().to_string()
            }
        };
        let detail = item.detail.trim();
        let body = match (subject.is_empty(), detail.is_empty()) {
            (true, true) => item.title.trim().to_string(),
            (true, false) => detail.to_string(),
            (false, true) => subject.clone(),
            (false, false) => format!("{subject} — {detail}"),
        };
        let body = if body.is_empty() {
            item.title.clone()
        } else {
            body
        };
        Some(NotificationRequest {
            app_name: APP_NAME.to_string(),
            title: item.title.clone(),
            subtitle: subject,
            body,
            conversation_id,
            kind,
        })
    }

    /// Run the gating/throttle decision and dispatch through the installed
    /// backend. Called once per newly accepted Inbox item (duplicates rejected
    /// by `push_inbox` never reach this).
    pub fn dispatch_agent_alert(&mut self, item: &InboxItem) -> AlertOutcome {
        let Some(request) = self.notification_request_for_item(item) else {
            let decision = AlertDecision::default();
            let outcome = AlertOutcome {
                decision,
                notification: None,
                sound: None,
            };
            self.last_alert_outcome = Some(outcome.clone());
            return outcome;
        };
        let preferences = self.notification_preferences();
        let context = self.notification_context();
        let decision =
            self.notification_policy
                .decide(&preferences, &context, &request, Instant::now());
        if let Some(skip) = decision.skip {
            log::debug!("agent notification skipped: {skip:?}");
            let outcome = AlertOutcome {
                decision,
                notification: None,
                sound: None,
            };
            self.last_alert_outcome = Some(outcome.clone());
            return outcome;
        }

        let mut notification = None;
        if decision.notify {
            let result = self
                .notification_backend
                .borrow_mut()
                .send_notification(&request);
            if !result.is_delivered() {
                log::warn!(
                    "agent notification was not delivered ({}): {:?}",
                    self.notification_backend.borrow().name(),
                    result
                );
            }
            notification = Some(result);
        }

        let mut sound = None;
        if decision.sound {
            let request = SoundRequest {
                kind: request.kind,
                volume: preferences.volume,
            };
            let result = self.notification_backend.borrow_mut().play_sound(&request);
            if !result.is_delivered() {
                log::warn!(
                    "agent notification sound was not delivered ({}): {:?}",
                    self.notification_backend.borrow().name(),
                    result
                );
            }
            sound = Some(result);
        }

        let outcome = AlertOutcome {
            decision,
            notification,
            sound,
        };
        self.last_alert_outcome = Some(outcome.clone());
        outcome
    }

    pub fn last_alert_outcome(&self) -> Option<&AlertOutcome> {
        self.last_alert_outcome.as_ref()
    }

    pub fn set_notification_backend(&mut self, backend: Rc<RefCell<dyn NotificationBackend>>) {
        self.notification_backend = backend;
    }

    /// Install a fresh recording backend and return its shared handle.
    pub fn install_recording_backend(&mut self) -> RecordingBackend {
        let recorder = RecordingBackend::new();
        self.notification_backend = Rc::new(RefCell::new(recorder.clone()));
        recorder
    }

    pub fn notification_backend(&self) -> Rc<RefCell<dyn NotificationBackend>> {
        Rc::clone(&self.notification_backend)
    }

    pub fn notification_backend_name(&self) -> &'static str {
        self.notification_backend.borrow().name()
    }

    /// Drain OS notification clicks and open/focus each conversation. Returns
    /// how many conversations were opened; the caller asks the window to
    /// activate when nonzero.
    pub fn poll_notification_clicks(&mut self, desktop: Option<&DesktopState>) -> usize {
        let clicks = self.notification_backend.borrow_mut().take_clicks();
        let mut opened = 0;
        for conversation_id in clicks {
            let conversation_id = conversation_id.trim().to_string();
            if conversation_id.is_empty() {
                continue;
            }
            let known = self
                .conversations
                .iter()
                .any(|entry| entry.id == conversation_id)
                || self.pane_id_for_conversation(&conversation_id).is_some();
            if !known {
                log::warn!(
                    "notification click named unknown conversation {conversation_id}; ignoring"
                );
                continue;
            }
            self.open_conversation_tab(conversation_id, desktop);
            opened += 1;
        }
        opened
    }
}

/// Sanitize an id for OS tags/group names.
fn sanitize_id(id: &str) -> String {
    let mut out = String::new();
    for ch in id.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "conversation".to_string()
    } else {
        out.chars().take(64).collect()
    }
}

// ---------------------------------------------------------------------------
// Command helpers shared by the command backends
// ---------------------------------------------------------------------------

fn spawn_piped(command: &mut Command) -> std::io::Result<Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
}

/// Wait briefly for a command to finish. A quick exit is reported honestly; a
/// still-running command (e.g. `notify-send --wait`, or a sound still playing)
/// is treated as started and reaped/observed on a background thread. For
/// `notify-send --wait`, a later click's action name on stdout is pushed to
/// the click queue.
fn confirm_child(
    mut child: Child,
    timeout: Duration,
    click_queue: Option<(Arc<Mutex<Vec<String>>>, String)>,
) -> DeliveryResult {
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                return match child.wait_with_output() {
                    Ok(output) if output.status.success() => {
                        maybe_record_click(&output.stdout, click_queue.as_ref());
                        DeliveryResult::Delivered
                    }
                    Ok(output) => {
                        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                        DeliveryResult::Failed(if stderr.is_empty() {
                            format!("process exited with {}", output.status)
                        } else {
                            stderr
                        })
                    }
                    Err(error) => {
                        DeliveryResult::Failed(format!("could not read command output: {error}"))
                    }
                };
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let click_queue = click_queue.clone();
                    std::thread::spawn(move || {
                        if let Ok(output) = child.wait_with_output() {
                            if output.status.success() {
                                maybe_record_click(&output.stdout, click_queue.as_ref());
                            } else {
                                let stderr = String::from_utf8_lossy(&output.stderr);
                                log::warn!(
                                    "agent notification command exited with {}: {}",
                                    output.status,
                                    stderr.trim()
                                );
                            }
                        }
                    });
                    return DeliveryResult::Delivered;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => {
                return DeliveryResult::Failed(format!("could not wait for command: {error}"));
            }
        }
    }
}

fn maybe_record_click(stdout: &[u8], click_queue: Option<&(Arc<Mutex<Vec<String>>>, String)>) {
    let Some((queue, conversation_id)) = click_queue else {
        return;
    };
    let stdout = String::from_utf8_lossy(stdout);
    let activated = stdout.lines().any(|line| {
        let line = line.trim().to_ascii_lowercase();
        line == "default" || line == "open" || line.contains("default")
    });
    if activated {
        if let Ok(mut queue) = queue.lock() {
            queue.push(conversation_id.clone());
        }
    }
}

/// The bundled notification chime as a valid PCM WAV. Writing it to the temp
/// directory gives every player (paplay, pw-play, afplay, Windows MediaPlayer)
/// a real file even when the system sound theme is absent.
pub fn notification_wav_bytes() -> Vec<u8> {
    let sample_rate: u32 = 44_100;
    let samples: u32 = sample_rate * 320 / 1000;
    let mut pcm = Vec::with_capacity(samples as usize * 2);
    for index in 0..samples {
        let t = index as f32 / sample_rate as f32;
        let frequency = if t < 0.11 {
            880.0
        } else if t < 0.22 {
            1174.66
        } else {
            1318.51
        };
        let local = (t % 0.11).clamp(0.0, 0.11);
        let attack = (local / 0.006).min(1.0);
        let release = ((0.11 - local) / 0.035).clamp(0.0, 1.0);
        let envelope = attack * release * 0.35;
        let sample =
            ((t * frequency * std::f32::consts::TAU).sin() * envelope * i16::MAX as f32) as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    wav
}

fn bundled_sound_file() -> Result<PathBuf, String> {
    static BUNDLED: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    BUNDLED
        .get_or_init(|| {
            let dir = std::env::temp_dir().join("goble");
            std::fs::create_dir_all(&dir)
                .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
            let path = dir.join("agent-notification.wav");
            if !path.is_file() {
                let temp = dir.join(format!("agent-notification-{}.wav", std::process::id()));
                std::fs::write(&temp, notification_wav_bytes())
                    .map_err(|error| format!("could not write {}: {error}", temp.display()))?;
                if let Err(error) = std::fs::rename(&temp, &path) {
                    // Another process may have won the race between the check
                    // and the rename (Windows refuses to rename over an
                    // existing file). Accept the existing valid file; remove
                    // our temporary copy otherwise.
                    let _ = std::fs::remove_file(&temp);
                    if !path.is_file() {
                        return Err(format!("could not move {}: {error}", path.display()));
                    }
                }
            }
            Ok(path)
        })
        .clone()
}

#[allow(dead_code)]
const MACOS_SOUND_CANDIDATES: &[&str] = &[
    "/System/Library/Sounds/Glass.aiff",
    "/System/Library/Sounds/Ping.aiff",
    "/System/Library/Sounds/Tink.aiff",
];
#[allow(dead_code)]
const LINUX_SOUND_CANDIDATES: &[&str] = &[
    "/usr/share/sounds/freedesktop/stereo/complete.oga",
    "/usr/share/sounds/freedesktop/stereo/message.oga",
    "/usr/share/sounds/freedesktop/stereo/info.oga",
    "/usr/share/sounds/freedesktop/stereo/bell.oga",
];

fn platform_sound_candidates() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        MACOS_SOUND_CANDIDATES
    }
    #[cfg(target_os = "linux")]
    {
        LINUX_SOUND_CANDIDATES
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        &[]
    }
}

/// Resolve the sound file with an explicit override and a list of preferred
/// OS sound-theme paths; the bundled wav is the last resort on every platform.
fn resolve_sound_file(
    override_path: Option<&std::ffi::OsStr>,
    system_candidates: &[&str],
) -> Result<PathBuf, String> {
    if let Some(override_path) = override_path {
        let path = PathBuf::from(override_path);
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "GOBLE_AGENT_SOUND_FILE is not a file: {}",
            path.display()
        ));
    }
    for candidate in system_candidates {
        if Path::new(candidate).is_file() {
            return Ok(PathBuf::from(candidate));
        }
    }
    bundled_sound_file()
}

/// The sound file to play. `GOBLE_AGENT_SOUND_FILE` overrides it (used by e2e
/// tests and packagers); otherwise the OS sound theme is preferred and the
/// bundled WAV is the fallback.
pub fn sound_file() -> Result<PathBuf, String> {
    resolve_sound_file(
        std::env::var_os("GOBLE_AGENT_SOUND_FILE").as_deref(),
        platform_sound_candidates(),
    )
}

/// PulseAudio `paplay --volume` takes 0..=65536.
fn pulse_volume(percent: u8) -> u32 {
    let percent = u32::from(percent.min(100));
    (percent * 65_536 + 50) / 100
}

/// PipeWire `pw-play --volume` takes a 0.0..=1.0 float.
fn linear_volume(percent: u8) -> String {
    format!("{:.2}", f32::from(percent.min(100)) / 100.0)
}

/// canberra's `--volume` is a dB value (0.0 dB is full scale).
fn canberra_volume_db(percent: u8) -> String {
    let percent = f32::from(percent.min(100).max(1)) / 100.0;
    format!("{:.2}", 20.0 * percent.log10())
}

/// Pure macOS notification/sound command construction, compiled off macOS for
/// unit tests so the payload and afplay argument shape are verified on Linux.
#[cfg(any(target_os = "macos", test))]
mod mac_scripts {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(super) struct MacNotificationPayload {
        pub identifier: String,
        pub title: String,
        pub subtitle: String,
        pub body: String,
        pub thread_identifier: String,
        pub conversation_id: String,
    }

    pub(super) fn notification_payload(
        request: &NotificationRequest,
        sequence: u64,
    ) -> MacNotificationPayload {
        let thread_identifier = request.group_id();
        MacNotificationPayload {
            identifier: format!("{thread_identifier}-{sequence}"),
            title: request.title.clone(),
            subtitle: request.subtitle.clone(),
            body: request.body.clone(),
            thread_identifier,
            conversation_id: request.conversation_id.clone(),
        }
    }

    /// `afplay -v <0.00-1.00> <file>`; Apple documents `-v` as logarithmic,
    /// but the linear 0..1 fraction is what the settings slider maps to.
    pub(super) fn afplay_args(file: &Path, volume: u8) -> Vec<String> {
        vec![
            "-v".to_string(),
            format!("{:.2}", f32::from(volume.min(100)) / 100.0),
            file.to_string_lossy().to_string(),
        ]
    }
}

/// Pure Windows PowerShell toast/sound script construction, compiled off
/// Windows for unit tests so escaping, grouping and volume arguments are
/// verified on Linux.
#[cfg(any(target_os = "windows", test))]
mod windows_scripts {
    use super::*;

    const TOAST_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
[void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
[void][Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime]
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('<toast activationType="foreground" launch="goble://conversation/__CONVERSATION__"><visual><binding template="ToastGeneric"><text>__TITLE__</text><text>__BODY__</text></binding></visual></toast>')
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
$toast.Tag = '__TAG__'
$toast.Group = '__GROUP__'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Goble').Show($toast)
"#;

    const SOUND_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
try {
  Add-Type -AssemblyName PresentationCore
  $player = New-Object System.Windows.Media.MediaPlayer
  $player.Open([System.Uri]'__FILE__')
  $player.Volume = __VOLUME__
  $player.Play()
  Start-Sleep -Milliseconds 450
  $player.Stop()
} catch {
  $sp = New-Object System.Media.SoundPlayer '__FILE__'
  $sp.PlaySync()
}
"#;

    fn xml_escape(value: &str) -> String {
        value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\'', "&apos;")
    }

    fn ps_single_quote(value: &str) -> String {
        value.replace('\'', "''")
    }

    /// FNV-1a hash rendered as 12 hex chars, safe as a Windows toast group/tag.
    pub(super) fn short_group_hash(value: &str) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in value.as_bytes() {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        format!("{hash:016x}").chars().take(12).collect()
    }

    pub(super) fn toast_script(request: &NotificationRequest) -> String {
        let title = xml_escape(&request.title);
        let body = xml_escape(&format!("{} — {}", request.subtitle, request.body));
        let conversation = sanitize_id(&request.conversation_id);
        let group = short_group_hash(&request.group_id());
        let tag = short_group_hash(&format!("{}:{}", request.group_id(), request.kind.slug()));
        TOAST_SCRIPT
            .replace("__TITLE__", &title)
            .replace("__BODY__", &body)
            .replace("__CONVERSATION__", &conversation)
            .replace("__TAG__", &tag)
            .replace("__GROUP__", &group)
    }

    pub(super) fn sound_script(file: &Path, volume: u8) -> String {
        let path = file.to_string_lossy().replace('/', "\\");
        SOUND_SCRIPT
            .replace("__FILE__", &ps_single_quote(&path))
            .replace(
                "__VOLUME__",
                &format!("{:.2}", f32::from(volume.min(100)) / 100.0),
            )
    }

    pub(super) fn powershell_args(script: &str, extra_args: &[&str]) -> Vec<String> {
        let mut args = vec![
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
        ];
        args.extend(extra_args.iter().map(|arg| (*arg).to_string()));
        args.push("-Command".to_string());
        args.push(script.to_string());
        args
    }
}

// ---------------------------------------------------------------------------
// Linux: notify-send + freedesktop/PulseAudio/PipeWire sound players
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::io::ErrorKind;

    pub fn notify_send_args(request: &NotificationRequest) -> Vec<String> {
        let icon = match request.kind {
            NotificationKind::ActionNeeded => "dialog-warning",
            NotificationKind::TurnFailed => "dialog-error",
            NotificationKind::TurnFinished => "dialog-information",
        };
        vec![
            "--app-name=Goble".to_string(),
            format!("--icon={icon}"),
            format!("--hint=string:x-dunst-stack-tag:{}", request.group_id()),
            format!(
                "--hint=string:goble-conversation:{}",
                sanitize_id(&request.conversation_id)
            ),
            "--hint=string:desktop-entry:goble".to_string(),
            "--action=default=Open".to_string(),
            "--wait".to_string(),
            "--".to_string(),
            request.title.clone(),
            request.body.clone(),
        ]
    }

    pub fn send_notification(
        backend: &CommandBackend,
        request: &NotificationRequest,
    ) -> DeliveryResult {
        let mut command = backend.command("notify-send");
        command.args(notify_send_args(request));
        let child = match spawn_piped(&mut command) {
            Ok(child) => child,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return DeliveryResult::Unsupported(
                    "notify-send is not installed (install libnotify-bin)".to_string(),
                );
            }
            Err(error) => {
                return DeliveryResult::Failed(format!("could not start notify-send: {error}"));
            }
        };
        confirm_child(
            child,
            Duration::from_millis(60),
            Some((Arc::clone(&backend.clicks), request.conversation_id.clone())),
        )
    }

    fn sound_candidates(file: &Path, volume: u8) -> Vec<(&'static str, Vec<String>)> {
        let file = file.to_string_lossy().to_string();
        vec![
            (
                "paplay",
                vec![format!("--volume={}", pulse_volume(volume)), file.clone()],
            ),
            (
                "pw-play",
                vec![format!("--volume={}", linear_volume(volume)), file.clone()],
            ),
            (
                "canberra-gtk-play",
                vec![
                    format!("--volume={}", canberra_volume_db(volume)),
                    format!("--file={file}"),
                ],
            ),
            (
                "mpv",
                vec![
                    "--no-video".to_string(),
                    "--really-quiet".to_string(),
                    format!("--volume={}", volume.min(100)),
                    file.clone(),
                ],
            ),
            (
                "ffplay",
                vec![
                    "-nodisp".to_string(),
                    "-autoexit".to_string(),
                    "-loglevel".to_string(),
                    "quiet".to_string(),
                    "-volume".to_string(),
                    volume.min(100).to_string(),
                    file.clone(),
                ],
            ),
            ("aplay", vec!["-q".to_string(), file]),
        ]
    }

    pub fn play_sound(backend: &CommandBackend, request: &SoundRequest) -> DeliveryResult {
        let volume = request.volume.min(100);
        if volume == 0 {
            // 0% is genuinely silent: do not spawn a player at all.
            return DeliveryResult::Delivered;
        }
        let file = match sound_file() {
            Ok(file) => file,
            Err(error) => return DeliveryResult::Failed(error),
        };
        let candidates = sound_candidates(&file, volume);
        let mut failures: Vec<String> = Vec::new();
        for (program, args) in candidates {
            let mut command = backend.command(program);
            command.args(&args);
            let child = match spawn_piped(&mut command) {
                Ok(child) => child,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => {
                    failures.push(format!("{program}: {error}"));
                    continue;
                }
            };
            match confirm_child(child, Duration::from_millis(100), None) {
                DeliveryResult::Delivered => {
                    if program == "aplay" && volume != 100 {
                        log::warn!(
                            "aplay cannot control per-play volume; playing at system volume"
                        );
                    }
                    return DeliveryResult::Delivered;
                }
                DeliveryResult::Failed(error) => failures.push(format!("{program}: {error}")),
                DeliveryResult::Unsupported(error) => failures.push(format!("{program}: {error}")),
            }
        }
        if failures.is_empty() {
            DeliveryResult::Unsupported(
                "no sound player found on PATH (tried paplay, pw-play, canberra-gtk-play, mpv, ffplay, aplay)"
                    .to_string(),
            )
        } else {
            DeliveryResult::Failed(format!("no working sound player: {}", failures.join("; ")))
        }
    }
}

// ---------------------------------------------------------------------------
// macOS: UNUserNotificationCenter + afplay
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::io::ErrorKind;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{class, define_class, msg_send, MainThreadMarker};
    use objc2_foundation::{NSObject, NSString};

    #[link(name = "UserNotifications", kind = "framework")]
    extern "C" {}

    static DELEGATE: AtomicPtr<AnyObject> = AtomicPtr::new(null_mut());
    static AUTH_REQUESTED: AtomicBool = AtomicBool::new(false);
    static REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);
    static CLICK_QUEUE: Mutex<Vec<String>> = Mutex::new(Vec::new());

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "GobleNotificationDelegate"]
        struct NotificationDelegate;

        impl NotificationDelegate {
            /// Show the banner even when the app is foregrounded (the decision
            /// to suppress the focused conversation happens before delivery).
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &AnyObject,
                _notification: &AnyObject,
                completion: &block2::DynBlock<dyn Fn(usize)>,
            ) {
                // UNAuthorizationOptionAlert | Banner | List presentation.
                completion.call((16usize | 8usize | 4usize,));
            }

            /// A click on the notification: read the conversation id from the
            /// request's userInfo and queue it for the frame loop to open.
            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn did_receive(
                &self,
                _center: &AnyObject,
                response: &AnyObject,
                completion: &block2::DynBlock<dyn Fn()>,
            ) {
                unsafe {
                    let notification: *mut AnyObject = msg_send![response, notification];
                    if !notification.is_null() {
                        let request: *mut AnyObject = msg_send![notification, request];
                        if !request.is_null() {
                            let content: *mut AnyObject = msg_send![request, content];
                            if !content.is_null() {
                                let user_info: *mut AnyObject = msg_send![content, userInfo];
                                if !user_info.is_null() {
                                    let key = NSString::from_str("conversation_id");
                                    let value: *mut AnyObject =
                                        msg_send![user_info, objectForKey: &*key];
                                    if !value.is_null() {
                                        let utf8: *const std::os::raw::c_char =
                                            msg_send![value, UTF8String];
                                        if !utf8.is_null() {
                                            if let Ok(text) =
                                                std::ffi::CStr::from_ptr(utf8).to_str()
                                            {
                                                if let Ok(mut queue) = CLICK_QUEUE.lock() {
                                                    queue.push(text.to_string());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                completion.call(());
            }
        }
    );

    fn ensure_delegate(mtm: MainThreadMarker) -> *mut AnyObject {
        let existing = DELEGATE.load(Ordering::SeqCst);
        if !existing.is_null() {
            return existing;
        }
        let center: *mut AnyObject =
            unsafe { msg_send![class!(UNUserNotificationCenter), currentNotificationCenter] };
        if center.is_null() {
            return null_mut();
        }
        let delegate: Retained<NotificationDelegate> =
            unsafe { msg_send![mtm.alloc::<NotificationDelegate>(), init] };
        let pointer = Retained::into_raw(delegate).cast::<AnyObject>();
        unsafe {
            let _: () = msg_send![center, setDelegate: pointer];
        }
        DELEGATE.store(pointer, Ordering::SeqCst);
        pointer
    }

    fn request_authorization(center: *mut AnyObject) {
        if AUTH_REQUESTED.swap(true, Ordering::SeqCst) {
            return;
        }
        let block: RcBlock<dyn Fn(Bool, *mut AnyObject)> =
            RcBlock::new(|_granted: Bool, _error: *mut AnyObject| {});
        let options: usize = 1 | 4; // badge | alert
        unsafe {
            let _: () = msg_send![
                center,
                requestAuthorizationWithOptions: options,
                completionHandler: &*block
            ];
        }
    }

    pub fn send_notification(request: &NotificationRequest) -> DeliveryResult {
        let Some(mtm) = MainThreadMarker::new() else {
            return DeliveryResult::Unsupported(
                "macOS notifications must be sent from the main thread".to_string(),
            );
        };
        unsafe {
            let center: *mut AnyObject =
                msg_send![class!(UNUserNotificationCenter), currentNotificationCenter];
            if center.is_null() {
                return DeliveryResult::Unsupported(
                    "UNUserNotificationCenter is unavailable".to_string(),
                );
            }
            if ensure_delegate(mtm).is_null() {
                return DeliveryResult::Unsupported(
                    "could not install the notification delegate".to_string(),
                );
            }
            request_authorization(center);

            let content: *mut AnyObject = msg_send![class!(UNMutableNotificationContent), new];
            if content.is_null() {
                return DeliveryResult::Failed(
                    "could not allocate UNMutableNotificationContent".to_string(),
                );
            }
            let sequence = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let payload = mac_scripts::notification_payload(request, sequence);
            let title = NSString::from_str(&payload.title);
            let subtitle = NSString::from_str(&payload.subtitle);
            let body = NSString::from_str(&payload.body);
            let thread = NSString::from_str(&payload.thread_identifier);
            let _: () = msg_send![content, setTitle: &*title];
            let _: () = msg_send![content, setSubtitle: &*subtitle];
            let _: () = msg_send![content, setBody: &*body];
            let _: () = msg_send![content, setThreadIdentifier: &*thread];

            let user_info: *mut AnyObject = msg_send![class!(NSMutableDictionary), dictionary];
            if !user_info.is_null() {
                let key = NSString::from_str("conversation_id");
                let value = NSString::from_str(&payload.conversation_id);
                let _: () = msg_send![user_info, setObject: &*value, forKey: &*key];
                let _: () = msg_send![content, setUserInfo: user_info];
            }

            let identifier = NSString::from_str(&payload.identifier);
            let request_obj: *mut AnyObject = msg_send![
                class!(UNNotificationRequest),
                requestWithIdentifier: &*identifier,
                content: content,
                trigger: null_mut::<AnyObject>()
            ];
            let _: () = msg_send![content, release];
            if request_obj.is_null() {
                return DeliveryResult::Failed("could not build UNNotificationRequest".to_string());
            }
            let completion: RcBlock<dyn Fn(*mut AnyObject)> =
                RcBlock::new(|error: *mut AnyObject| {
                    if !error.is_null() {
                        log::warn!("macOS notification request failed");
                    }
                });
            let _: () = msg_send![
                center,
                addNotificationRequest: request_obj,
                withCompletionHandler: &*completion
            ];
        }
        DeliveryResult::Delivered
    }

    pub fn take_clicks() -> Vec<String> {
        CLICK_QUEUE
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default()
    }

    pub fn play_sound(backend: &CommandBackend, request: &SoundRequest) -> DeliveryResult {
        let volume = request.volume.min(100);
        if volume == 0 {
            return DeliveryResult::Delivered;
        }
        let file = match sound_file() {
            Ok(file) => file,
            Err(error) => return DeliveryResult::Failed(error),
        };
        let mut command = backend.command("afplay");
        command.args(mac_scripts::afplay_args(&file, volume));
        let child = match spawn_piped(&mut command) {
            Ok(child) => child,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return DeliveryResult::Unsupported(
                    "afplay is not available on this macOS system".to_string(),
                );
            }
            Err(error) => {
                return DeliveryResult::Failed(format!("could not start afplay: {error}"));
            }
        };
        confirm_child(child, Duration::from_millis(100), None)
    }
}

// ---------------------------------------------------------------------------
// Windows: native toast via WinRT PowerShell + WPF MediaPlayer sound
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod windows {
    use super::*;
    use std::io::ErrorKind;

    fn run_powershell(
        backend: &CommandBackend,
        script: &str,
        extra_args: &[&str],
    ) -> DeliveryResult {
        let mut failures = Vec::new();
        for program in ["powershell", "pwsh"] {
            let mut command = backend.command(program);
            command.args(windows_scripts::powershell_args(script, extra_args));
            let child = match spawn_piped(&mut command) {
                Ok(child) => child,
                Err(error) if error.kind() == ErrorKind::NotFound => continue,
                Err(error) => {
                    failures.push(format!("{program}: {error}"));
                    continue;
                }
            };
            match confirm_child(child, Duration::from_millis(350), None) {
                DeliveryResult::Delivered => return DeliveryResult::Delivered,
                DeliveryResult::Failed(error) => failures.push(format!("{program}: {error}")),
                DeliveryResult::Unsupported(error) => failures.push(format!("{program}: {error}")),
            }
        }
        if failures.is_empty() {
            DeliveryResult::Unsupported(
                "Windows notifications need PowerShell (powershell.exe or pwsh)".to_string(),
            )
        } else {
            DeliveryResult::Failed(failures.join("; "))
        }
    }

    pub fn send_notification(
        backend: &CommandBackend,
        request: &NotificationRequest,
    ) -> DeliveryResult {
        let script = windows_scripts::toast_script(request);
        run_powershell(backend, &script, &[])
    }

    pub fn play_sound(backend: &CommandBackend, request: &SoundRequest) -> DeliveryResult {
        let volume = request.volume.min(100);
        if volume == 0 {
            return DeliveryResult::Delivered;
        }
        let file = match sound_file() {
            Ok(file) => file,
            Err(error) => return DeliveryResult::Failed(error),
        };
        let script = windows_scripts::sound_script(&file, volume);
        run_powershell(backend, &script, &["-Sta"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::InboxKind;
    use goble_core::store::Store;
    use goble_desktop_service::ThreadStore;

    fn request(
        kind: NotificationKind,
        conversation: &str,
        title: &str,
        body: &str,
    ) -> NotificationRequest {
        NotificationRequest {
            app_name: APP_NAME.to_string(),
            title: title.to_string(),
            subtitle: String::new(),
            body: body.to_string(),
            conversation_id: conversation.to_string(),
            kind,
        }
    }

    #[test]
    fn defaults_match_the_reference_switches() {
        let prefs = NotificationPreferences::default();
        assert!(prefs.notifications_enabled, "notifications default on");
        assert!(!prefs.sounds_enabled, "sounds default off");
        assert_eq!(prefs.volume, 100, "volume defaults to 100%");
    }

    #[test]
    fn inbox_kinds_map_to_agent_alerts() {
        assert_eq!(
            NotificationKind::from_inbox(InboxKind::Approval),
            Some(NotificationKind::ActionNeeded)
        );
        assert_eq!(
            NotificationKind::from_inbox(InboxKind::Question),
            Some(NotificationKind::ActionNeeded)
        );
        assert_eq!(
            NotificationKind::from_inbox(InboxKind::Done),
            Some(NotificationKind::TurnFinished)
        );
        assert_eq!(
            NotificationKind::from_inbox(InboxKind::Error),
            Some(NotificationKind::TurnFailed)
        );
        assert_eq!(
            NotificationKind::from_inbox(InboxKind::Task),
            Some(NotificationKind::TurnFinished)
        );
        assert_eq!(
            NotificationKind::from_inbox(InboxKind::Agent),
            Some(NotificationKind::ActionNeeded)
        );
    }

    #[test]
    fn grouping_is_per_conversation() {
        let a = request(NotificationKind::TurnFinished, "conv one", "Done", "body");
        let b = request(NotificationKind::TurnFinished, "conv one", "Failed", "body");
        let c = request(NotificationKind::TurnFinished, "conv-two", "Done", "body");
        assert_eq!(a.group_id(), b.group_id());
        assert_ne!(a.group_id(), c.group_id());
        assert!(a.group_id().contains("conv_one"));
    }

    #[test]
    fn policy_gates_notifications_and_sounds_independently() {
        let now = Instant::now();
        let ctx = NotificationContext {
            window_focused: false,
            visible_conversations: Vec::new(),
        };
        let req = request(
            NotificationKind::ActionNeeded,
            "c1",
            "Approval",
            "git status",
        );

        let mut policy = NotificationPolicy::new();
        let disabled = NotificationPreferences {
            notifications_enabled: false,
            sounds_enabled: false,
            volume: 100,
        };
        let decision = policy.decide(&disabled, &ctx, &req, now);
        assert!(!decision.notify && !decision.sound);
        assert_eq!(decision.skip, Some(SkipReason::Disabled));

        // Disabled delivery did not consume the throttle window: turning just
        // sounds on lets the next event play a sound without an OS banner.
        let sound_only = NotificationPreferences {
            notifications_enabled: false,
            sounds_enabled: true,
            volume: 42,
        };
        let decision = policy.decide(&sound_only, &ctx, &req, now);
        assert!(!decision.notify, "notifications off gates the OS banner");
        assert!(
            decision.sound,
            "sound toggle stays independent of notifications"
        );
        assert_eq!(decision.skip, None);

        let mut policy = NotificationPolicy::new();
        let notify_only = NotificationPreferences {
            notifications_enabled: true,
            sounds_enabled: false,
            volume: 100,
        };
        let decision = policy.decide(&notify_only, &ctx, &req, now);
        assert!(decision.notify);
        assert!(!decision.sound);
    }

    #[test]
    fn policy_suppresses_the_focused_visible_conversation_only() {
        let now = Instant::now();
        let mut policy = NotificationPolicy::new();
        let prefs = NotificationPreferences::default();
        let focused = NotificationContext {
            window_focused: true,
            visible_conversations: vec!["c1".to_string()],
        };
        let active = request(NotificationKind::TurnFinished, "c1", "Done", "body");
        let other = request(NotificationKind::TurnFinished, "c2", "Done", "body");
        let decision = policy.decide(&prefs, &focused, &active, now);
        assert_eq!(decision.skip, Some(SkipReason::FocusedVisibleConversation));
        assert!(!decision.notify);

        // Another conversation still notifies while the app is focused.
        let decision = policy.decide(&prefs, &focused, &other, now);
        assert_eq!(decision.skip, None);
        assert!(decision.notify);

        // Unfocused app: even the active conversation notifies.
        let mut policy = NotificationPolicy::new();
        let unfocused = NotificationContext {
            window_focused: false,
            visible_conversations: vec!["c1".to_string()],
        };
        let decision = policy.decide(&prefs, &unfocused, &active, now);
        assert_eq!(decision.skip, None);
        assert!(decision.notify);
    }

    #[test]
    fn policy_throttles_per_event_and_conversation_and_expires() {
        let now = Instant::now();
        let prefs = NotificationPreferences::default();
        let ctx = NotificationContext {
            window_focused: false,
            visible_conversations: Vec::new(),
        };
        let mut policy =
            NotificationPolicy::with_windows(Duration::from_secs(10), Duration::from_secs(30));
        let first = request(
            NotificationKind::ActionNeeded,
            "c1",
            "Approval",
            "git status",
        );
        assert!(policy.decide(&prefs, &ctx, &first, now).notify);
        // Same event/conversation inside the window is throttled.
        let second = request(NotificationKind::ActionNeeded, "c1", "Approval", "git diff");
        let decision = policy.decide(&prefs, &ctx, &second, now + Duration::from_secs(1));
        assert_eq!(decision.skip, Some(SkipReason::Throttled));
        // A different event kind in the same conversation is allowed.
        let finish = request(NotificationKind::TurnFinished, "c1", "Done", "ok");
        assert!(
            policy
                .decide(&prefs, &ctx, &finish, now + Duration::from_secs(1))
                .notify
        );
        // The same event kind in another conversation is allowed.
        let other = request(
            NotificationKind::ActionNeeded,
            "c2",
            "Approval",
            "git status",
        );
        assert!(
            policy
                .decide(&prefs, &ctx, &other, now + Duration::from_secs(1))
                .notify
        );
        // Once the throttle window passes, a fresh event of the same
        // kind/conversation passes again.
        let later = now + Duration::from_secs(11);
        let fresh = request(
            NotificationKind::ActionNeeded,
            "c1",
            "Approval 3",
            "git show",
        );
        assert!(policy.decide(&prefs, &ctx, &fresh, later).notify);
    }

    #[test]
    fn policy_dedupes_the_exact_same_event_within_the_dedupe_window() {
        let now = Instant::now();
        let prefs = NotificationPreferences::default();
        let ctx = NotificationContext::default();
        let mut policy = NotificationPolicy::new();
        let event = request(NotificationKind::TurnFinished, "c1", "Done", "same");
        assert!(policy.decide(&prefs, &ctx, &event, now).notify);
        // Advance past the throttle window but stay inside the dedupe window.
        let decision = policy.decide(&prefs, &ctx, &event, now + Duration::from_secs(12));
        assert_eq!(decision.skip, Some(SkipReason::Duplicate));
        assert!(
            policy
                .decide(&prefs, &ctx, &event, now + Duration::from_secs(31))
                .notify
        );
    }

    #[test]
    fn recording_backend_reports_unsupported_without_claiming_delivery() {
        let recorder = RecordingBackend::new();
        recorder.set_notification_result(DeliveryResult::Unsupported("no desktop".into()));
        recorder.set_sound_result(DeliveryResult::Failed("no player".into()));
        let mut backend: Box<dyn NotificationBackend> = Box::new(recorder.clone());
        let req = request(NotificationKind::TurnFinished, "c1", "Done", "body");
        assert_eq!(
            backend.send_notification(&req),
            DeliveryResult::Unsupported("no desktop".into())
        );
        assert_eq!(recorder.notification_count(), 1);
        let sound = backend.play_sound(&SoundRequest {
            kind: NotificationKind::TurnFinished,
            volume: 42,
        });
        assert_eq!(sound, DeliveryResult::Failed("no player".into()));
        assert_eq!(recorder.sound_count(), 1);
    }

    #[test]
    fn bundled_wav_is_a_valid_pcm_file() {
        let bytes = notification_wav_bytes();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert_eq!(
            u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
            44_100
        );
        assert!(bytes.len() > 44);
    }

    #[test]
    fn bundled_sound_fallback_is_a_valid_wav_on_every_platform() {
        // Empty system candidates force the bundled wav path that every
        // platform relies on when its sound theme (or any player) is absent.
        let path = resolve_sound_file(None, &[]).expect("bundled wav fallback");
        assert!(path.is_file(), "{}", path.display());
        let bytes = std::fs::read(&path).expect("read bundled wav");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(&bytes[12..16], b"fmt ");
        assert!(bytes.len() > 44);
    }

    #[test]
    fn sound_file_prefers_existing_candidates_and_rejects_a_missing_override() {
        let dir = tempfile::tempdir().expect("temp dir");
        let existing = dir.path().join("chime.wav");
        std::fs::write(&existing, b"candidate").expect("candidate");
        let missing = dir.path().join("missing.wav");
        let existing_str = existing.to_string_lossy().to_string();
        let missing_str = missing.to_string_lossy().to_string();

        let picked = resolve_sound_file(None, &[&missing_str, &existing_str])
            .expect("existing candidate wins");
        assert_eq!(picked, existing);

        let overridden =
            resolve_sound_file(Some(existing.as_os_str()), &[]).expect("explicit override wins");
        assert_eq!(overridden, existing);

        let error = resolve_sound_file(Some(missing.as_os_str()), &[])
            .expect_err("missing explicit override must not fall back silently");
        assert!(error.contains("GOBLE_AGENT_SOUND_FILE"), "{error}");
    }

    #[test]
    fn sound_file_env_override_is_honoured() {
        let _env_guard = crate::test_support::lock_process_env();
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("override.aiff");
        std::fs::write(&file, b"override").expect("write override");
        std::env::set_var("GOBLE_AGENT_SOUND_FILE", &file);
        assert_eq!(sound_file().expect("override path"), file);
        std::env::set_var("GOBLE_AGENT_SOUND_FILE", dir.path().join("absent.wav"));
        assert!(sound_file().is_err());
        std::env::remove_var("GOBLE_AGENT_SOUND_FILE");
    }

    #[test]
    fn windows_toast_script_escapes_xml_and_carries_group_tag() {
        let req = request(
            NotificationKind::ActionNeeded,
            "conv one!",
            "Approve <A> & \"B\" 'C'",
            "run <rm> & go",
        );
        let mut req = req;
        req.subtitle = "Ada & Bob".to_string();
        let script = windows_scripts::toast_script(&req);

        assert!(
            script.contains("CreateToastNotifier('Goble').Show($toast)"),
            "{script}"
        );
        assert!(
            script.contains("launch=\"goble://conversation/conv_one_\""),
            "{script}"
        );
        assert!(
            script.contains("Approve &lt;A&gt; &amp; &quot;B&quot; &apos;C&apos;"),
            "{script}"
        );
        assert!(
            script.contains("Ada &amp; Bob — run &lt;rm&gt; &amp; go"),
            "{script}"
        );
        let group = windows_scripts::short_group_hash(&req.group_id());
        let tag =
            windows_scripts::short_group_hash(&format!("{}:{}", req.group_id(), req.kind.slug()));
        assert_eq!(group.len(), 12);
        assert_eq!(tag.len(), 12);
        assert!(group.chars().all(|ch| ch.is_ascii_hexdigit()), "{group}");
        assert!(
            script.contains(&format!("$toast.Group = '{group}'")),
            "{script}"
        );
        assert!(
            script.contains(&format!("$toast.Tag = '{tag}'")),
            "{script}"
        );
        assert_ne!(group, tag);
    }

    #[test]
    fn windows_sound_script_quotes_paths_sets_volume_and_has_soundplayer_fallback() {
        let script = windows_scripts::sound_script(Path::new("/tmp/Ada's chime.wav"), 42);
        assert!(
            script.contains("[System.Uri]'\\tmp\\Ada''s chime.wav'"),
            "{script}"
        );
        assert!(script.contains("$player.Volume = 0.42"), "{script}");
        assert!(
            script.contains("System.Media.SoundPlayer '\\tmp\\Ada''s chime.wav'"),
            "{script}"
        );
        assert!(
            script.contains("Add-Type -AssemblyName PresentationCore"),
            "{script}"
        );
        // Volumes clamp at 100 rather than producing >1.0.
        let full = windows_scripts::sound_script(Path::new(r"C:\tmp\chime.wav"), 150);
        assert!(full.contains("$player.Volume = 1.00"), "{full}");
    }

    #[test]
    fn windows_powershell_invocation_keeps_flags_and_sta() {
        let args = windows_scripts::powershell_args("Write-Host hi", &["-Sta"]);
        assert_eq!(
            args,
            vec![
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Sta",
                "-Command",
                "Write-Host hi",
            ]
        );
        let toast_args = windows_scripts::powershell_args("toast", &[]);
        assert!(!toast_args.contains(&"-Sta".to_string()));
    }

    #[test]
    fn macos_notification_payload_and_afplay_arguments() {
        let req = request(
            NotificationKind::TurnFinished,
            "conv one",
            "Agent turn finished",
            "Ada — done",
        );
        let payload = mac_scripts::notification_payload(&req, 7);
        assert_eq!(payload.identifier, "goble-conversation-conv_one-7");
        assert_eq!(payload.title, "Agent turn finished");
        assert_eq!(payload.subtitle, "");
        assert_eq!(payload.body, "Ada — done");
        assert_eq!(payload.thread_identifier, "goble-conversation-conv_one");
        assert_eq!(payload.conversation_id, "conv one");

        assert_eq!(
            mac_scripts::afplay_args(Path::new("/System/Library/Sounds/Glass.aiff"), 42),
            vec!["-v", "0.42", "/System/Library/Sounds/Glass.aiff"]
        );
        assert_eq!(
            mac_scripts::afplay_args(Path::new("/tmp/chime.wav"), 100),
            vec!["-v", "1.00", "/tmp/chime.wav"]
        );
    }

    #[test]
    fn volume_scales_to_each_native_player_range() {
        assert_eq!(pulse_volume(100), 65_536);
        assert_eq!(pulse_volume(0), 0);
        assert_eq!(pulse_volume(42), 27_525);
        assert_eq!(linear_volume(42), "0.42");
        assert_eq!(linear_volume(100), "1.00");
        assert_eq!(canberra_volume_db(100), "0.00");
        assert!(canberra_volume_db(42).parse::<f32>().unwrap() < 0.0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_notify_args_carry_app_name_title_body_and_conversation_group() {
        let req = request(
            NotificationKind::ActionNeeded,
            "c42",
            "Command needs approval",
            "Ada — git status",
        );
        let args = linux::notify_send_args(&req);
        assert!(args.contains(&"--app-name=Goble".to_string()));
        assert!(args
            .iter()
            .any(|a| a.contains("x-dunst-stack-tag:goble-conversation-c42")));
        assert!(args.iter().any(|a| a.contains("goble-conversation:c42")));
        assert!(args.contains(&"Command needs approval".to_string()));
        assert!(args.contains(&"Ada — git status".to_string()));
    }

    #[test]
    fn command_backend_without_tools_is_honestly_unsupported() {
        let empty = tempfile::tempdir().expect("temp dir");
        let mut backend = CommandBackend::with_path_override(empty.path().as_os_str());
        let req = request(NotificationKind::TurnFinished, "c1", "Done", "body");
        let result = backend.send_notification(&req);
        assert!(
            matches!(result, DeliveryResult::Unsupported(_)),
            "missing tool must not report delivered: {result:?}"
        );
        let sound = backend.play_sound(&SoundRequest {
            kind: NotificationKind::TurnFinished,
            volume: 42,
        });
        assert!(
            matches!(sound, DeliveryResult::Unsupported(_)),
            "missing player must not report delivered: {sound:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn command_backend_with_fake_notify_send_and_player_proves_delivery_and_volume() {
        use std::os::unix::fs::PermissionsExt;

        let _env_guard = crate::test_support::lock_process_env();
        let dir = tempfile::tempdir().expect("temp dir");
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).expect("bin dir");
        let notify_log = dir.path().join("notify.log");
        let sound_log = dir.path().join("sound.log");
        std::env::set_var("GOBLE_NOTIFY_LOG", &notify_log);
        std::env::set_var("GOBLE_SOUND_LOG", &sound_log);

        let notify = bin.join("notify-send");
        std::fs::write(
            &notify,
            "#!/bin/sh\nprintf 'notify-send' >> \"$GOBLE_NOTIFY_LOG\"\nfor arg in \"$@\"; do printf '|%s' \"$arg\" >> \"$GOBLE_NOTIFY_LOG\"; done\nprintf '\\n' >> \"$GOBLE_NOTIFY_LOG\"\nif [ \"$GOBLE_FAKE_CLICK\" = \"1\" ]; then printf 'default\\n'; fi\n",
        )
        .expect("write notify-send");
        let player = bin.join("paplay");
        std::fs::write(
            &player,
            "#!/bin/sh\nprintf 'paplay' >> \"$GOBLE_SOUND_LOG\"\nfor arg in \"$@\"; do printf '|%s' \"$arg\" >> \"$GOBLE_SOUND_LOG\"; done\nprintf '\\n' >> \"$GOBLE_SOUND_LOG\"\n",
        )
        .expect("write paplay");
        for file in [&notify, &player] {
            let mut permissions = std::fs::metadata(file).unwrap().permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(file, permissions).unwrap();
        }

        let mut backend = CommandBackend::with_path_override(bin.as_os_str().to_os_string());
        let req = request(
            NotificationKind::ActionNeeded,
            "c42",
            "Command needs approval",
            "Ada — git status",
        );
        assert_eq!(backend.send_notification(&req), DeliveryResult::Delivered);
        let sound = backend.play_sound(&SoundRequest {
            kind: NotificationKind::ActionNeeded,
            volume: 42,
        });
        assert_eq!(sound, DeliveryResult::Delivered);

        let log = std::fs::read_to_string(&notify_log).expect("notify log");
        assert!(log.contains("notify-send"), "{log}");
        assert!(log.contains("--app-name=Goble"), "{log}");
        assert!(log.contains("Command needs approval"), "{log}");
        assert!(log.contains("c42"), "{log}");
        let sound_log_text = std::fs::read_to_string(&sound_log).expect("sound log");
        assert!(sound_log_text.contains("paplay"), "{sound_log_text}");
        assert!(
            sound_log_text.contains("--volume=27525"),
            "{sound_log_text}"
        );

        // A click reported by notify-send reaches the backend's click queue.
        std::env::set_var("GOBLE_FAKE_CLICK", "1");
        assert_eq!(backend.send_notification(&req), DeliveryResult::Delivered);
        assert_eq!(backend.take_clicks(), vec!["c42".to_string()]);
        std::env::remove_var("GOBLE_FAKE_CLICK");
        std::env::remove_var("GOBLE_NOTIFY_LOG");
        std::env::remove_var("GOBLE_SOUND_LOG");
    }

    #[test]
    fn ui_state_dispatch_gates_by_focus_preferences_and_volume() {
        let mut state = UiState::mock();
        let recorder = state.install_recording_backend();
        state.agent_notifications = true;
        state.agent_sounds = false;
        state.agent_sound_volume = 100;
        state.set_window_focused(false);

        state.apply_command_proposed(&goble_desktop_service::CommandProposedEvent {
            chat_id: "c1".to_string(),
            id: "call-1".to_string(),
            candidates: vec!["git status".to_string()],
            cwd: "/workspace".to_string(),
        });
        assert_eq!(recorder.notification_count(), 1);
        assert_eq!(recorder.sound_count(), 0);
        let sent = recorder.notifications()[0].clone();
        assert_eq!(sent.app_name, "Goble");
        assert_eq!(sent.title, "Command needs approval");
        assert!(sent.body.contains("git status"));
        assert_eq!(sent.kind, NotificationKind::ActionNeeded);

        // The same event for the focused visible conversation is suppressed.
        let mut state = UiState::mock();
        let recorder = state.install_recording_backend();
        state.set_window_focused(true);
        state.apply_command_proposed(&goble_desktop_service::CommandProposedEvent {
            chat_id: "c1".to_string(),
            id: "call-2".to_string(),
            candidates: vec!["rm -rf build".to_string()],
            cwd: "/workspace".to_string(),
        });
        assert_eq!(recorder.notification_count(), 0);
        assert_eq!(
            state
                .last_alert_outcome()
                .and_then(|outcome| outcome.decision.skip),
            Some(SkipReason::FocusedVisibleConversation)
        );
        // A different conversation still alerts while the app is focused.
        state.raise_inbox(
            1,
            "c2",
            InboxKind::Done,
            "Agent turn finished",
            "The turn completed.",
        );
        assert_eq!(recorder.notification_count(), 1);

        // Notifications off still plays sounds when the sound switch is on.
        let mut state = UiState::mock();
        let recorder = state.install_recording_backend();
        state.agent_notifications = false;
        state.agent_sounds = true;
        state.agent_sound_volume = 42;
        state.set_window_focused(false);
        state.finish_turn(1, crate::state::TurnOutcome::Success);
        assert_eq!(recorder.notification_count(), 0);
        assert_eq!(
            recorder.sounds(),
            vec![SoundRequest {
                kind: NotificationKind::TurnFinished,
                volume: 42,
            }]
        );

        // Both switches off: nothing is sent and the throttle is not consumed.
        let mut state = UiState::mock();
        let recorder = state.install_recording_backend();
        state.agent_notifications = false;
        state.agent_sounds = false;
        state.set_window_focused(false);
        state.raise_inbox(
            1,
            "c2",
            InboxKind::Approval,
            "Command needs approval",
            "git diff",
        );
        assert_eq!(recorder.notification_count(), 0);
        state.agent_notifications = true;
        state.raise_inbox(
            1,
            "c3",
            InboxKind::Approval,
            "Command needs approval",
            "git log",
        );
        assert_eq!(recorder.notification_count(), 1);
    }

    #[test]
    fn ui_state_duplicate_events_notify_once_and_click_opens_conversation() {
        let mut state = UiState::mock();
        let recorder = state.install_recording_backend();
        state.agent_notifications = true;
        state.agent_sounds = false;
        state.set_window_focused(false);

        // chat:error raises the Error item; the following turn_finished failed
        // is the same report and must not notify twice.
        state.begin_turn(1);
        state.apply_turn_error("c1", "boom");
        state.finish_turn(
            1,
            crate::state::TurnOutcome::Failed(Some("boom".to_string())),
        );
        assert_eq!(
            recorder.notification_count(),
            1,
            "the duplicate is suppressed"
        );

        // A click reported by the backend opens/focuses the conversation.
        recorder.push_click("c2");
        let opened = state.poll_notification_clicks(None);
        assert_eq!(opened, 1);
        assert_eq!(state.selected_id.as_deref(), Some("c2"));
        assert_eq!(
            state.pane_conversation_id(state.active_pane_id).as_deref(),
            Some("c2")
        );
    }

    #[test]
    fn ui_state_preferences_follow_persisted_config_and_survive_reload() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            "[app]\nagent_notifications = false\nagent_sounds = true\nagent_sound_volume = 42\n",
        )
        .expect("seed config");
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory().expect("store"),
            ThreadStore::new(dir.path()).expect("thread store"),
        ));
        desktop.set_config_path(config);
        let mut state = UiState::mock();
        state.refresh_settings_all(&desktop);
        assert_eq!(
            state.notification_preferences(),
            NotificationPreferences {
                notifications_enabled: false,
                sounds_enabled: true,
                volume: 42,
            }
        );
        let recorder = state.install_recording_backend();
        state.set_window_focused(false);
        state.raise_inbox(
            1,
            "c2",
            InboxKind::Approval,
            "Command needs approval",
            "git status",
        );
        assert_eq!(
            recorder.notification_count(),
            0,
            "notifications off gates OS"
        );
        assert_eq!(recorder.sounds().len(), 1, "sounds on plays independently");
        assert_eq!(recorder.sounds()[0].volume, 42);
    }
}
