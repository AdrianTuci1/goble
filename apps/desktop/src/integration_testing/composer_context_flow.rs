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

/// EE/EG: a new conversation's composer card leads with the three quiet Pie
/// chips over the editor, each opening its real dropdown; the first message
/// retires only that row, and a new/empty conversation shows it again.
#[test]
fn the_new_conversation_composer_shows_the_three_context_chips_and_menus() {
    let (desktop, dir) = common::desktop_state();
    let repo = dir.path().join("fsd-carla");
    if !make_repo(&repo, "feature/x") {
        return; // no git on this machine: nothing to check out
    }
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(repo.to_string_lossy().to_string());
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
    assert!(
        texts.iter().any(|text| *text == "Choose folder…"),
        "the folder menu offers the native chooser: {texts:?}"
    );
    click(&mut root, &app, folder + vec2f(8.0, 6.0));

    // Branch dropdown: the repository's branches.
    let commands = frame(&mut root, &app);
    let branch = composer_text(&commands, "feature/x").expect("branch chip");
    click(&mut root, &app, branch + vec2f(8.0, 6.0));
    let commands = frame(&mut root, &app);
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

    // A first prompt retires the context row: append a user message to the
    // pane's conversation, re-read the transcript (the frame the send's
    // `chat:updated` produces) and draw the existing-conversation composer.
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
            "the context row is gone after the first message ({chip:?}): {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|text| *text == "Ask anything..."),
        "the same rich composer keeps its editor after the context row retires: {texts:?}"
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
        bottom_icons.contains(&"plus"),
        "the attach control stays on the existing-conversation composer: {bottom_icons:?}"
    );
    assert!(
        !bottom_icons
            .iter()
            .any(|icon| matches!(*icon, "environment-computer" | "folder")),
        "and no context chip draws (only that row is hidden): {bottom_icons:?}"
    );

    // A new/empty conversation brings the row back: the row belongs to the
    // empty state, not to the pane.
    {
        let mut s = state.borrow_mut();
        let pane = s.active_pane_id;
        s.bind_pane_new_conversation(pane, Some(&desktop));
        s.refresh_messages(&desktop);
    }
    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for chip in ["This Computer", "fsd-carla", "main"] {
        assert!(
            composer_text(&commands, chip).is_some(),
            "a new/empty conversation shows the context row again ({chip:?}): {texts:?}"
        );
    }
}

/// EG: the first sent message retires the context row in the same transcript
/// update, while a draft typed before it survives and no second row appears.
#[test]
fn the_first_message_hides_only_the_context_row_and_keeps_the_draft() {
    let (desktop, dir) = common::desktop_state();
    let repo = dir.path().join("fsd-carla");
    if !make_repo(&repo, "main") {
        return;
    }
    let (mut root, state, app) = mount(&desktop);
    {
        let mut s = state.borrow_mut();
        s.set_active_pane_path(repo.to_string_lossy().to_string());
        s.set_active_pane_draft("keep this draft".to_string());
    }

    let commands = frame(&mut root, &app);
    let texts = drawn_texts(&commands);
    for chip in ["This Computer", "fsd-carla", "main"] {
        assert!(
            composer_text(&commands, chip).is_some(),
            "the empty conversation draws its context row ({chip:?}): {texts:?}"
        );
    }
    assert!(
        composer_text(&commands, "keep this draft").is_some(),
        "the draft draws in the empty conversation: {texts:?}"
    );

    // The send's transcript update: one user message is now the conversation.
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
            "the context row is gone in the message's own frame ({chip:?}): {texts:?}"
        );
    }
    assert_eq!(
        state.borrow().composer_draft,
        "keep this draft",
        "hiding the row does not touch the draft"
    );
    assert!(
        composer_text(&commands, "keep this draft").is_some(),
        "the draft still draws in the same rich composer: {texts:?}"
    );
    // No duplicate row: the chips are drawn nowhere at all, not merely moved.
    let context_labels = texts
        .iter()
        .filter(|text| matches!(**text, "This Computer" | "fsd-carla" | "main"))
        .count();
    assert_eq!(
        context_labels, 0,
        "the retired context row is not duplicated elsewhere: {texts:?}"
    );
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
        // One level above the repository: the parent has no branch.
        let mut s = state.borrow_mut();
        s.set_active_pane_path(parent.to_string_lossy().to_string());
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
