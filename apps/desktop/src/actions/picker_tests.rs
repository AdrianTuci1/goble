//! Picker-flow tests: fake native choosers drive the real action wiring for
//! Add image / Add files (main and side-panel composers), workspace/project
//! folders, browser download directory and the Create Project modal.

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::platform::current::{
    set_test_picker, set_test_picker_with_availability, PickOutcome, PickRequest,
};
use goble_ui::platform::WindowControl;

use crate::media::MediaState;
use crate::state::{ToastKind, UiState, SIDE_AGENT_PANE_ID};
use crate::ui::settings::state::{SettingsAction, StatusKind};
use crate::ui::{NewProjectAction, NewProjectTarget, SideChatAction, UiActions};

fn desktop_state() -> (Arc<DesktopState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = DesktopState::new(
        Store::open_in_memory().expect("store"),
        ThreadStore::new(dir.path()).expect("thread store"),
    );
    (state, dir)
}

fn build(
    desktop: &Arc<DesktopState>,
) -> (Rc<RefCell<UiState>>, UiActions, Rc<RefCell<MediaState>>) {
    let state = Rc::new(RefCell::new(UiState::from_desktop(desktop)));
    let media = Rc::new(RefCell::new(MediaState::mock()));
    let actions = make_actions(
        Rc::clone(&state),
        Some(Arc::clone(desktop)),
        Rc::clone(&media),
        WindowControl::default(),
        Rc::new(RefCell::new(1.0)),
    );
    (state, actions, media)
}

/// The panel’s Add files row: a multi-select file chooser attaches every picked
/// path once, repeated picks of the same path collapse, and nothing is posted
/// into the transcript.
#[test]
fn add_files_attaches_every_picked_file_once_and_dedupes() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&requests);
    let _guard = set_test_picker(move |request| {
        seen.borrow_mut().push(request);
        assert_eq!(request, PickRequest::Files { multiple: true });
        PickOutcome::Picked(vec![
            "/tmp/goble-notes.md".to_string(),
            "/tmp/goble-spec.pdf".to_string(),
            "/tmp/goble-notes.md".to_string(),
        ])
    });

    (actions.on_attach.borrow_mut())();
    assert_eq!(
        *requests.borrow(),
        vec![PickRequest::Files { multiple: true }],
        "Add files asks for any file, multi-select"
    );
    assert_eq!(
        state.borrow().pane_attachments(pane),
        vec![
            "/tmp/goble-notes.md".to_string(),
            "/tmp/goble-spec.pdf".to_string()
        ],
        "every picked file is attached, duplicates collapse"
    );

    (actions.on_attach.borrow_mut())();
    assert_eq!(
        state.borrow().pane_attachments(pane),
        vec![
            "/tmp/goble-notes.md".to_string(),
            "/tmp/goble-spec.pdf".to_string()
        ],
        "picking the same files again adds no duplicate chip"
    );
    assert!(state.borrow().chat_messages.is_empty());
}

/// The panel’s Add image row: the chooser is image-filtered and multi-select,
/// only photo attachments reach the composer, and repeats dedupe.
#[test]
fn add_image_attaches_multiple_picked_photos_and_filters_non_images() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&requests);
    let _guard = set_test_picker(move |request| {
        seen.borrow_mut().push(request);
        assert_eq!(request, PickRequest::Images { multiple: true });
        PickOutcome::Picked(vec![
            "/tmp/goble-flower.png".to_string(),
            "/tmp/goble-notes.md".to_string(),
            "/tmp/goble-portrait.jpg".to_string(),
            "/tmp/goble-flower.png".to_string(),
        ])
    });

    (actions.on_image.borrow_mut())();
    assert_eq!(
        *requests.borrow(),
        vec![PickRequest::Images { multiple: true }],
        "Add image asks for the filtered multi-select chooser"
    );
    let attachments = state.borrow().pane_attachments(pane);
    assert_eq!(
        attachments,
        vec![
            "/tmp/goble-flower.png".to_string(),
            "/tmp/goble-portrait.jpg".to_string()
        ],
        "only photos attach, both photos kept, duplicate photo collapsed"
    );
    assert!(
        state
            .borrow()
            .pane_chat_snapshot()
            .get(&pane)
            .map(|snapshot| snapshot.composer_attachments == attachments)
            .unwrap_or(false),
        "the next frame's composer snapshot carries the picked photos"
    );

    (actions.on_image.borrow_mut())();
    assert_eq!(
        state.borrow().pane_attachments(pane),
        attachments,
        "picking the same photos again changes nothing"
    );
}

