//! Headless previews of the tool ACTION contract and its expanded detail:
//! a file row whose compact ACTION is verb-only with the path/content in the
//! detail, a very long detail clipped in the compact row, the per-tool action
//! mapping (verb-only file rows, short subjects elsewhere, no tool glyph), the
//! command header and output without section captions, and the three-level
//! compact chain staying one line.
//!
//! Usage: cargo run -p goble-app --example tool_action_preview
//! Output: docs/design/previews/tool-action-*-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::chat_content::{tool_fold_key, ToolCall, ToolDisplayMode};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::{vec2f, ChatFragment, ChatMessage, ChatRole};

fn window() -> goble_ui::geometry::Vector2F {
    vec2f(1600.0, 1000.0)
}

fn workspace() -> anyhow::Result<PathBuf> {
    let root = PathBuf::from("/tmp/goble-work/tool-action-preview");
    if root.exists() {
        std::fs::remove_dir_all(&root)?;
    }
    std::fs::create_dir_all(root.join("src"))?;
    let long_name = format!("{}.rs", "a".repeat(190));
    std::fs::write(
        root.join("src").join(&long_name),
        "pub fn panel_row() -> usize {\n    1\n}\n",
    )?;
    std::fs::write(
        root.join("src/panes.rs"),
        "pub fn layout() {\n    let panes = 2;\n}\n",
    )?;
    Ok(root)
}

fn call(
    id: &str,
    name: &str,
    arguments: serde_json::Value,
    status: ToolCallStatus,
    result: &str,
) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status,
        result: Some(result.to_string()),
        diff: None,
        auto_approved_sensitive: false,
    }
}

/// One file call whose compact ACTION is only `Read file`: the full path and
/// the content are drawn in the expanded detail underneath, never in the row.
fn file_hidden_calls(root: &Path) -> Vec<ToolCall> {
    vec![call(
        "preview-file-hidden",
        "read_file",
        serde_json::json!({ "path": root.join("src/panes.rs").to_string_lossy() }),
        ToolCallStatus::Finished,
        "pub fn layout() {\n    let panes = 2;\n}\n",
    )]
}

/// One reading of a file with a basename long enough to overflow the ACTION:
/// the compact row is still only `Read file`; the expanded detail states the
/// whole path and content.
fn long_action_calls(root: &Path) -> Vec<ToolCall> {
    let long_name = format!("{}.rs", "a".repeat(190));
    let path = root.join("src").join(&long_name);
    vec![call(
        "preview-long-read",
        "read_file",
        serde_json::json!({ "path": path.to_string_lossy() }),
        ToolCallStatus::Finished,
        "pub fn panel_row() -> usize {\n    1\n}\n",
    )]
}

/// One run with every common family, opened so each ACTION row is visible.
fn mapping_calls(root: &Path) -> Vec<ToolCall> {
    let panels = root.join("src/panes.rs");
    let mut edit = call(
        "preview-mapping-edit",
        "edit_file",
        serde_json::json!({
            "path": panels.to_string_lossy(),
            "old_text": "let panes = 2;",
            "new_text": "let panes = 3;"
        }),
        ToolCallStatus::Finished,
        "edited src/panes.rs",
    );
    edit.diff = Some(
        "--- a/src/panes.rs\n+++ b/src/panes.rs\n@@ -1,3 +1,3 @@\n pub fn layout() {\n-    let panes = 2;\n+    let panes = 3;\n }\n"
            .to_string(),
    );
    vec![
        call(
            "preview-mapping-read",
            "read_file",
            serde_json::json!({ "path": panels.to_string_lossy() }),
            ToolCallStatus::Finished,
            "pub fn layout() {\n    let panes = 2;\n}\n",
        ),
        edit,
        call(
            "preview-mapping-command",
            "run_command",
            serde_json::json!({ "command": "cargo test -p goble-ui --lib" }),
            ToolCallStatus::Finished,
            "test result: ok. 1026 passed",
        ),
        call(
            "preview-mapping-search",
            "grep",
            serde_json::json!({ "pattern": "TODO", "path": "crates" }),
            ToolCallStatus::Finished,
            "crates/goble-ui/src/lib.rs:1: TODO",
        ),
        call(
            "preview-mapping-fetch",
            "web_fetch",
            serde_json::json!({ "url": "https://example.com/chat/tool-row" }),
            ToolCallStatus::Finished,
            "Tool row contract\n\nThe action is one line.",
        ),
        call(
            "preview-mapping-list",
            "list_dir",
            serde_json::json!({ "path": "crates/goble-ui/src" }),
            ToolCallStatus::Finished,
            "elements\nviews\nlib.rs",
        ),
        call(
            "preview-mapping-ask",
            "ask_user",
            serde_json::json!({ "question": "Which environment?" }),
            ToolCallStatus::Finished,
            "staging",
        ),
    ]
}

