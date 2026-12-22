//! Integration tests for the new-conversation composer's Pie-style context row:
//! the three quiet chips over the editor (environment, folder, branch), their
//! real dropdowns, and the folder/branch wiring behind them.

mod common;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_desktop_service::DesktopState;
use goble_ui::elements::{AppContext, Element};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::Vector2F;
use goble_ui::render::RenderCommand;
use goble_ui::test_util::render_element;
use goble_ui::theme::ColorToken;
use goble_ui::vec2f;

fn window() -> Vector2F {
    vec2f(1600.0, 1000.0)
}

/// Mount the real app over `desktop` with the first-run overlays out of the way.
fn mount(desktop: &Arc<DesktopState>) -> (Box<dyn Element>, Rc<RefCell<UiState>>, AppContext) {
    let app = AppContext::default();
    let view = RootView::new(&app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
    }
    (Box::new(view), state, app)
}

fn frame(root: &mut Box<dyn Element>, app: &AppContext) -> Vec<RenderCommand> {
    render_element(root, window(), app)
}

fn click(root: &mut Box<dyn Element>, app: &AppContext, at: Vector2F) {
    for event in [
        DispatchedEvent::MouseDown {
            position: at,
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: at,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut goble_ui::elements::EventContext, app);
    }
}

/// The y of a drawn run near the bottom of the window (the composer's own
/// band), so a context chip is not confused with the same word elsewhere.
fn composer_text(commands: &[RenderCommand], text: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text: run, origin, ..
        } if run == text && origin.y > window().y * 0.6 => Some(*origin),
        _ => None,
    })
}

fn drawn_texts(commands: &[RenderCommand]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The first drawn run of `text`, wherever it is (chip or open menu).
fn drawn_text(commands: &[RenderCommand], text: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText {
            text: run, origin, ..
        } if run == text => Some(*origin),
        _ => None,
    })
}

fn dispatch_key(root: &mut Box<dyn Element>, app: &AppContext, key: &str) {
    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers: goble_ui::event::ModifiersState::default(),
        },
        &mut goble_ui::elements::EventContext,
        app,
    );
}

/// Create a real repository at `path`, checked out on `branch`, with one commit
/// so `git branch` has a branch to list. `false` when git is unavailable.
fn make_repo(path: &Path, branch: &str) -> bool {
    std::fs::create_dir_all(path).expect("repo dir");
    let git = |args: &[&str]| -> bool {
        std::process::Command::new("git")
            .arg("-C")
            .arg(path)
            .args(args)
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    };
    if !git(&["init", "--initial-branch=main"]) {
        return false;
    }
    if !git(&[
        "-c",
        "user.email=test@example.com",
        "-c",
        "user.name=Test",
        "commit",
        "--allow-empty",
        "-m",
        "init",
    ]) {
        return false;
    }
    if branch != "main" && !git(&["checkout", "-b", branch]) {
        return false;
    }
    true
}

