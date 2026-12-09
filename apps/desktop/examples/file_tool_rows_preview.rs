//! Headless previews of the static file tool rows and the sticky command body:
//! an inspect row (file icon + basename, hover-only line-range chip), a modified
//! row (icon + basename + separate +A -D chip), the scrolled terminal body under
//! its sticky header, and the real side-panel file tab the row's click opens.
//! File rows never draw a chevron and never open an inline body.
//!
//! Usage: cargo run -p goble-app --example file_tool_rows_preview
//! Output: docs/design/previews/file-tool-rows-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::chat_content::{tool_fold_key, ToolCall, ToolDisplayMode};
use goble_ui::elements::{AppContext, Element};
use goble_ui::event::DispatchedEvent;
use goble_ui::geometry::Vector2F;
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;
use goble_ui::{vec2f, ChatFragment, ChatMessage, ChatRole};

fn window() -> Vector2F {
    vec2f(1600.0, 1000.0)
}

fn workspace() -> anyhow::Result<PathBuf> {
    let root = PathBuf::from("/tmp/goble-work/file-tool-rows-preview");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    std::fs::create_dir_all(root.join("src"))?;
    // Lines 12..48 of lib.rs are the inspected range the row's hover chip names.
    let lib: String = (12..=48)
        .map(|line| format!("pub fn pane_{line}() {{\n    let row = {line};\n}}\n"))
        .collect();
    std::fs::write(root.join("src/lib.rs"), lib)?;
    std::fs::write(
        root.join("src/panes.rs"),
        "pub fn layout() {\n    let panes = 2;\n}\n",
    )?;
    Ok(root)
}

fn call(id: &str, name: &str, arguments: &str, status: ToolCallStatus, result: &str) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: Some(result.to_string()),
        diff: None,
    }
}

fn file_calls(root: &Path) -> Vec<ToolCall> {
    let lib = root.join("src/lib.rs");
    let panes = root.join("src/panes.rs");
    let mut edit = call(
        "preview-edit",
        "edit_file",
        &format!(
            r#"{{"path":{},"old_text":"let panes = 2;","new_text":"let panes = 3;"}}"#,
            serde_json::to_string(&panes.to_string_lossy()).unwrap()
        ),
        ToolCallStatus::Finished,
        "edited src/panes.rs",
    );
    edit.diff = Some(
        "--- a/src/panes.rs\n+++ b/src/panes.rs\n@@ -1,3 +1,5 @@\n pub fn layout() {\n-    let panes = 2;\n+    let panes = 3;\n+    let visible = true;\n+    mark_visible();\n }\n"
            .to_string(),
    );
    vec![
        call(
            "preview-read",
            "read_file",
            &format!(
                r#"{{"path":{},"offset":12}}"#,
                serde_json::to_string(&lib.to_string_lossy()).unwrap()
            ),
            ToolCallStatus::Finished,
            &(12..=48)
                .map(|line| format!("pub fn pane_{line}() {{ let row = {line}; }}\n"))
                .collect::<String>(),
        ),
        edit,
    ]
}

fn command_calls() -> Vec<ToolCall> {
    let output: String = (1..=80)
        .map(|i| format!("test pane::row_{i:03} ... ok"))
        .collect::<Vec<_>>()
        .join("\n");
    vec![call(
        "preview-command",
        "run_command",
        r#"{"command":"cargo test -p goble-ui --lib"}"#,
        ToolCallStatus::Running,
        &format!("{output}\n\ntest result: ok. 1026 passed"),
    )]
}

fn messages(calls: Vec<ToolCall>) -> Vec<ChatMessage> {
    let name = calls
        .first()
        .map(|call| call.arguments.clone())
        .unwrap_or_default();
    let _ = name;
    let mut assistant = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text(
            "I inspected the pane rows and applied the layout edit.",
        )],
    );
    assistant.tool_calls = calls;
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Show the file tool rows and the command output.",
            )],
        ),
        assistant,
    ]
}

/// Seed the real app shell with the transcript, the open run and — for the
/// click scene — the side-panel file tab.
fn seeded_view(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    root: &Path,
    calls: Vec<ToolCall>,
    open_command: bool,
) -> (Box<dyn Element>, Rc<RefCell<UiState>>) {
    let view = RootView::new(app, desktop, None);
    let state = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.sidebar_visible = true;
        s.sidebar_width = 250.0;
        s.set_active_pane_path(root.to_string_lossy().to_string());
        let messages = messages(calls.clone());
        s.chat_messages = messages.clone();
        let pane = s.active_pane_id;
        s.pane_runtime.entry(pane).or_default().messages = messages;
        s.tool_fold.borrow_mut().clear();
        if !calls.is_empty() {
            // Open the run that owns the file rows.
            s.tool_fold.borrow_mut().insert(
                format!("verb-group:{}", tool_fold_key(&calls[0], 0)),
                ToolDisplayMode::Expanded,
            );
        }
        if open_command {
            let index = calls.len() - 1;
            s.tool_fold.borrow_mut().insert(
                tool_fold_key(&calls[index], index),
                ToolDisplayMode::Expanded,
            );
        }
        s.ensure_pane_controls();
    }
    (Box::new(view), state)
}

