//! Cmd+K command palette overlay.
//!
//! Lists the app's commands (new space, splits, close pane, switch space, new
//! conversation, settings/projects, key toggles) as a keyboard-scrollable
//! overlay. Arrow keys move the selection, Enter runs the selected command,
//! Escape / backdrop click closes it without running anything, and typing
//! filters the list. The selection index and filter text live in app state so
//! they survive the per-frame element rebuild.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use goble_ui::elements::SlashMenuItem;
use goble_ui::elements::{
    AppContext, Axis, Button, ButtonVariant, Container, CrossAxisAlignment, Divider, EdgeInsets,
    Element, EventContext, Expanded, Fill, Flex, LayoutContext, MainAxisSize, PaintContext, Point,
    Scrollable, SizeConstraint, Spacer, Text,
};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::Vector2F;
use goble_ui::theme::{ColorToken, SpacingToken};
use goble_ui::Dialog;

use super::actions::UiActions;
use super::snapshot::UiSnapshot;

/// Width of the command palette panel.
pub const CMD_PALETTE_WIDTH: f32 = 520.0;

/// A single command shown in the palette: a label, an optional shortcut hint,
/// and the action to run when activated (Enter or click).
#[derive(Clone)]
pub struct PaletteCommand {
    pub label: String,
    pub shortcut: String,
    pub action: Rc<RefCell<dyn FnMut()>>,
}

impl PaletteCommand {
    pub fn new(
        label: impl Into<String>,
        shortcut: impl Into<String>,
        action: impl FnMut() + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            shortcut: shortcut.into(),
            action: Rc::new(RefCell::new(action)),
        }
    }

    /// Override the display label + shortcut hint.
    pub fn with_label(mut self, label: impl Into<String>, shortcut: impl Into<String>) -> Self {
        self.label = label.into();
        self.shortcut = shortcut.into();
        self
    }
}

/// The indices (into `commands`) of the commands matching `query`, in order.
fn filter_commands(commands: &[PaletteCommand], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    commands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            if q.is_empty() || c.label.to_lowercase().contains(&q) {
                Some(i)
            } else {
                None
            }
        })
        .collect()
}

/// What taking a row of the input's band does. A command runs something in the
/// app, on the pane's behalf; a skill or a path is part of the draft, because
/// that is where the harness reads it from.
#[derive(Clone)]
pub enum CommandEffect {
    Run(Rc<RefCell<dyn FnMut()>>),
    Insert(String),
}

/// One entry a rich input offers when its draft starts with a trigger prefix:
/// the name as it is typed after it, what taking it does, and the prefix it is
/// typed with (`/` a command, `$` a skill, `@` a path).
#[derive(Clone)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    pub prefix: char,
    pub effect: CommandEffect,
}

impl SlashCommand {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        action: impl FnMut() + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            prefix: '/',
            effect: CommandEffect::Run(Rc::new(RefCell::new(action))),
        }
    }

    /// A row that puts its token in the draft instead of running something: a
    /// skill or a path the next prompt carries.
    fn insert(
        name: impl Into<String>,
        description: impl Into<String>,
        prefix: char,
        text: String,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            prefix,
            effect: CommandEffect::Insert(text),
        }
    }
}

/// The list the draft's own trigger asks for: the harness's commands for `/`,
/// the skills it advertises for `$`, the working directory's paths for `@`.
///
/// The trigger is read from the draft the same way the band's open predicate
/// reads it, so the list the view draws and the list it filters can never
/// disagree.
/// One trigger's cached command list, its filtered row indices and the
/// materialized menu rows. The list keeps its action handles; callers reach
/// the selected command by index instead of cloning the command list.
#[derive(Default)]
struct CachedTrigger {
    commands_key: Option<u64>,
    commands: Rc<Vec<SlashCommand>>,
    filter_key: Option<(u64, usize)>,
    indices: Rc<Vec<usize>>,
    items: Rc<Vec<SlashMenuItem>>,
}

/// Per-frame caches for the composer's `/`, `$` and `@` menus. Lives beside
/// the frame tree (shared through the snapshot) so a draft that sits on the
/// same query across frames does not rebuild the action closures, matching
/// list or `SlashMenuItem` rows each frame.
pub struct SlashCommandCache {
    slash: CachedTrigger,
    skill: CachedTrigger,
    mention: CachedTrigger,
    command_builds: u64,
    filter_builds: u64,
    empty_items: Rc<Vec<SlashMenuItem>>,
    empty_commands: Rc<Vec<SlashCommand>>,
    empty_indices: Rc<Vec<usize>>,
}

impl Default for SlashCommandCache {
    fn default() -> Self {
        Self {
            slash: CachedTrigger::default(),
            skill: CachedTrigger::default(),
            mention: CachedTrigger::default(),
            command_builds: 0,
            filter_builds: 0,
            empty_items: Rc::new(Vec::new()),
            empty_commands: Rc::new(Vec::new()),
            empty_indices: Rc::new(Vec::new()),
        }
    }
}

impl std::fmt::Debug for SlashCommandCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SlashCommandCache")
            .field("command_builds", &self.command_builds)
            .field("filter_builds", &self.filter_builds)
            .finish_non_exhaustive()
    }
}