/// EE: a new conversation's composer card leads with the three quiet Pie chips
/// over the editor, each opening its real dropdown; the same row stays after
/// the first message.
#[test]
fn the_new_conversation_composer_shows_the_three_context_chips_and_menus() {
    let (desktop, dir) = common::desktop_state();
    let repo = dir.path().join("fsd-carla");
    if !make_repo(&repo, "feature/x") {
        return; // no git on this machine: nothing to check out
    }
    let cli_project = dir.path().join("CLI Project");
    std::fs::create_dir_all(&cli_project).expect("CLI project dir");
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.add_workspace(cli_project.to_str().expect("utf8 path"), None);
        s.set_active_pane_path(repo.to_string_lossy().to_string());
        s.composer_focused = true;
    }

    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for chip in ["This Computer", "fsd-carla", "feature/x"] {
        assert!(
            composer_text(&commands, chip).is_some(),
            "the new-conversation context row shows {chip:?}: {texts:?}"
        );
    }
    let bottom_icons: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if origin.y > window().y * 0.6 => {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    for icon in ["environment-computer", "folder", "branch"] {
        assert!(
            bottom_icons.contains(&icon),
            "the context row draws the {icon:?} glyph: {bottom_icons:?}"
        );
    }

    // Environment dropdown: the configured environments.
    let env = composer_text(&commands, "This Computer").expect("environment chip");
    click(&mut root, &app, env + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| text.contains("Remote")),
        "the environment menu lists the configured worker: {texts:?}"
    );
    click(&mut root, &app, env + vec2f(8.0, 6.0));

    // Folder dropdown: the directory rows and the native picker.
    let commands = frame(&mut root, &app);
    let folder = composer_text(&commands, "fsd-carla").expect("folder chip");
    click(&mut root, &app, folder + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for row in ["New Project", "No Project", "CLI Project"] {
        assert!(
            texts.iter().any(|text| *text == row),
            "the project menu shows {row:?}: {texts:?}"
        );
    }
    // 1571: the tray marks the bound project with its check and hover band;
    // the project's NAME is normal label ink, never the popup's default accent.
    let project_name_inks: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawText { text, color, .. } if text == "fsd-carla" => Some(*color),
            _ => None,
        })
        .collect();
    assert!(
        project_name_inks.len() >= 2,
        "the project chip and its selected tray row both draw: {texts:?}"
    );
    assert!(
        project_name_inks
            .iter()
            .all(|ink| *ink == app.theme.color(ColorToken::Text)),
        "a bound project's name is normal Text ink in the tray: {project_name_inks:?}"
    );
    click(&mut root, &app, folder + vec2f(8.0, 6.0));

    // Branch dropdown: the repository's branches. The branch listing runs on
    // a background worker, so render frames until its answer lands in the open
    // menu rather than assuming the first frame already has it.
    let commands = frame(&mut root, &app);
    let branch = composer_text(&commands, "feature/x").expect("branch chip");
    click(&mut root, &app, branch + vec2f(8.0, 6.0));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let commands = loop {
        let commands = frame(&mut root, &app);
        if drawn_texts(&commands).iter().any(|text| *text == "main") {
            break commands;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the branch worker lands the repository's main branch: {:?}",
            drawn_texts(&commands)
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| *text == "main"),
        "the branch menu lists the repository's main branch: {texts:?}"
    );
    let main = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "main" => Some(*origin),
            _ => None,
        })
        .expect("the branch menu's main row");
    click(&mut root, &app, main + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    assert!(
        composer_text(&commands, "main").is_some(),
        "picking a branch binds it to the conversation's chip"
    );

    // A first prompt retires the row: append a user message to the pane's
    // conversation and render the existing-conversation composer.
    let chat = state
        .borrow()
        .pane_conversation_id(state.borrow().active_pane_id)
        .expect("the pane is bound to a conversation");
    desktop
        .add_chat_message(&chat, "user", "first prompt")
        .expect("append the first message");
    state.borrow_mut().refresh_messages(&desktop);
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for chip in ["This Computer", "fsd-carla", "main"] {
        assert!(
            composer_text(&commands, chip).is_none(),
            "the context row is retired after the first message ({chip:?}): {texts:?}"
        );
    }
}

/// EE: picking a folder in the chip's tray moves the pane's working directory
/// and re-reads the branch of the repository it now sits in.
#[test]
fn the_folder_chip_updates_the_path_and_the_branch() {
    let (desktop, dir) = common::desktop_state();
    let parent = dir.path().join("work");
    let repo = parent.join("repo-a");
    if !make_repo(&repo, "main") {
        return;
    }
    let (mut root, state, app) = mount(&desktop);
    {
        // One level above the repository: the parent has no branch. The
        // repository is a known project, so the project tray can bind it.
        let mut s = state.borrow_mut();
        s.set_active_pane_path(parent.to_string_lossy().to_string());
        s.add_workspace(repo.to_str().expect("utf8 path"), None);
        s.composer_focused = true;
        assert_eq!(s.pane_controls(s.active_pane_id).branch, "");
    }
    let commands = frame(&mut root, &app);
    let folder = composer_text(&commands, "work").expect("folder chip");
    click(&mut root, &app, folder + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let row = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "repo-a" => Some(*origin),
            _ => None,
        })
        .expect("the folder tray lists repo-a");
    click(&mut root, &app, row + vec2f(8.0, 6.0));
    {
        let s = state.borrow();
        let pane_id = s.active_pane_id;
        assert_eq!(
            s.pane_sessions
                .get(&pane_id)
                .map(|session| session.path.as_str()),
            Some(repo.to_str().expect("utf8 path")),
            "the folder choice moves the pane's working directory"
        );
        assert_eq!(
            s.pane_controls(pane_id).branch,
            "main",
            "the folder change re-reads the repository's branch"
        );
    }
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    assert!(
        composer_text(&commands, "repo-a").is_some() && composer_text(&commands, "main").is_some(),
        "the chips show the new folder and branch: {texts:?}"
    );
}

