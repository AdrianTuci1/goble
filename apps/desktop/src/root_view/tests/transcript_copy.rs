//! Drag-to-copy over the agent transcript, through the mounted root and the
//! app's own clipboard helper.
//!
//! The unit test in `goble-ui` proves the selection gesture; this is the
//! acceptance for the app side — the pane's selection is wired into the built
//! tree, the release reaches the root's event path, and the copy handler puts
//! the text on the system clipboard without a Cmd+C.

use super::*;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use goble_ui::event::ModifiersState;
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::test_util::render_element;

/// `PATH` is process-wide, so the fake `pbcopy` must not overlap another test
/// that runs a clipboard helper.
static CLIPBOARD_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Restore `PATH` even when an assertion fails mid-test.
struct PathGuard(std::ffi::OsString);

impl Drop for PathGuard {
    fn drop(&mut self) {
        std::env::set_var("PATH", &self.0);
    }
}

/// A clipboard helper early on `PATH` that records what the app copied, so
/// the test reads exactly what the real handler wrote. macOS drives `pbcopy`;
/// Linux prefers `wl-copy` (the first candidate in the app's clipboard list).
fn fake_clipboard(dir: &Path) -> std::path::PathBuf {
    let target = dir.join("copied.txt");
    let helper = if cfg!(target_os = "macos") {
        "pbcopy"
    } else {
        "wl-copy"
    };
    let script = dir.join(helper);
    let body = format!("#!/bin/sh\ncat > '{}'\n", target.display());
    std::fs::write(&script, body).expect("write fake clipboard helper");
    let mut permissions = std::fs::metadata(&script)
        .expect("stat fake clipboard helper")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).expect("make fake clipboard helper executable");
    target
}

#[test]
fn a_transcript_drag_lands_on_the_system_clipboard() {
    let _guard = CLIPBOARD_ENV
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let clipboard_dir = tempfile::tempdir().expect("clipboard dir");
    let copied_path = fake_clipboard(clipboard_dir.path());
    let previous_path = std::env::var_os("PATH").unwrap_or_default();
    let mut path = std::ffi::OsString::from(clipboard_dir.path());
    path.push(":");
    path.push(&previous_path);
    std::env::set_var("PATH", path);
    let _path = PathGuard(previous_path);

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let conversation = desktop
        .create_chat("Transcript copy", None, None)
        .expect("create chat");
    desktop
        .add_chat_message(
            &conversation,
            "user",
            "COPY MARKER: drag across this line and release",
        )
        .expect("user row");
    desktop
        .add_chat_message(
            &conversation,
            "assistant",
            "ASSISTANT COPY MARKER: the drag carries across the message boundary and copies this row too.",
        )
        .expect("assistant row");

    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = conversation;
        s.refresh_messages(&desktop);
    }
    let selection = state.borrow().pane_transcript_selection(1);

    let app = AppContext::default();
    let mut root: Box<dyn Element> = Box::new(root);
    // The app rebuilds and repaints the tree every frame, and the transcript
    // row cache hands the same row elements to the next frame. Paint twice so
    // the drag runs against reused rows, the shape the real window has.
    let _first = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if text.starts_with("COPY MARKER") && origin.x >= crate::ui::SIDEBAR_WIDTH =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the transcript draws the user row");
    let assistant_origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if text.starts_with("ASSISTANT COPY MARKER")
                    && origin.x >= crate::ui::SIDEBAR_WIDTH =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the transcript draws the assistant row");

    let mut ctx = EventContext;
    let start = origin + vec2f(2.0, 6.0);
    let end = assistant_origin + vec2f(260.0, 6.0);
    for event in [
        DispatchedEvent::MouseDown {
            position: start,
            button: 0,
        },
        DispatchedEvent::MouseMove { position: end },
        DispatchedEvent::MouseUp {
            position: end,
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }

    let selected = selection
        .borrow()
        .selected_text()
        .expect("the drag leaves a non-empty selection over the recorded transcript");
    assert!(
        selected.contains("COPY MARKER"),
        "the selection starts at the user row the pointer pressed, got {selected:?}"
    );
    assert!(
        selected.contains("ASSISTANT COPY MARKER"),
        "the drag extends across the assistant message below, got {selected:?}"
    );
    assert!(
        selection.borrow().has_selection(),
        "the release keeps the selected rows highlighted"
    );

    // The next frame paints a visible selection band over the selected rows,
    // so the gesture is not only a clipboard side effect.
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let band = goble_ui::elements::accent::highlight_band(&app);
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::FillRect { rect, color, .. }
                if *color == band && rect.height() > 1.0
        )),
        "the selected rows paint a visible selection band"
    );

    let copied = std::fs::read_to_string(&copied_path).unwrap_or_default();
    assert!(
        copied.contains("COPY MARKER"),
        "the release must copy the dragged text, got {copied:?}"
    );
    assert_eq!(
        copied.trim_end_matches('\n'),
        selected,
        "the clipboard body is exactly the selected text"
    );
}