impl SlashCommandCache {
    /// Number of times the slash command list was built.
    pub fn command_builds(&self) -> u64 {
        self.command_builds
    }

    /// Number of times a filtered slash menu (indices + items) was built.
    pub fn filter_builds(&self) -> u64 {
        self.filter_builds
    }
}

/// The materialized rows plus the shared command list and selected indices
/// that [`slash_accept_cached`] runs. Cloning it is three `Rc` bumps.
#[derive(Clone)]
pub struct SlashMenuData {
    pub items: Rc<Vec<SlashMenuItem>>,
    pub commands: Rc<Vec<SlashCommand>>,
    pub indices: Rc<Vec<usize>>,
}

fn hash_str_bytes(hasher: &mut DefaultHasher, bytes: &[u8]) {
    bytes.hash(hasher);
}

fn slash_commands_key(state: &UiSnapshot) -> u64 {
    let mut h = DefaultHasher::new();
    state.active_pane_id.hash(&mut h);
    let conversation_id = state
        .pane_chat
        .get(&state.active_pane_id)
        .map(|chat| chat.conversation_id.as_str())
        .unwrap_or("");
    conversation_id.hash(&mut h);
    let harness = state
        .conversations
        .iter()
        .find(|entry| entry.id == conversation_id)
        .map(|entry| entry.harness.as_str())
        .unwrap_or("");
    harness.hash(&mut h);
    state.settings_dark_mode.hash(&mut h);
    state.vim_mode.hash(&mut h);
    let approval = match state.approval_mode {
        goble_ui::ApprovalMode::AlwaysApprove => 0u8,
        goble_ui::ApprovalMode::Manual => 1,
        goble_ui::ApprovalMode::Plan => 2,
        goble_ui::ApprovalMode::AutoReview => 3,
    };
    approval.hash(&mut h);
    for command in &state.composer_catalog.commands {
        command.name.hash(&mut h);
        command.description.hash(&mut h);
        command.action.hash(&mut h);
        (command.trigger == goble_harness_types::ComposerTrigger::Slash).hash(&mut h);
    }
    h.finish()
}

fn trigger_commands_key(
    trigger: goble_ui::elements::DraftTrigger,
    state: &UiSnapshot,
) -> u64 {
    let mut h = DefaultHasher::new();
    match trigger {
        goble_ui::elements::DraftTrigger::Command => {
            slash_commands_key(state).hash(&mut h);
        }
        goble_ui::elements::DraftTrigger::Skill => {
            for command in &state.composer_catalog.commands {
                command.name.hash(&mut h);
                command.description.hash(&mut h);
                (command.trigger == goble_harness_types::ComposerTrigger::Skill).hash(&mut h);
            }
        }
        goble_ui::elements::DraftTrigger::Mention => {
            state.mention_paths.hash(&mut h);
        }
    }
    h.finish()
}

