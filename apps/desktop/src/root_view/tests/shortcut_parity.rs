//! Shortcut parity: the root answers the same global chords with Ctrl on
//! Linux/Windows and with Command on macOS, including the chords the settings
//! list and the native menus advertise. The event layer treats either modifier
//! as the chord modifier; these cases drive both modifier flags through the
//! mounted app tree so a regression that narrows one chord back to Command only
//! fails here.

use super::*;

use goble_ui::elements::Element;
use goble_ui::event::{DispatchedEvent, ModifiersState};
use goble_ui::geometry::vec2f;
use goble_ui::test_util::render_element;

fn scene() -> (Box<dyn Element>, Rc<RefCell<UiState>>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let app = AppContext::default();
    let view = RootView::new(&app, &desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.onboarding_open = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.settings_overlay_open = false;
        s.shortcuts_help_open = false;
    }
    (Box::new(view), state, dir)
}

fn press(
    root: &mut Box<dyn Element>,
    app: &AppContext,
    key: &str,
    modifiers: ModifiersState,
) -> bool {
    let mut ctx = EventContext;
    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: key.to_string(),
            modifiers,
        },
        &mut ctx,
        app,
    )
}

fn chord(command: bool, shift: bool) -> ModifiersState {
    ModifiersState {
        command,
        ctrl: !command,
        shift,
        ..ModifiersState::default()
    }
}

fn leaf_count(state: &Rc<RefCell<UiState>>) -> usize {
    state.borrow().spaces[0].root.leaf_count()
}

#[test]
fn split_chords_answer_ctrl_off_macos_and_command_on_macos() {
    let app = AppContext::default();
    let (mut root, state, _dir) = scene();
    let _ = render_element(&mut root, vec2f(1200.0, 800.0), &app);

    // Ctrl+Space (Linux/Windows) and Cmd+Space (macOS) both split right.
    let before = leaf_count(&state);
    assert!(
        press(&mut root, &app, " ", chord(false, false)),
        "Ctrl+Space is consumed"
    );
    assert_eq!(leaf_count(&state), before + 1, "Ctrl+Space splits right");
    let before = leaf_count(&state);
    assert!(
        press(&mut root, &app, " ", chord(true, false)),
        "Cmd+Space is consumed"
    );
    assert_eq!(leaf_count(&state), before + 1, "Cmd+Space splits right");

    // Cmd+Shift+D was historically Command-only; Ctrl+Shift+D must split down
    // on Linux/Windows exactly as Command+Shift+D does on macOS.
    let before = leaf_count(&state);
    assert!(
        press(&mut root, &app, "d", chord(false, true)),
        "Ctrl+Shift+D is consumed"
    );
    assert_eq!(
        leaf_count(&state),
        before + 1,
        "Ctrl+Shift+D splits the active pane down"
    );
    let before = leaf_count(&state);
    assert!(
        press(&mut root, &app, "d", chord(true, true)),
        "Cmd+Shift+D is consumed"
    );
    assert_eq!(
        leaf_count(&state),
        before + 1,
        "Cmd+Shift+D splits the active pane down too"
    );
}

#[test]
fn settings_and_shortcuts_help_chords_answer_ctrl_and_command() {
    for command in [false, true] {
        let app = AppContext::default();

        let (mut root, state, _dir) = scene();
        let _ = render_element(&mut root, vec2f(1200.0, 800.0), &app);
        assert!(
            press(&mut root, &app, ",", chord(command, false)),
            "the platform chord + comma is consumed"
        );
        assert!(
            state.borrow().settings_overlay_open,
            "Cmd/Ctrl+, opens Settings ({})",
            if command { "Command" } else { "Ctrl" }
        );

        let (mut root, state, _dir) = scene();
        let _ = render_element(&mut root, vec2f(1200.0, 800.0), &app);
        assert!(
            press(&mut root, &app, "k", chord(command, false)),
            "the platform chord + K is consumed"
        );
        assert!(
            state.borrow().shortcuts_help_open,
            "Cmd/Ctrl+K opens the shortcuts panel ({})",
            if command { "Command" } else { "Ctrl" }
        );
    }
}

#[test]
fn close_and_new_conversation_accept_both_chord_modifiers() {
    let app = AppContext::default();
    for command in [false, true] {
        let (mut root, state, _dir) = scene();
        let _ = render_element(&mut root, vec2f(1200.0, 800.0), &app);

        // Mark a real conversation-view pane so Ctrl/Cmd+W closes it through
        // the ordinary close-pane action instead of being swallowed elsewhere.
        let before = leaf_count(&state);
        assert!(press(&mut root, &app, " ", chord(command, false)));
        assert_eq!(leaf_count(&state), before + 1);
        assert!(
            press(&mut root, &app, "w", chord(command, false)),
            "Cmd/Ctrl+W is consumed"
        );
        assert_eq!(
            leaf_count(&state),
            before,
            "Cmd/Ctrl+W closes the active pane"
        );

        let spaces_before = state.borrow().spaces.len();
        assert!(
            press(&mut root, &app, "n", chord(command, false)),
            "Cmd/Ctrl+N is consumed"
        );
        assert_eq!(
            state.borrow().spaces.len(),
            spaces_before + 1,
            "Cmd/Ctrl+N starts a new conversation tab"
        );
    }
}