/// The side-panel composer has both gestures and routes them to its own side
/// pane, never the active main pane.
#[test]
fn side_composer_add_files_and_add_image_attach_to_the_side_pane() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let active = state.borrow().active_pane_id;
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&requests);
    let _guard = set_test_picker(move |request| {
        seen.borrow_mut().push(request);
        match request {
            PickRequest::Files { multiple: true } => {
                PickOutcome::Picked(vec!["/tmp/side-note.md".to_string()])
            }
            PickRequest::Images { multiple: true } => PickOutcome::Picked(vec![
                "/tmp/side-photo.png".to_string(),
                "/tmp/side-note.md".to_string(),
            ]),
            other => panic!("unexpected side picker request: {other:?}"),
        }
    });

    (actions.on_side_chat.borrow_mut())(SideChatAction::Attach);
    (actions.on_side_chat.borrow_mut())(SideChatAction::Image);
    assert_eq!(
        *requests.borrow(),
        vec![
            PickRequest::Files { multiple: true },
            PickRequest::Images { multiple: true }
        ]
    );
    assert_eq!(
        state.borrow().pane_attachments(SIDE_AGENT_PANE_ID),
        vec![
            "/tmp/side-note.md".to_string(),
            "/tmp/side-photo.png".to_string()
        ],
        "the side composer holds its chosen file and photo; non-image filtered"
    );
    assert!(
        state.borrow().pane_attachments(active).is_empty(),
        "the main pane's composer is untouched"
    );
}

/// Cancelling changes nothing and is not reported as a missing backend; a
/// machine with no picker reports honestly instead of doing nothing.
#[test]
fn cancelled_and_unavailable_pickers_are_distinct_and_honest() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);
    let pane = state.borrow().active_pane_id;

    {
        let _guard = set_test_picker(|_| PickOutcome::Cancelled);
        (actions.on_attach.borrow_mut())();
        (actions.on_image.borrow_mut())();
        (actions.on_add_workspace.borrow_mut())();
        assert!(state.borrow().pane_attachments(pane).is_empty());
        assert!(state.borrow().toast.is_none(), "cancel is silent");
        assert!(state.borrow().sidebar_workspaces.is_empty());
    }

    {
        let _guard = set_test_picker_with_availability(false, |_| {
            panic!("unavailable must not call the fake")
        });
        (actions.on_image.borrow_mut())();
        assert!(
            matches!(
                state.borrow().toast.as_ref().map(|toast| &toast.kind),
                Some(ToastKind::PickerUnavailable { what }) if what == "file"
            ),
            "Add image reports no file picker: {:?}",
            state.borrow().toast
        );
        state.borrow_mut().dismiss_toast();

        (actions.on_add_workspace.borrow_mut())();
        assert!(
            matches!(
                state.borrow().toast.as_ref().map(|toast| &toast.kind),
                Some(ToastKind::PickerUnavailable { what }) if what == "folder"
            ),
            "Add workspace reports no folder picker: {:?}",
            state.borrow().toast
        );
        assert!(state.borrow().sidebar_workspaces.is_empty());
    }
}

/// Folder-picker flows: add workspace, bind project, new project conversation
/// and the Create Project modal (local folder and remote upload) all use the
/// fake folder/file chooser on the UI thread and update real state.
#[test]
fn workspace_and_project_folder_flows_use_the_native_picker() {
    let (desktop, _dir) = desktop_state();
    let (state, actions, _media) = build(&desktop);

    let _guard = set_test_picker(|request| match request {
        PickRequest::Directory => PickOutcome::Picked(vec!["/tmp/goble-folder".to_string()]),
        PickRequest::Files { multiple: false } => {
            PickOutcome::Picked(vec!["/tmp/goble-upload/readme.txt".to_string()])
        }
        other => panic!("unexpected folder-flow request: {other:?}"),
    });

    (actions.on_add_workspace.borrow_mut())();
    assert!(
        state
            .borrow()
            .sidebar_workspaces
            .iter()
            .any(|workspace| workspace.path == "/tmp/goble-folder"),
        "Add workspace adopts the picked directory"
    );

    // Clear the add-workspace menu state and use the composer's bind gesture.
    (actions.on_bind_project.borrow_mut())();
    assert_eq!(
        state
            .borrow()
            .pane_sessions
            .get(&1)
            .map(|s| s.path.as_str()),
        Some("/tmp/goble-folder"),
        "Bind project sets the active pane's directory"
    );
    assert_eq!(state.borrow().composer_path, "/tmp/goble-folder");

    let spaces_before = state.borrow().spaces.len();
    (actions.on_new_project_conversation.borrow_mut())();
    assert_eq!(
        state.borrow().spaces.len(),
        spaces_before + 1,
        "New project conversation opens a new tab"
    );
    let active_pane = state.borrow().active_pane_id;
    assert_eq!(
        state
            .borrow()
            .pane_sessions
            .get(&active_pane)
            .map(|s| s.path.as_str()),
        Some("/tmp/goble-folder")
    );

    // Create Project modal → Projects target adds the picked folder as a
    // workspace and closes the modal.
    {
        let mut s = state.borrow_mut();
        s.open_new_project_dialog(NewProjectTarget::Projects);
    }
    let (modal_actions, _media) = (actions, _media);
    (modal_actions.on_new_project.borrow_mut())(NewProjectAction::AddPath);
    assert!(
        !state.borrow().new_project.open,
        "a completed pick closes the modal"
    );

    // Create Project modal → Remote Upload Files turns the picked file's parent
    // into the project folder.
    {
        let mut s = state.borrow_mut();
        s.open_new_project_dialog(NewProjectTarget::Projects);
    }
    (modal_actions.on_new_project.borrow_mut())(NewProjectAction::SelectResource(
        crate::ui::NewProjectResource::UploadFiles,
    ));
    assert!(
        state
            .borrow()
            .sidebar_workspaces
            .iter()
            .any(|workspace| workspace.path == "/tmp/goble-upload"),
        "Upload Files adopts the picked file's directory"
    );
    assert!(!state.borrow().new_project.open);
}