/// The cached menu for `draft`: builds the command list only when its inputs
/// changed and the filtered rows only when the draft query changed.
pub fn cached_draft_menu(
    state: &UiSnapshot,
    actions: &UiActions,
    cache: &Rc<RefCell<SlashCommandCache>>,
    draft: &str,
) -> SlashMenuData {
    let Some(trigger) = goble_ui::elements::DraftTrigger::from_draft(draft) else {
        let cache = cache.borrow();
        return SlashMenuData {
            items: cache.empty_items.clone(),
            commands: cache.empty_commands.clone(),
            indices: cache.empty_indices.clone(),
        };
    };
    let commands_key = trigger_commands_key(trigger, state);
    let mut draft_hasher = DefaultHasher::new();
    hash_str_bytes(&mut draft_hasher, draft.as_bytes());
    let filter_key = (draft_hasher.finish(), draft.len());
    let mut cache = cache.borrow_mut();
    let cache = &mut *cache;
    let slot = match trigger {
        goble_ui::elements::DraftTrigger::Command => &mut cache.slash,
        goble_ui::elements::DraftTrigger::Skill => &mut cache.skill,
        goble_ui::elements::DraftTrigger::Mention => &mut cache.mention,
    };
    let mut rebuilt_commands = false;
    if slot.commands_key != Some(commands_key) {
        let commands = match trigger {
            goble_ui::elements::DraftTrigger::Command => slash_commands(state, actions),
            goble_ui::elements::DraftTrigger::Skill => skill_commands(state),
            goble_ui::elements::DraftTrigger::Mention => mention_commands(state),
        };
        slot.commands = Rc::new(commands);
        slot.commands_key = Some(commands_key);
        slot.filter_key = None;
        cache.command_builds += 1;
        rebuilt_commands = true;
    }
    if rebuilt_commands || slot.filter_key != Some(filter_key) {
        let query = draft_query(draft).unwrap_or_default().trim().to_lowercase();
        let indices: Vec<usize> = slot
            .commands
            .iter()
            .enumerate()
            .filter(|(_, command)| {
                query.is_empty() || command.name.to_lowercase().contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        let items: Vec<SlashMenuItem> = indices
            .iter()
            .filter_map(|&index| slot.commands.get(index))
            .map(|command| {
                SlashMenuItem::new(command.name.clone(), command.description.clone())
                    .with_prefix(command.prefix)
                    .with_icon(command_icon(&command.name, command.prefix))
            })
            .collect();
        slot.indices = Rc::new(indices);
        slot.items = Rc::new(items);
        slot.filter_key = Some(filter_key);
        cache.filter_builds += 1;
    }
    SlashMenuData {
        items: slot.items.clone(),
        commands: slot.commands.clone(),
        indices: slot.indices.clone(),
    }
}

/// [`slash_accept`] over the cached command list: the selected row resolves
/// through the filtered index list and runs the shared command's effect in
/// place, without cloning the command list.
pub fn slash_accept_cached(
    commands: Rc<Vec<SlashCommand>>,
    indices: Rc<Vec<usize>>,
    close: Rc<RefCell<dyn FnMut()>>,
    insert: Rc<RefCell<dyn FnMut(String)>>,
) -> impl FnMut(usize) + 'static {
    move |index: usize| {
        let Some(command) = indices
            .get(index)
            .and_then(|&command_index| commands.get(command_index))
        else {
            (close.borrow_mut())();
            return;
        };
        match &command.effect {
            CommandEffect::Run(action) => {
                (action.borrow_mut())();
                (close.borrow_mut())();
            }
            CommandEffect::Insert(text) => (insert.borrow_mut())(text.clone()),
        }
    }
}

pub fn draft_commands(state: &UiSnapshot, actions: &UiActions, draft: &str) -> Vec<SlashCommand> {
    match goble_ui::elements::DraftTrigger::from_draft(draft) {
        Some(goble_ui::elements::DraftTrigger::Command) => slash_commands(state, actions),
        Some(goble_ui::elements::DraftTrigger::Skill) => skill_commands(state),
        Some(goble_ui::elements::DraftTrigger::Mention) => mention_commands(state),
        None => Vec::new(),
    }
}

/// One app gesture behind a catalog command. Built directly from the action
/// handle (no HashMap table and no closures for commands the catalog does not
/// list), so the per-frame cost is only the commands actually offered.
fn command_effect(
    action_id: &str,
    state: &UiSnapshot,
    actions: &UiActions,
    pane_id: u64,
) -> Option<CommandEffect> {
    let run = |action: &Rc<RefCell<dyn FnMut()>>| {
        let act = action.clone();
        CommandEffect::Run(Rc::new(RefCell::new(move || (act.borrow_mut())())))
    };
    match action_id {
        "new" => Some(run(&actions.on_create_submit)),
        "clear" => Some(run(&actions.on_clear_transcript)),
        "fork" => {
            let act = actions.on_fork_conversation.clone();
            Some(CommandEffect::Run(Rc::new(RefCell::new(move || {
                (act.borrow_mut())(pane_id)
            }))))
        }
        "stop" => Some(run(&actions.on_stop)),
        "shortcuts" => Some(run(&actions.on_toggle_shortcuts_help)),
        "settings" => Some(run(&actions.on_settings)),
        "space" => Some(run(&actions.on_add_space)),
        "split" => Some(run(&actions.on_split_right)),
        "close" => Some(run(&actions.on_close_pane)),
        "sidebar" => Some(run(&actions.on_toggle_right_sidebar)),
        "fullscreen" => Some(run(&actions.on_toggle_fullscreen)),
        "maximize" => {
            let act = actions.on_toggle_pane_maximized.clone();
            Some(CommandEffect::Run(Rc::new(RefCell::new(move || {
                (act.borrow_mut())(pane_id)
            }))))
        }
        "projects" => Some(run(&actions.on_projects)),
        "scheduled" => Some(run(&actions.on_open_crons)),
        "tasks" => Some(run(&actions.on_toggle_workflow_view)),
        "workflows" => Some(run(&actions.on_workflows)),
        "mcps" => Some(run(&actions.on_mcps)),
        "theme" => {
            // The same toggles Settings carries; either surface flips them, and
            // the choice persists.
            let toggle_dark = actions.on_toggle_dark_mode.clone();
            let dark_mode = state.settings_dark_mode;
            Some(CommandEffect::Run(Rc::new(RefCell::new(move || {
                (toggle_dark.borrow_mut())(!dark_mode)
            }))))
        }
        "vim-mode" => {
            let toggle_vim = actions.on_toggle_vim_mode.clone();
            let vim_mode = state.vim_mode;
            Some(CommandEffect::Run(Rc::new(RefCell::new(move || {
                (toggle_vim.borrow_mut())(!vim_mode)
            }))))
        }
        "always-approve" => {
            // grok-build's permission-mode command. The mode is app-wide, so
            // the command writes the same policy the composer menu and
            // Settings do.
            let select_mode = actions.on_select_approval_mode.clone();
            let current_mode = state.approval_mode;
            Some(CommandEffect::Run(Rc::new(RefCell::new(move || {
                let next = if current_mode == goble_ui::ApprovalMode::AlwaysApprove {
                    goble_ui::ApprovalMode::Manual
                } else {
                    goble_ui::ApprovalMode::AlwaysApprove
                };
                (select_mode.borrow_mut())(pane_id, next);
            }))))
        }
        _ => None,
    }
}

/// The commands a rich input offers when its draft starts with `/`: the list the
/// harness advertises, with each entry mapped to the app gesture that runs it.
/// One entry per configured model comes from the same catalog (`/model <id>`),
/// so a model the configuration dropped stops being offered.
///
/// The chord that runs a command is deliberately not repeated here: the
/// instruction strip under the input carries the gestures, and a command is run
/// from the list itself.
pub fn slash_commands(state: &UiSnapshot, actions: &UiActions) -> Vec<SlashCommand> {
    let pane_id = state.active_pane_id;
    let mut commands: Vec<SlashCommand> = state
        .composer_catalog
        .commands
        .iter()
        .filter(|command| command.trigger == goble_harness_types::ComposerTrigger::Slash)
        .filter_map(|command| {
            let effect = if let Some(model) = command.action.strip_prefix("model:") {
                // `/model <id>` is one entry per configured model: the catalog
                // names the model, the press applies it to the pane.
                let model = model.to_string();
                let act = actions.on_model_select.clone();
                let pane_id = pane_id;
                CommandEffect::Run(Rc::new(RefCell::new(move || {
                    (act.borrow_mut())(pane_id, model.clone())
                })))
            } else if let Some(skill) = command.action.strip_prefix("skill:") {
                // `/name` is the slash-command entry for a skill: taking it
                // writes the same `$name` token the `$` list writes, so the
                // agent loads the skill from one spelling.
                CommandEffect::Insert(format!("${skill} "))
            } else {
                command_effect(&command.action, state, actions, pane_id)?
            };
            Some(SlashCommand {
                name: command.name.clone(),
                description: command.description.clone(),
                prefix: '/',
                effect,
            })
        })
        .collect();
    if cfg!(debug_assertions) {
        // Dev builds can re-enter onboarding from the slash menu, beside the
        // `GOBLE_ONBOARDING=1` startup switch, so the flow can be iterated on.
        let replay = actions.on_onboarding.clone();
        commands.push(SlashCommand::new(
            "onboarding",
            "Replay the first-run setup (dev build)",
            move || (replay.borrow_mut())(crate::ui::OnboardingAction::Replay),
        ));
    }
    // A CLI harness owns its own model and approval policy, so the app's
    // switches for them do not belong in that conversation: nothing the input
    // could write would reach the harness.
    if active_conversation_harness(state).is_some() {
        commands.retain(|command| {
            command.name != "always-approve" && !command.name.starts_with("model ")
        });
    }
    commands
}

/// The skills the harness advertises, as rows a `$` draft lists. Taking one
/// writes its token into the draft: the skill is part of the next prompt, and
/// the harness reads it from what the user typed.
pub fn skill_commands(state: &UiSnapshot) -> Vec<SlashCommand> {
    state
        .composer_catalog
        .commands
        .iter()
        .filter(|command| command.trigger == goble_harness_types::ComposerTrigger::Skill)
        .map(|command| {
            SlashCommand::insert(
                command.name.clone(),
                command.description.clone(),
                '$',
                format!("${} ", command.name),
            )
        })
        .collect()
}

/// The paths a `@` draft lists: what sits in the pane's working directory, read
/// while the draft asks for it. Taking one writes `@<path>` into the draft.
pub fn mention_commands(state: &UiSnapshot) -> Vec<SlashCommand> {
    state
        .mention_paths
        .iter()
        .map(|path| {
            SlashCommand::insert(
                path.clone(),
                "Add this path to the prompt",
                '@',
                format!("@{path} "),
            )
        })
        .collect()
}

/// The CLI harness the active pane's conversation belongs to, when it belongs
/// to one. The native harness is `None`: its model and approval policy are the
/// app's, and their commands stay in the list.
fn active_conversation_harness(
    state: &UiSnapshot,
) -> Option<&'static goble_core::harness::HarnessSpec> {
    let conversation_id = state
        .pane_chat
        .get(&state.active_pane_id)
        .map(|chat| chat.conversation_id.as_str())
        .filter(|conversation_id| !conversation_id.is_empty())?;
    let entry = state
        .conversations
        .iter()
        .find(|entry| entry.id == conversation_id)?;
    goble_core::harness::harness_for(&entry.harness).filter(|spec| spec.id != "goble")
}