/// EE: outside a git repository the branch chip is hidden; the folder and
/// environment chips stay.
#[test]
fn a_folder_without_git_hides_the_branch_chip() {
    let (desktop, dir) = common::desktop_state();
    let plain = dir.path().join("plain-folder");
    std::fs::create_dir_all(&plain).expect("plain dir");
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(plain.to_string_lossy().to_string());
        s.composer_focused = true;
        assert_eq!(s.pane_controls(s.active_pane_id).branch, "");
    }
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    assert!(
        composer_text(&commands, "plain-folder").is_some(),
        "the folder chip still names the directory: {texts:?}"
    );
    assert!(
        composer_text(&commands, "This Computer").is_some(),
        "the environment chip stays: {texts:?}"
    );
    let bottom_icons: Vec<&str> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawIcon { name, origin, .. } if origin.y > window().y * 0.6 => {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(
        !bottom_icons.contains(&"branch"),
        "no branch chip outside a repository: {bottom_icons:?}"
    );
}

/// EH: the environment popover is the reference's three places, and SSH Host
/// opens the searchable flyout with Recent / SSH Config groups and the
/// Connect action. Typing filters the host rows.
#[test]
fn the_environment_popover_lists_the_three_places_and_a_searchable_ssh_flyout() {
    use goble_core::ssh_hosts::SshHost;

    let (desktop, dir) = common::desktop_state();
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.ssh_config_hosts = vec![
            SshHost {
                alias: "myvps".to_string(),
                hostname: "vps.example.com".to_string(),
                user: "ada".to_string(),
                port: 22,
                identity_files: Vec::new(),
                known: true,
            },
            SshHost {
                alias: "github.com".to_string(),
                hostname: "github.com".to_string(),
                user: "git".to_string(),
                port: 22,
                identity_files: Vec::new(),
                known: true,
            },
        ];
        s.ssh_config_hosts_loaded = true;
        s.ssh_recent_hosts = vec!["worker2".to_string()];
        s.set_active_pane_path(dir.path().to_string_lossy().to_string());
        s.composer_focused = true;
    }
    let commands = frame(&mut root, &app);
    let env = composer_text(&commands, "This Computer").expect("environment chip");
    click(&mut root, &app, env + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for row in ["This Computer", "Remote", "SSH Host"] {
        assert!(
            texts.iter().any(|text| *text == row),
            "missing {row:?}: {texts:?}"
        );
    }
    for detail in ["Runs on this machine", "Runs in a cloud environment"] {
        assert!(
            texts.iter().any(|text| *text == detail),
            "missing description {detail:?}: {texts:?}"
        );
    }

    let ssh = drawn_text(&commands, "SSH Host").expect("SSH Host row");
    click(&mut root, &app, ssh + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for row in [
        "Search Hosts…",
        "Recent",
        "worker2",
        "SSH Config",
        "myvps",
        "github.com",
        "+ Connect to SSH Host…",
    ] {
        assert!(
            texts.iter().any(|text| *text == row),
            "the SSH flyout shows {row:?}: {texts:?}"
        );
    }

    // Typing in the shared search field filters the host rows on the next
    // frame while the group heading/action stay.
    for ch in ["m", "y"] {
        dispatch_key(&mut root, &app, ch);
    }
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    assert!(
        texts.iter().any(|text| *text == "myvps"),
        "the matching config host stays: {texts:?}"
    );
    for hidden in ["github.com", "worker2"] {
        assert!(
            !texts.iter().any(|text| *text == hidden),
            "the non-matching host {hidden:?} is filtered: {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|text| *text == "+ Connect to SSH Host…"),
        "the bottom action is always reachable: {texts:?}"
    );
}

/// 1611: a brand-new conversation has no project, so its rich composer names
/// that explicitly. The pane still keeps the home workspace as its real
/// directory — the chip is the only surface that says "No Project".
#[test]
fn a_new_conversation_without_a_project_names_no_project() {
    let (desktop, _dir) = common::desktop_state();
    let home = goble_app::state::home_workspace_path();
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        let pane = s.active_pane_id;
        s.pane_sessions.entry(pane).or_default().path = home.clone();
        s.composer_path = home.clone();
        // The rich composer is the focused card; the unfocused main input
        // rests as the compact pill (HE) and draws no context row.
        s.composer_focused = true;
        s.sync_active_view();
    }
    let commands = frame(&mut root, &app);
    assert!(
        composer_text(&commands, "No Project").is_some(),
        "a new conversation names No Project: {:?}",
        drawn_texts(&commands)
    );
    assert!(
        composer_text(&commands, "~").is_none(),
        "the home fallback is not drawn as the project name: {:?}",
        drawn_texts(&commands)
    );
    assert_eq!(
        state.borrow().active_working_directory(),
        home,
        "No Project still keeps the real home workspace"
    );
}

/// EH + 1346: No Project returns the pane to the home workspace — not an
/// empty directory — hides the branch it left behind, and a project chosen
/// afterwards overrides home again. Switching back to No Project returns home.
#[test]
fn no_project_falls_back_to_home_and_a_project_overrides_it() {
    let (desktop, dir) = common::desktop_state();
    let repo = dir.path().join("fsd-carla");
    if !make_repo(&repo, "main") {
        return;
    }
    let home = goble_app::state::home_workspace_path();
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        // The repository is one of the project tray's rows, so a project can
        // be chosen back from the same menu.
        s.add_workspace(repo.to_str().expect("utf8 path"), None);
        s.set_active_pane_path(repo.to_string_lossy().to_string());
        // The context row belongs to the rich focused card, not the unfocused
        // compact pill.
        s.composer_focused = true;
        assert_eq!(s.pane_controls(s.active_pane_id).branch, "main");
    }
    let commands = frame(&mut root, &app);
    let project = composer_text(&commands, "fsd-carla").expect("project chip");
    click(&mut root, &app, project + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let clear = drawn_text(&commands, "No Project").expect("No Project row");
    click(&mut root, &app, clear + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    {
        let s = state.borrow();
        let pane = s.active_pane_id;
        assert_eq!(
            s.pane_sessions
                .get(&pane)
                .map(|session| session.path.as_str()),
            Some(home.as_str()),
            "No Project resolves to the OS user's home directory"
        );
        assert_eq!(
            s.active_working_directory(),
            home,
            "the Files tree, file search and terminal cwd read home"
        );
        assert_eq!(
            s.pane_controls(pane).branch,
            "",
            "No Project clears the branch it was on"
        );
        assert_eq!(
            s.composer_path, home,
            "the composer context resolves home too"
        );
    }
    // 1611: the absence of a project is named explicitly. Home is still the
    // real workspace, but the chip must not draw the directory label `~`.
    assert!(
        composer_text(&commands, "No Project").is_some(),
        "the project chip names No Project: {texts:?}"
    );
    assert!(
        composer_text(&commands, "~").is_none(),
        "the no-project chip does not name home as ~: {texts:?}"
    );
    assert!(
        composer_text(&commands, "This Computer").is_some(),
        "the environment chip remains: {texts:?}"
    );
    let branch_icons = commands
        .iter()
        .filter(|command| {
            matches!(
                command,
                RenderCommand::DrawIcon { name, .. } if name == "branch"
            )
        })
        .count();
    assert_eq!(
        branch_icons, 0,
        "no branch chip without a project: {texts:?}"
    );

    // Choosing the repository again overrides the home fallback.
    let home_chip = composer_text(&commands, "No Project").expect("no-project chip");
    click(&mut root, &app, home_chip + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    // The tray is painted last; the sidebar may also carry the workspace row
    // with the same label, so take the menu's own run.
    let repo_row = commands
        .iter()
        .rev()
        .find_map(|command| match command {
            RenderCommand::DrawText { text, origin, .. } if text == "fsd-carla" => Some(*origin),
            _ => None,
        })
        .expect("project row");
    click(&mut root, &app, repo_row + vec2f(8.0, 6.0));
    {
        let s = state.borrow();
        let pane = s.active_pane_id;
        assert_eq!(
            s.pane_sessions
                .get(&pane)
                .map(|session| session.path.as_str()),
            Some(repo.to_str().expect("utf8 path")),
            "the chosen project overrides the home fallback"
        );
        assert_eq!(
            s.active_working_directory(),
            repo.to_string_lossy(),
            "the cwd-following surfaces move to the project"
        );
        assert_eq!(s.pane_controls(pane).branch, "main");
    }

    // And No Project from the project's own chip returns to home once more.
    let commands = frame(&mut root, &app);
    let project = composer_text(&commands, "fsd-carla").expect("project chip again");
    click(&mut root, &app, project + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let clear = drawn_text(&commands, "No Project").expect("No Project row again");
    click(&mut root, &app, clear + vec2f(8.0, 6.0));
    let s = state.borrow();
    assert_eq!(
        s.pane_sessions
            .get(&s.active_pane_id)
            .map(|session| session.path.as_str()),
        Some(home.as_str()),
        "switching back to No Project returns to home"
    );
}

/// EH: Work in a New Worktree moves the pane to a sibling worktree without
/// touching the repository's own checkout.
#[test]
fn work_in_a_new_worktree_leaves_the_checkout_untouched() {
    let (desktop, dir) = common::desktop_state();
    let repo = dir.path().join("fsd-carla");
    if !make_repo(&repo, "main") {
        return;
    }
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(repo.to_string_lossy().to_string());
        s.composer_focused = true;
    }
    let commands = frame(&mut root, &app);
    let branch = composer_text(&commands, "main").expect("branch chip");
    click(&mut root, &app, branch + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
    let worktree = drawn_text(&commands, "Work in a New Worktree").expect("worktree row");
    click(&mut root, &app, worktree + vec2f(8.0, 6.0));
    // Worktree creation runs on a worker thread: the click returns at once and
    // the pane moves on a later frame when the completion lands.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let (commands, worktree_path) = loop {
        let commands = frame(&mut root, &app);
        let path = {
            let s = state.borrow();
            let pane = s.active_pane_id;
            s.pane_sessions
                .get(&pane)
                .map(|session| session.path.clone())
                .expect("pane path")
        };
        if path != repo.to_string_lossy() && Path::new(&path).exists() {
            break (commands, path);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the pane moved to the worktree: {path}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let texts = drawn_texts(&commands);
    let git = |cwd: &Path, args: &[&str]| -> String {
        String::from_utf8(
            std::process::Command::new("git")
                .arg("-C")
                .arg(cwd)
                .args(args)
                .output()
                .expect("git")
                .stdout,
        )
        .expect("utf8")
        .trim()
        .to_string()
    };
    assert_eq!(
        git(&repo, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main",
        "the original checkout is untouched"
    );
    let worktree_branch = git(
        Path::new(&worktree_path),
        &["rev-parse", "--abbrev-ref", "HEAD"],
    );
    assert!(
        worktree_branch.ends_with("-worktree"),
        "the worktree has its own branch: {worktree_branch}"
    );
    assert!(
        git(&repo, &["worktree", "list"]).contains(&worktree_path),
        "git lists the new worktree: {texts:?}"
    );
}

/// EH: a chosen SSH host is remembered and survives a state reload.
#[test]
fn a_chosen_ssh_host_persists_in_the_recent_list() {
    let (desktop, _dir) = common::desktop_state();
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.note_ssh_recent("worker2", Some(&desktop));
        assert_eq!(s.ssh_recent_hosts, vec!["worker2".to_string()]);
    }
    let stored = desktop
        .get_ui_ssh_recents()
        .expect("the recent list persisted");
    assert!(
        stored.contains("worker2"),
        "the store holds the recent host: {stored}"
    );
    {
        let mut s = state.borrow_mut();
        s.ssh_recent_hosts.clear();
        s.refresh_ssh_recents(&desktop);
        assert_eq!(s.ssh_recent_hosts, vec!["worker2".to_string()]);
    }
    let _ = frame(&mut root, &app);
}