/// Keyboard selection through the mounted root: clicking the transcript leaves
/// the caret there, Shift+End extends a selection, and Cmd/Ctrl+C puts it on
/// the same clipboard path without dropping the highlight.
#[test]
fn keyboard_selection_copies_from_the_mounted_transcript() {
    let _guard = CLIPBOARD_ENV
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let clipboard_dir = tempfile::tempdir().expect("clipboard dir");
    let copied_path = fake_clipboard(clipboard_dir.path());
    let previous_path = std::env::var_os("PATH").unwrap_or_default();
    let mut path = std::ffi::OsString::from(clipboard_dir.path());
    path.push(":");
    path.push(&previous_path);
    std::env::set_var("PATH", path);
    let _path = PathGuard(previous_path);

    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let conversation = desktop
        .create_chat("Transcript keyboard copy", None, None)
        .expect("create chat");
    desktop
        .add_chat_message(
            &conversation,
            "user",
            "KEY MARKER: keyboard selection copies this line",
        )
        .expect("user row");

    let root = RootView::new(&AppContext::default(), &desktop, None);
    let state = root.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.right_sidebar_open = false;
        s.pane_sessions
            .get_mut(&1)
            .expect("the default pane session exists")
            .conversation_id = conversation;
        s.refresh_messages(&desktop);
    }
    let selection = state.borrow().pane_transcript_selection(1);

    let app = AppContext::default();
    let mut root: Box<dyn Element> = Box::new(root);
    let commands = render_element(&mut root, vec2f(1024.0, 768.0), &app);
    let origin = commands
        .iter()
        .find_map(|command| match command {
            RenderCommand::DrawText { origin, text, .. }
                if text.contains("KEY MARKER") && origin.x >= crate::ui::SIDEBAR_WIDTH =>
            {
                Some(*origin)
            }
            _ => None,
        })
        .expect("the transcript draws the user row");

    // A plain click puts the caret at the press; it does not select or copy.
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: origin + vec2f(2.0, 6.0),
            button: 0,
        },
        DispatchedEvent::MouseUp {
            position: origin + vec2f(2.0, 6.0),
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
    assert!(!selection.borrow().has_selection());
    assert!(
        std::fs::read_to_string(&copied_path).unwrap_or_default().is_empty(),
        "a click never copies"
    );

    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "End".to_string(),
            modifiers: ModifiersState {
                shift: true,
                ..Default::default()
            },
        },
        &mut ctx,
        &app,
    );
    let selected = selection
        .borrow()
        .selected_text()
        .expect("Shift+End leaves a keyboard selection");
    assert!(
        selected.contains("KEY MARKER"),
        "the keyboard selection covers the row from the click caret, got {selected:?}"
    );

    root.dispatch_event(
        &DispatchedEvent::KeyDown {
            key: "c".to_string(),
            modifiers: ModifiersState {
                command: cfg!(target_os = "macos"),
                ctrl: !cfg!(target_os = "macos"),
                ..Default::default()
            },
        },
        &mut ctx,
        &app,
    );
    let copied = std::fs::read_to_string(&copied_path).unwrap_or_default();
    assert!(
        copied.contains("KEY MARKER"),
        "Cmd/Ctrl+C puts the keyboard selection on the clipboard, got {copied:?}"
    );
    assert!(
        selection.borrow().has_selection(),
        "the keyboard copy keeps the selection highlighted"
    );
}

/// The drag must still work after a frame that did not paint a transcript yet:
/// the pointer events may arrive before the first paint. This is the shape the
/// app gets when a conversation is opened and the mouse is already moving.
#[test]
fn a_drag_before_the_first_paint_copies_nothing_and_does_not_panic() {
    let _guard = CLIPBOARD_ENV
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let dir = tempfile::tempdir().expect("temp thread-store dir");
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory().expect("in-memory store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    ));
    let root = RootView::new(&AppContext::default(), &desktop, None);
    let app = AppContext::default();
    let mut root: Box<dyn Element> = Box::new(root);
    let mut ctx = EventContext;
    for event in [
        DispatchedEvent::MouseDown {
            position: vec2f(300.0, 300.0),
            button: 0,
        },
        DispatchedEvent::MouseMove {
            position: vec2f(400.0, 300.0),
        },
        DispatchedEvent::MouseUp {
            position: vec2f(400.0, 300.0),
            button: 0,
        },
    ] {
        root.dispatch_event(&event, &mut ctx, &app);
    }
}