/// The commands whose name contains `query`, in order. An empty query matches
/// every one, so a bare `/` lists the whole set.
pub fn matching_slash_commands(commands: &[SlashCommand], query: &str) -> Vec<SlashCommand> {
    let query = query.trim().to_lowercase();
    commands
        .iter()
        .filter(|command| query.is_empty() || command.name.to_lowercase().contains(&query))
        .cloned()
        .collect()
}

/// The glyph a command's row draws at its leading edge. DSH gives every
/// built-in row a glyph (`ui-commands`' `presentation.ts`); Goble's catalogue is
/// text-only, so the app names the mark each command's gesture already has. The
/// `/model <id>` rows take the data mark DSH uses for its model command, the
/// skills take the sparkle the command palette uses, and a path row the folder.
fn command_icon(name: &str, prefix: char) -> &'static str {
    if prefix == '$' {
        return "sparkle";
    }
    if prefix == '@' {
        return "folder";
    }
    if name.starts_with("model ") {
        return "database";
    }
    match name {
        "new" => "new-chat",
        "clear" => "trash-02",
        "fork" => "git-branch",
        "stop" => "stop",
        "shortcuts" => "key-command",
        "settings" => "settings",
        "space" => "layers-three-01",
        "split" => "left-panel-open",
        "close" => "x-close",
        "sidebar" => "left-panel-close",
        "fullscreen" => "fullscreen-enter",
        "maximize" => "maximize-01",
        "projects" => "folder",
        "scheduled" => "clock",
        "tasks" | "workflows" => "workflow",
        "mcps" => "plug",
        "theme" | "onboarding" => "sparkle",
        "vim-mode" => "edit",
        "always-approve" => "sliders",
        _ => "prompt",
    }
}