/// Settings → Browser download folder and Settings → Project Add Folder use the
/// fake directory chooser; cancel and unavailable leave the current value alone
/// with the honest status.
#[test]
fn browser_download_dir_and_project_folder_use_the_picker_with_honest_states() {
    let (desktop, _dir) = desktop_state();
    let state = Rc::new(RefCell::new(UiState::from_desktop(&desktop)));
    {
        let mut s = state.borrow_mut();
        s.add_workspace("/tmp/goble-project", Some(&desktop));
        s.settings.open_project = Some("/tmp/goble-project".to_string());
        s.settings
            .set_browser_download_dir("/tmp/original-downloads");
    }
    let settings_actions = crate::actions::settings_actions::make_settings_actions(
        Rc::clone(&state),
        Some(Arc::clone(&desktop)),
        Rc::new(RefCell::new(MediaState::mock())),
    );

    {
        let _guard = set_test_picker(|request| {
            assert_eq!(request, PickRequest::Directory);
            PickOutcome::Picked(vec!["/tmp/goble-downloads".to_string()])
        });
        (settings_actions.dispatch.borrow_mut())(SettingsAction::BrowserChangeDownloadDir);
        assert_eq!(
            state.borrow().settings.browser_download_dir,
            "/tmp/goble-downloads"
        );
        assert!(state
            .borrow()
            .settings
            .browser_download_status
            .as_ref()
            .is_some_and(|(kind, text)| {
                *kind == StatusKind::Success && text.contains("/tmp/goble-downloads")
            }));

        (settings_actions.dispatch.borrow_mut())(SettingsAction::ProjectAddFolder);
        assert!(
            state
                .borrow()
                .sidebar_workspaces
                .iter()
                .find(|workspace| workspace.path == "/tmp/goble-project")
                .is_some_and(|workspace| workspace
                    .project_folders()
                    .iter()
                    .any(|folder| folder == "/tmp/goble-downloads")),
            "Add Folder adds the picked directory to the open project"
        );
    }

    // Cancel leaves the configured download dir alone, with no warning.
    {
        let _guard = set_test_picker(|_| PickOutcome::Cancelled);
        (settings_actions.dispatch.borrow_mut())(SettingsAction::BrowserChangeDownloadDir);
        assert_eq!(
            state.borrow().settings.browser_download_dir,
            "/tmp/goble-downloads"
        );
        assert!(state
            .borrow()
            .settings
            .browser_download_status
            .as_ref()
            .is_some_and(|(kind, text)| *kind == StatusKind::Success));
    }

    // Headless/no backend reports the honest warning and changes nothing.
    {
        let _guard = set_test_picker_with_availability(false, |_| {
            panic!("unavailable must not call the fake")
        });
        (settings_actions.dispatch.borrow_mut())(SettingsAction::BrowserChangeDownloadDir);
        assert_eq!(
            state.borrow().settings.browser_download_dir,
            "/tmp/goble-downloads"
        );
        assert!(state
            .borrow()
            .settings
            .browser_download_status
            .as_ref()
            .is_some_and(|(kind, text)| {
                *kind == StatusKind::Warning && text.contains("No directory picker")
            }));

        (settings_actions.dispatch.borrow_mut())(SettingsAction::ProjectAddFolder);
        assert!(state
            .borrow()
            .settings
            .status
            .as_ref()
            .is_some_and(|(kind, text)| {
                *kind == StatusKind::Warning && text.contains("No folder picker")
            }));
    }
}