fn origin_of(commands: &[RenderCommand], label: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { origin, text, .. } if text == label && origin.x > 260.0 => {
            Some(*origin)
        }
        RenderCommand::DrawText { origin, text, .. }
            if text.starts_with(label) && origin.x > 260.0 =>
        {
            Some(*origin)
        }
        _ => None,
    })
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let root = workspace()?;
    let store_dir = tempfile::tempdir()?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store_dir.path())?,
    ));

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        // The inspect and modified rows: file icon + basename, no chevron. The
        // modified row carries its separate +3/-1 chip beside the name.
        let (mut rows, _) = seeded_view(&app, &desktop, &root, file_calls(&root), false);
        let rows_path = out_dir.join(format!("file-tool-rows-read-edit-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut rows,
            window().x,
            window().y,
            2.0,
            None,
            &rows_path,
        )?;
        println!("wrote {}", rows_path.display());

        // The same rows under the pointer: the inspect row reveals its
        // trailing #12-48 line-range chip without moving the row's layout.
        let (mut hover, _) = seeded_view(&app, &desktop, &root, file_calls(&root), false);
        let probe = raster::render_commands(&mut hover, window(), &app);
        let row_origin = origin_of(&probe, "Read file").expect("the read row is drawn");
        let hover_path = out_dir.join(format!("file-tool-rows-hover-{label}.png"));
        raster::render_element_to_png_at(
            &assets,
            &app,
            &mut hover,
            window().x,
            window().y,
            2.0,
            row_origin + vec2f(12.0, 6.0),
            None,
            &hover_path,
        )?;
        println!("wrote {}", hover_path.display());

        // The command body, scrolled to its middle under the sticky header.
        // `row_007` is visible both before the first scroll and after it (the
        // body scroll state is process-wide), so both theme passes locate it.
        let (mut command, _) = seeded_view(&app, &desktop, &root, command_calls(), true);
        let probe = raster::render_commands(&mut command, window(), &app);
        let line = origin_of(&probe, "test pane::row_007").expect("the output is drawn");
        let mut event_ctx = goble_ui::elements::EventContext::default();
        command.dispatch_event(
            &DispatchedEvent::MouseMove {
                position: line + vec2f(80.0, 4.0),
            },
            &mut event_ctx,
            &app,
        );
        command.dispatch_event(
            &DispatchedEvent::scroll(vec2f(0.0, -96.0)),
            &mut event_ctx,
            &app,
        );
        let command_path = out_dir.join(format!("file-tool-rows-terminal-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut command,
            window().x,
            window().y,
            2.0,
            None,
            &command_path,
        )?;
        println!("wrote {}", command_path.display());

        // The real click path: press the inspect row and release it, the same
        // gesture the app handles. `ChatAction::OpenFile` routes through the
        // pane's file opener and lands in the side panel's file tab.
        let (mut panel, state) = seeded_view(&app, &desktop, &root, file_calls(&root), false);
        let probe = raster::render_commands(&mut panel, window(), &app);
        let row = origin_of(&probe, "Read file").expect("the read row is drawn");
        let mut event_ctx = goble_ui::elements::EventContext::default();
        for event in [
            DispatchedEvent::MouseDown {
                position: row + vec2f(12.0, 8.0),
                button: 0,
            },
            DispatchedEvent::MouseUp {
                position: row + vec2f(12.0, 8.0),
                button: 0,
            },
        ] {
            panel.dispatch_event(&event, &mut event_ctx, &app);
        }
        let lib_path = root.join("src/lib.rs").to_string_lossy().to_string();
        let opened = state.borrow();
        assert!(
            opened
                .side_tabs
                .iter()
                .any(|tab| matches!(tab, goble_app::state::SideTabKind::FileTab)),
            "clicking the file row opens a real side-panel file tab"
        );
        assert_eq!(
            opened.side_file.as_deref(),
            Some(lib_path.as_str()),
            "the side tab shows the clicked file"
        );
        drop(opened);
        let panel_path = out_dir.join(format!("file-tool-rows-open-panel-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut panel,
            window().x,
            window().y,
            2.0,
            None,
            &panel_path,
        )?;
        println!("wrote {}", panel_path.display());
    }
    Ok(())
}