/// A command list as the menu draws it: the name under its own prefix, what it
/// does, and the glyph that names its kind (DSH's row face).
pub fn slash_items(commands: &[SlashCommand]) -> Vec<SlashMenuItem> {
    commands
        .iter()
        .map(|command| {
            SlashMenuItem::new(command.name.clone(), command.description.clone())
                .with_prefix(command.prefix)
                .with_icon(command_icon(&command.name, command.prefix))
        })
        .collect()
}

/// Take the row at `index` of `commands`. A command runs and the bar it was
/// typed in is spent, so the menu closes with the draft cleared; a skill or a
/// path is written into the draft by `insert`, because it is part of the next
/// prompt and the menu's query was only how it was picked.
pub fn slash_accept(
    commands: Vec<SlashCommand>,
    close: Rc<RefCell<dyn FnMut()>>,
    insert: Rc<RefCell<dyn FnMut(String)>>,
) -> impl FnMut(usize) + 'static {
    move |index: usize| {
        let Some(command) = commands.get(index) else {
            (close.borrow_mut())();
            return;
        };
        match command.effect.clone() {
            CommandEffect::Run(action) => {
                (action.borrow_mut())();
                (close.borrow_mut())();
            }
            CommandEffect::Insert(text) => (insert.borrow_mut())(text),
        }
    }
}

/// The query a trigger draft carries: what was typed after its prefix, up to the
/// first word. The rest of the line is the command's own text, not its name.
pub fn draft_query(draft: &str) -> Option<String> {
    goble_ui::elements::DraftTrigger::from_draft(draft).map(|trigger| trigger.query(draft))
}

/// The paths a `@` draft lists: one level under `dir`, directories first and
/// then files, both alphabetical. Dot entries are left out — they are noise in a
/// prompt — and a directory that cannot be read lists nothing, so a pane that
/// lost its shell never breaks the band.
pub fn mention_paths(dir: &str, limit: usize) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut directories: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            // The slash says the row is a directory and invites the next
            // segment, the way a shell completes one.
            directories.push(format!("{name}/"));
        } else {
            files.push(name);
        }
    }
    directories.sort();
    files.sort();
    directories.into_iter().chain(files).take(limit).collect()
}

/// How long a directory's `@` listing is reused before a background refresh is
/// asked for. While the draft asks for mentions the list is served from the
/// cache; the directory is read off the frame thread, once per change/window.
pub(crate) const MENTION_CACHE_TTL: Duration = Duration::from_millis(1000);

struct MentionJob {
    generation: u64,
    cwd: String,
    limit: usize,
}

struct MentionAnswer {
    generation: u64,
    cwd: String,
    paths: Vec<String>,
}

/// The one background thread that reads `@` directories for a window. The
/// directory listing is a real `read_dir` of the machine; running it off the
/// frame keeps typing smooth in a large directory, and the worker keeps only
/// the newest queued directory while it walks.
struct MentionWorker {
    jobs: Sender<MentionJob>,
    results: Receiver<MentionAnswer>,
    cancel: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    done: Receiver<()>,
}

fn spawn_mention_worker() -> Option<MentionWorker> {
    let (jobs, incoming) = mpsc::channel::<MentionJob>();
    let (answers, results) = mpsc::channel::<MentionAnswer>();
    let (done_tx, done) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let thread_cancel = Arc::clone(&cancel);
    let thread = std::thread::Builder::new()
        .name("goble-mention-reader".to_string())
        .spawn(move || {
            while !thread_cancel.load(Ordering::Relaxed) {
                let Ok(mut job) = incoming.recv() else {
                    break;
                };
                while let Ok(newer) = incoming.try_recv() {
                    job = newer;
                }
                if thread_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let paths = mention_paths(&job.cwd, job.limit);
                if thread_cancel.load(Ordering::Relaxed) {
                    break;
                }
                if answers
                    .send(MentionAnswer {
                        generation: job.generation,
                        cwd: job.cwd,
                        paths,
                    })
                    .is_err()
                {
                    break;
                }
            }
            let _ = done_tx.send(());
        })
        .ok()?;
    Some(MentionWorker {
        jobs,
        results,
        cancel,
        thread: Some(thread),
        done,
    })
}

impl Drop for MentionWorker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        crate::preview::join_worker(
            self.thread.take(),
            &self.done,
            crate::preview::WORKER_JOIN_GRACE,
        );
    }
}