/// A command's expanded detail: the one-line command header, stdout and stderr
/// in the output block directly beneath it, and the exit-code/status footer —
/// no `Command`/`Output`/`Stderr` captions.
fn detail_calls() -> Vec<ToolCall> {
    let result = serde_json::json!({
        "stdout": (1..=5)
            .map(|i| format!("test pane::row_{i:02} ... ok"))
            .collect::<Vec<_>>()
            .join("\n"),
        "stderr": "warning: unused variable `row`\nerror: one test failed",
        "exit_code": 1
    })
    .to_string();
    vec![call(
        "preview-detail-command",
        "run_command",
        serde_json::json!({
            "command": "cargo test -p goble-ui --lib -- --nocapture --test-threads=1 pane::rows"
        }),
        ToolCallStatus::Error,
        &result,
    )]
}

/// Three phases under one compact `Worked for` parent: L1, the three L2 groups
/// and no L3 rows, so the one-line rule is visible at every level.
fn chain_calls() -> Vec<ToolCall> {
    let mut edit = call(
        "preview-chain-edit",
        "edit_file",
        serde_json::json!({
            "path": "src/theme.rs",
            "old_text": "let dark = true;",
            "new_text": "let dark = false;"
        }),
        ToolCallStatus::Finished,
        "edited src/theme.rs",
    );
    edit.diff = Some(
        "--- a/src/theme.rs\n+++ b/src/theme.rs\n@@ -1,1 +1,1 @@\n-let dark = true;\n+let dark = false;\n"
            .to_string(),
    );
    vec![
        call(
            "preview-chain-read",
            "read_file",
            serde_json::json!({ "path": "src/panel.rs" }),
            ToolCallStatus::Finished,
            "pub fn panel() {}\n",
        ),
        call(
            "preview-chain-command",
            "run_command",
            serde_json::json!({ "command": "cargo test -p goble-ui --lib" }),
            ToolCallStatus::Finished,
            "test result: ok. 1026 passed",
        ),
        edit,
    ]
}

fn user(text: &str) -> ChatMessage {
    ChatMessage::new(ChatRole::User, vec![ChatFragment::text(text)])
}

fn assistant(calls: Vec<ToolCall>, prose: &str) -> ChatMessage {
    let mut message = ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text(prose)]);
    message.tool_calls = calls;
    message
}