#[derive(Clone)]
struct CachedMention {
    cwd: String,
    paths: Vec<String>,
    at: Instant,
}

struct PendingMention {
    cwd: String,
    generation: u64,
}

/// The `@` mention directory cache. A request is only a short record of what
/// directory is wanted with when it was asked for; the actual `read_dir` runs
/// on [`MentionWorker`], and the frame gets the last answer while a refresh is
/// in flight. Closing the mention list drops the cached listing so the next `@`
/// starts fresh, as the old per-frame read did.
#[derive(Default)]
pub struct MentionCache {
    cached: Option<CachedMention>,
    pending: Option<PendingMention>,
    generation: u64,
    worker: Option<MentionWorker>,
}

impl MentionCache {
    /// The paths for `cwd` when the draft asks for a mention, scheduling one
    /// background read per directory/window and returning the cached list in
    /// the meantime. When the draft does not ask, the cache is cleared and the
    /// answer is empty.
    pub fn paths_for(
        &mut self,
        cwd: &str,
        asked: bool,
        limit: usize,
        now: Instant,
    ) -> Vec<String> {
        self.collect(now);
        let (paths, job) = self.plan(cwd, asked, limit, now);
        if let Some(job) = job {
            self.send(job, now);
        }
        paths
    }

    /// Whether a background read is still in flight, so the frame clock stays
    /// live until its answer is folded in.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    fn collect(&mut self, now: Instant) -> bool {
        let mut landed = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(answer) = worker.results.try_recv() {
                landed.push(answer);
            }
        }
        let mut changed = false;
        for answer in landed {
            changed |= self.apply_answer(answer, now);
        }
        changed
    }

    fn apply_answer(&mut self, answer: MentionAnswer, now: Instant) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        if pending.generation != answer.generation || pending.cwd != answer.cwd {
            return false;
        }
        self.pending = None;
        self.cached = Some(CachedMention {
            cwd: answer.cwd,
            paths: answer.paths,
            at: now,
        });
        true
    }

    fn plan(
        &mut self,
        cwd: &str,
        asked: bool,
        limit: usize,
        now: Instant,
    ) -> (Vec<String>, Option<MentionJob>) {
        if !asked {
            self.cached = None;
            self.pending = None;
            return (Vec::new(), None);
        }
        if let Some(cached) = &self.cached {
            if cached.cwd == cwd && now.saturating_duration_since(cached.at) < MENTION_CACHE_TTL {
                return (cached.paths.clone(), None);
            }
        }
        let already_pending = self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.cwd == cwd);
        let job = if already_pending {
            None
        } else {
            self.generation += 1;
            let generation = self.generation;
            self.pending = Some(PendingMention {
                cwd: cwd.to_string(),
                generation,
            });
            Some(MentionJob {
                generation,
                cwd: cwd.to_string(),
                limit,
            })
        };
        let paths = self
            .cached
            .as_ref()
            .filter(|cached| cached.cwd == cwd)
            .map(|cached| cached.paths.clone())
            .unwrap_or_default();
        (paths, job)
    }

    fn send(&mut self, job: MentionJob, now: Instant) {
        let generation = job.generation;
        let cwd = job.cwd.clone();
        let limit = job.limit;
        if self.worker.is_none() {
            self.worker = spawn_mention_worker();
        }
        if let Some(worker) = &self.worker {
            if worker.jobs.send(job).is_ok() {
                return;
            }
            self.worker = None;
        }
        // A machine that refuses the reader thread still lists the current
        // directory, exactly as the synchronous path did before.
        let answer = MentionAnswer {
            generation,
            cwd: cwd.clone(),
            paths: mention_paths(&cwd, limit),
        };
        self.apply_answer(answer, now);
    }
}

/// Build the Cmd+K command palette overlay. When `open` is false the overlay
/// occupies no space and ignores events.
#[allow(clippy::too_many_arguments)]
pub fn build_command_palette(
    _app: &AppContext,
    open: bool,
    query: &str,
    index: usize,
    commands: Vec<PaletteCommand>,
    on_change: Rc<RefCell<dyn FnMut(String)>>,
    on_move: Rc<RefCell<dyn FnMut(usize)>>,
    on_close: Rc<RefCell<dyn FnMut()>>,
) -> Box<dyn Element> {
    let content = PaletteContent {
        open,
        query: query.to_string(),
        index,
        commands,
        on_change,
        on_move,
        on_close: on_close.clone(),
        filtered: Vec::new(),
        root: None,
        size: None,
        origin: None,
    };
    Dialog::new(Box::new(content))
        .with_open(open)
        .with_width(CMD_PALETTE_WIDTH)
        .with_on_close(move || (on_close.borrow_mut())())
        .finish()
}

struct PaletteContent {
    open: bool,
    query: String,
    index: usize,
    commands: Vec<PaletteCommand>,
    on_change: Rc<RefCell<dyn FnMut(String)>>,
    on_move: Rc<RefCell<dyn FnMut(usize)>>,
    on_close: Rc<RefCell<dyn FnMut()>>,
    // Rebuilt on layout so dispatch can resolve the selected command.
    filtered: Vec<usize>,
    root: Option<Box<dyn Element>>,
    size: Option<Vector2F>,
    origin: Option<Point>,
}

impl PaletteContent {
    fn filtered_indices(&self) -> Vec<usize> {
        filter_commands(&self.commands, &self.query)
    }

    /// Clamp the selected index to the current filtered list length.
    fn clamped_index(&self) -> usize {
        let len = self.filtered.len();
        if len == 0 {
            0
        } else {
            self.index.min(len - 1)
        }
    }

    /// Run the command at filtered position `pos`.
    fn run_filtered(&mut self, pos: usize) {
        if let Some(&idx) = self.filtered.get(pos) {
            if let Some(cmd) = self.commands.get(idx) {
                (cmd.action.borrow_mut())();
            }
        }
    }

    fn rebuild(&mut self, app: &AppContext) {
        let sm = app.theme.spacing_px(SpacingToken::Sm);
        let md = app.theme.spacing_px(SpacingToken::Md);
        self.filtered = self.filtered_indices();
        let sel = self.clamped_index();

        let header = Flex::row()
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_spacing(sm)
            .with_child(
                Text::new("Commands")
                    .with_font_size(13.0)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(Spacer::new().finish())
            .with_child(
                Text::new("Esc/click-outside to close")
                    .with_font_size(10.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish();

        let display = if self.query.is_empty() {
            "Type to filter commands…".to_string()
        } else {
            self.query.clone()
        };
        let search_box = Container::new(
            Flex::row()
                .with_cross_axis_alignment(CrossAxisAlignment::Center)
                .with_spacing(sm)
                .with_child(Spacer::new().finish())
                .with_child(
                    Text::new(display)
                        .with_font_size(12.0)
                        .with_theme_color(
                            if self.query.is_empty() {
                                ColorToken::Muted
                            } else {
                                ColorToken::Text
                            },
                            app,
                        )
                        .finish(),
                )
                .with_child(Spacer::new().finish())
                .finish(),
        )
        .with_padding(EdgeInsets::uniform(md))
        .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
        .with_border(app.theme.color(ColorToken::Focus).into())
        .finish();

        let mut list = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(4.0);

        if self.filtered.is_empty() {
            list = list.with_child(
                Container::new(
                    Text::new("No commands match")
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Muted, app)
                        .finish(),
                )
                .with_padding(EdgeInsets::uniform(md))
                .finish(),
            );
        } else {
            let commands = self.commands.clone();
            for (pos, &idx) in self.filtered.iter().enumerate() {
                let cmd = &commands[idx];
                let text = if cmd.shortcut.is_empty() {
                    cmd.label.clone()
                } else {
                    format!("{}\t{}", cmd.label, cmd.shortcut)
                };
                let variant = if pos == sel {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                };
                let action = cmd.action.clone();
                let button = Button::new(
                    Text::new(text)
                        .with_font_size(12.0)
                        .with_theme_color(ColorToken::Text, app)
                        .finish(),
                )
                .with_variant(variant)
                .with_on_click(move || (action.borrow_mut())())
                .finish();
                list = list.with_child(button);
            }
        }

        let column = Flex::column()
            .with_main_axis_size(MainAxisSize::Max)
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_spacing(sm)
            .with_child(header)
            .with_child(Divider::horizontal().finish())
            .with_child(search_box)
            .with_child(Divider::horizontal().finish())
            .with_child(
                Expanded::new(Scrollable::new(list.finish(), Axis::Vertical).finish()).finish(),
            );

        let panel = Container::new(column.finish())
            .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
            .with_padding(EdgeInsets::uniform(md))
            .with_corner_radius(app.theme.radius_px());
        self.root = Some(panel.finish());
    }
}

impl Element for PaletteContent {
    fn layout(
        &mut self,
        constraint: SizeConstraint,
        ctx: &mut LayoutContext,
        app: &AppContext,
    ) -> Vector2F {
        self.filtered = self.filtered_indices();
        let size = if self.open {
            self.rebuild(app);
            self.root.as_mut().unwrap().layout(constraint, ctx, app)
        } else {
            Vector2F::zero()
        };
        self.size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        if !self.open {
            return;
        }
        self.root.as_mut().unwrap().paint(origin, ctx, app);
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
        if !self.open {
            return false;
        }
        match event {
            DispatchedEvent::KeyDown { key, .. } => {
                match key.as_str() {
                    "ArrowDown" => {
                        let len = self.filtered.len();
                        let target = if len == 0 {
                            0
                        } else {
                            (self.clamped_index() + 1).min(len - 1)
                        };
                        (self.on_move.borrow_mut())(target);
                    }
                    "ArrowUp" => {
                        let len = self.filtered.len();
                        let target = if len == 0 {
                            0
                        } else {
                            self.clamped_index().saturating_sub(1)
                        };
                        (self.on_move.borrow_mut())(target);
                    }
                    "Enter" => {
                        // Recompute so the selection reflects the current query.
                        self.filtered = self.filtered_indices();
                        let sel = self.clamped_index();
                        self.run_filtered(sel);
                    }
                    "Escape" => (self.on_close.borrow_mut())(),
                    "Backspace" => {
                        let mut q = self.query.clone();
                        q.pop();
                        (self.on_change.borrow_mut())(q);
                    }
                    c if c.chars().count() == 1 => {
                        let mut q = self.query.clone();
                        q.push_str(c);
                        (self.on_change.borrow_mut())(q);
                    }
                    _ => {}
                }
                true
            }
            // Mouse interactions (clicking a row) are handled by the row
            // Buttons, so forward them to the built tree.
            _ => self
                .root
                .as_mut()
                .map(|r| r.dispatch_event(event, ctx, app))
                .unwrap_or(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(label: &str) -> PaletteCommand {
        PaletteCommand::new(label, "", || {})
    }

    #[test]
    fn filter_commands_matches_substring_ignoring_case() {
        let commands = vec![cmd("Split right"), cmd("Close pane"), cmd("New space")];
        let idx = filter_commands(&commands, "split");
        assert_eq!(idx, vec![0]);
        let idx = filter_commands(&commands, "PANE");
        assert_eq!(idx, vec![1]);
    }

    #[test]
    fn empty_query_returns_all_commands_in_order() {
        let commands = vec![cmd("a"), cmd("b"), cmd("c")];
        assert_eq!(filter_commands(&commands, ""), vec![0, 1, 2]);
        assert_eq!(filter_commands(&commands, " "), vec![0, 1, 2]);
    }

    #[test]
    fn no_match_returns_empty() {
        let commands = vec![cmd("Split right")];
        assert!(filter_commands(&commands, "zzz").is_empty());
    }

    #[test]
    fn mention_paths_lists_directories_first_and_skips_dot_entries() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("zeta.txt"), "z").unwrap();
        std::fs::write(dir.path().join("alpha.rs"), "a").unwrap();
        let rows = mention_paths(&dir.path().to_string_lossy(), 200);
        assert_eq!(rows, vec!["src/", "alpha.rs", "zeta.txt"]);
    }

    #[test]
    fn mention_cache_reads_once_per_window_and_keeps_the_last_answer_while_refreshing() {
        let mut cache = MentionCache::default();
        let t0 = Instant::now();
        let (paths, job) = cache.plan("/project", true, 200, t0);
        assert!(paths.is_empty(), "the first frame has no listing yet");
        let job = job.expect("the first ask schedules a background read");

        let (_, duplicate) = cache.plan("/project", true, 200, t0 + Duration::from_millis(10));
        assert!(duplicate.is_none(), "a pending read is not requested twice");

        assert!(cache.apply_answer(
            MentionAnswer {
                generation: job.generation,
                cwd: "/project".to_string(),
                paths: vec!["src/".to_string(), "Cargo.toml".to_string()],
            },
            t0 + Duration::from_millis(10),
        ));
        let (paths, job) = cache.plan("/project", true, 200, t0 + Duration::from_millis(20));
        assert_eq!(paths, vec!["src/", "Cargo.toml"]);
        assert!(job.is_none(), "a fresh cached listing reads nothing");

        let stale_at = t0 + Duration::from_millis(10) + MENTION_CACHE_TTL
            + Duration::from_millis(1);
        let (paths, job) = cache.plan("/project", true, 200, stale_at);
        assert_eq!(paths, vec!["src/", "Cargo.toml"], "stale list is served while refreshing");
        assert!(job.is_some(), "a stale listing refreshes in the background");

        // A different directory does not show the previous directory's rows.
        let (paths, job) = cache.plan("/other", true, 200, stale_at);
        assert!(paths.is_empty());
        assert!(job.is_some(), "a changed directory requests its own listing");

        // Closing the mention list clears the cache; the next @ starts fresh.
        let (paths, job) = cache.plan("/project", false, 200, stale_at);
        assert!(paths.is_empty());
        assert!(job.is_none());
        let (paths, job) = cache.plan("/project", true, 200, stale_at);
        assert!(paths.is_empty());
        assert!(job.is_some(), "reopening asks for a fresh background read");
    }

    #[test]
    fn run_filtered_triggers_the_selected_commands_action() {
        use std::cell::Cell;
        let fired_a = Rc::new(Cell::new(0usize));
        let fired_b = Rc::new(Cell::new(0usize));
        let a = PaletteCommand::new("New space", "⌘⇧N", {
            let fired_a = Rc::clone(&fired_a);
            move || fired_a.set(fired_a.get() + 1)
        });
        let b = PaletteCommand::new("Split right", "⌘ ", {
            let fired_b = Rc::clone(&fired_b);
            move || fired_b.set(fired_b.get() + 1)
        });
        let mut content = PaletteContent {
            open: true,
            query: String::new(),
            index: 0,
            commands: vec![a, b],
            on_change: Rc::new(RefCell::new(|_: String| {})),
            on_move: Rc::new(RefCell::new(|_: usize| {})),
            on_close: Rc::new(RefCell::new(|| {})),
            // "Split right" is the only filtered match at position 0.
            filtered: vec![1],
            root: None,
            size: None,
            origin: None,
        };
        content.run_filtered(0);
        assert_eq!(fired_b.get(), 1, "selected command should run");
        assert_eq!(fired_a.get(), 0, "unselected command should not run");
    }
}