/// Seed the real app transcript with `messages` and the app-owned fold map.
fn seeded_view(
    app: &AppContext,
    desktop: &Arc<DesktopState>,
    root: &Path,
    messages: Vec<ChatMessage>,
    folds: HashMap<String, ToolDisplayMode>,
) -> Box<dyn Element> {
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
        s.chat_messages = messages.clone().into();
        let pane = s.active_pane_id;
        s.pane_runtime.entry(pane).or_default().messages = messages.into();
        s.tool_fold.borrow_mut().clear();
        for (key, mode) in folds {
            s.tool_fold.borrow_mut().insert(key, mode);
        }
        s.ensure_pane_controls();
    }
    Box::new(view)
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

        // The file ACTION is verb-only: no filename, path or content in the
        // compact row. The expanded detail carries the full path and content.
        let calls = file_hidden_calls(&root);
        let fold_key = tool_fold_key(&calls[0], 0);
        let mut hidden = seeded_view(
            &app,
            &desktop,
            &root,
            vec![
                user("Show me the pane layout implementation."),
                assistant(calls.clone(), "The layout is one function; here it is."),
            ],
            HashMap::from([(fold_key, ToolDisplayMode::Expanded)]),
        );
        let hidden_path = out_dir.join(format!("tool-row-file-hidden-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut hidden,
            window().x,
            window().y,
            2.0,
            None,
            &hidden_path,
        )?;
        println!("wrote {}", hidden_path.display());

        // A long file path never enters the compact row: the ACTION stays
        // `Read file`, while the detail shows the whole path and content.
        let calls = long_action_calls(&root);
        let fold_key = tool_fold_key(&calls[0], 0);
        let mut long = seeded_view(
            &app,
            &desktop,
            &root,
            vec![
                user("Show me the panel row implementation."),
                assistant(calls.clone(), "The panel row is one function; here it is."),
            ],
            HashMap::from([(fold_key, ToolDisplayMode::Expanded)]),
        );
        let long_path = out_dir.join(format!("tool-action-long-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut long,
            window().x,
            window().y,
            2.0,
            None,
            &long_path,
        )?;
        println!("wrote {}", long_path.display());

        // 1417: one ACTION row per family, the run opened so every row shows.
        let calls = mapping_calls(&root);
        let run_key = format!("verb-group:{}", tool_fold_key(&calls[0], 0));
        let mut mapping = seeded_view(
            &app,
            &desktop,
            &root,
            vec![
                user("Map the tool families to their one-line actions."),
                assistant(
                    calls,
                    "File rows keep only the verb; other families keep a short subject.",
                ),
            ],
            HashMap::from([(run_key, ToolDisplayMode::Expanded)]),
        );
        let mapping_path = out_dir.join(format!("tool-action-mapping-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut mapping,
            window().x,
            window().y,
            2.0,
            None,
            &mapping_path,
        )?;
        println!("wrote {}", mapping_path.display());

        // 1418/1434: the expanded detail under a command ACTION: the command
        // header, its output directly beneath, and the status/exit footer.
        let calls = detail_calls();
        let detail_key = tool_fold_key(&calls[0], 0);
        let mut detail = seeded_view(
            &app,
            &desktop,
            &root,
            vec![
                user("Run the pane tests and show me what failed."),
                assistant(
                    calls,
                    "The run failed; the detail keeps the command, output and exit status.",
                ),
            ],
            HashMap::from([(detail_key, ToolDisplayMode::Expanded)]),
        );
        let detail_path = out_dir.join(format!("tool-action-detail-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut detail,
            window().x,
            window().y,
            2.0,
            None,
            &detail_path,
        )?;
        println!("wrote {}", detail_path.display());

        // 1419/1420: L1 Worked-for, three L2 phase groups, every line one row.
        let calls = chain_calls();
        let work_key = format!("work-run:{}", tool_fold_key(&calls[0], 0));
        let mut message = assistant(
            calls.clone(),
            "I explored the panel, ran the tests and edited the theme.",
        );
        message.work_summary = Some("Explored 1 file and ran 1 command.".to_string());
        message.work_started_at = Some("2026-01-01T00:00:00Z".to_string());
        message.work_finished_at = Some("2026-01-01T00:01:04Z".to_string());
        let mut chain = seeded_view(
            &app,
            &desktop,
            &root,
            vec![user("Check the panel and update the theme."), message],
            HashMap::from([(work_key, ToolDisplayMode::Expanded)]),
        );
        let chain_path = out_dir.join(format!("tool-action-chain-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut chain,
            window().x,
            window().y,
            2.0,
            None,
            &chain_path,
        )?;
        println!("wrote {}", chain_path.display());
    }
    Ok(())
}
