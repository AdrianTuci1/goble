//! Headless preview of the chat transcript's DSH parity: plain nested tool rows
//! (no icons or glyphs), markdown headings/lists/code/links, and the closing
//! changed-files card with its Review action.
//!
//! Usage: cargo run -p goble-app --example chat_parity_preview
//! Output: /tmp/goble-work/out/chat-parity-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{
    tool_fold_key, Question, QuestionsCard, TerminalCommandCard, ToolCall, ToolDisplayMode,
    WorkStep, WorkThread,
};
use goble_ui::elements::{AppContext, Element};
use goble_ui::elements::{HoverChipLayer, SlashMenuItem, Stack};
use goble_ui::geometry::vec2f;
use goble_ui::render::RenderCommand;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

fn call(id: &str, name: &str, arguments: &str, result: &str, diff: Option<&str>) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status: ToolCallStatus::Finished,
        result: Some(result.to_string()),
        diff: diff.map(str::to_string),
        auto_approved_sensitive: false,
    }
}

fn messages(image: &Path) -> Vec<ChatMessage> {
    let read = call(
        "c1",
        "read_file",
        r#"{"path":"src/panes.rs"}"#,
        "fn build() {\n    let panes = build_panes(state);\n}\n",
        None,
    );
    let read2 = call(
        "c1b",
        "read_file",
        r#"{"path":"src/lane.rs"}"#,
        "fn lane() {}\n",
        None,
    );
    let edit = call(
        "c2",
        "edit_file",
        r#"{"path":"src/panes.rs"}"#,
        "ok",
        Some(
            "--- a/src/panes.rs\n+++ b/src/panes.rs\n@@ -40,6 +40,8 @@\n let panes = build_panes(state);\n for pane in panes {\n-    draw_old(pane);\n+    draw_new(pane);\n+    mark_visible(pane);\n }\n-old_footer();\n+new_footer();\n",
        ),
    );
    let mut extra = Vec::new();
    for index in 2..7 {
        extra.push(call(
            &format!("c{index}x"),
            "edit_file",
            &format!(
                r#"{{"path":"scratch/wheelmq/deploy/site/docs/file-{index}.md"}}"#
            ),
            "ok",
            Some(&format!(
                "--- a/scratch/wheelmq/deploy/site/docs/file-{index}.md\n+++ b/scratch/wheelmq/deploy/site/docs/file-{index}.md\n@@ -1 +1,2 @@\n-old\n+new\n+more\n"
            )),
        ));
    }
    let run = call(
        "c3",
        "run_command",
        r#"{"command":"cargo test -p goble-ui"}"#,
        "test result: ok. 926 passed; 0 failed",
        None,
    );
    let mut assistant = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "## What changed\n\nThe pane rows now follow DSH's nested text model:\n\n- **Tool calls** are plain rows, with no icon or glyph.\n- The diff closes the turn in a card, and `Review` opens it.\n\n```rust\nlet rows = plain_rows(&calls);\n```\n\nSee [the pane guide](https://example.com/panes) for the token map.",
    );
    // A real fixture PNG drawn through the transcript's image block: the
    // preview exercises the decode, aspect fit, rounded cut and caption.
    assistant.fragments.push(ChatFragment::image(
        "Pane geometry fixture",
        image.to_string_lossy().into_owned(),
    ));
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Make the panes DSH-like.")],
        ),
        assistant.with_tool_calls({
            let mut calls = vec![read, read2, edit, run];
            calls.extend(extra);
            calls
        }),
    ]
}

/// The questions card scene: the reference's "N questions" card with two
/// questions, each in bold over its muted description.
fn questions_message() -> Vec<ChatMessage> {
    let card = QuestionsCard::new(
        "preview-questions",
        vec![
            Question::new(
                "Unde vrei să rulăm simulatorul CARLA live pentru closed-loop?",
                "(Recommended) Direct pe Modal GPU (L4 / L40S) cu container headless carlasim/carla:0.9.15 Vulkan co-locat cu policy_best.pt",
            ),
            Question::new(
                "Ce strategie de closed-loop vrei să implementăm pornind de la Perception V2?",
                "(Recommended) Pipeline complet: CarlaLiveBackend + Eval live (baseline video) -> DAgger -> PPO RL cu penalizare KL",
            ),
        ],
    );
    vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::questions(card)],
    )]
}

/// The work-thread scene: the reference's "Worked for 10m › 4/8 steps" row and
/// its checklist, with done / active / pending marks.
fn work_thread_message() -> Vec<ChatMessage> {
    let thread = WorkThread::new(
        "preview-steps",
        "10m",
        vec![
            WorkStep::done("Implement CarlaClosedLoopEnv & backend"),
            WorkStep::done("Build closed-loop evaluator & DAgger"),
            WorkStep::done("Build KL-anchored PPO RL trainer"),
            WorkStep::done("Create Modal CARLA 0.9.16 runner"),
            WorkStep::active("Run local unit test suite"),
            WorkStep::pending("Run CARLA smoke test & baseline eval"),
            WorkStep::pending("Run DAgger + PPO RL & final eval"),
            WorkStep::pending("Push repo & deliver comparison report"),
        ],
    );
    vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::work_thread(thread)],
    )]
}

/// A terminal command card scene: the header is the command and the body its
/// output.
fn command_message() -> Vec<ChatMessage> {
    let card = TerminalCommandCard::new(
        "preview-command",
        "cargo test -p goble-ui --lib",
        "running 988 tests
..............................................................
test result: ok. 988 passed; 0 failed; 0 ignored

   Compiling goble-ui v0.1.0
    Finished `test` profile [unoptimized + debuginfo] target(s) in 1m 04s",
    );
    vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::terminal_command(card)],
    )]
}

/// A cluster scene: three reads, the middle one opened by the user, so the
/// preview shows the flat 1 px tool card, a member indented under its cluster
/// row and the disclosure arrows on the row text's centre.
fn tool_card_scene() -> (Vec<ChatMessage>, Vec<ToolCall>) {
    let mut calls = vec![
        call(
            "read-a",
            "read_file",
            r#"{"path":"src/panes.rs"}"#,
            "fn build() {\n    let panes = build_panes(state);\n}\n",
            None,
        ),
        call(
            "read-b",
            "read_file",
            r#"{"path":"src/lane.rs"}"#,
            "fn lane() {\n    draw_lane();\n}\n",
            None,
        ),
        call(
            "read-c",
            "read_file",
            r#"{"path":"src/geometry.rs"}"#,
            "pub fn lane_width() -> f32 { 748.0 }\n",
            None,
        ),
    ];
    calls[1].id = "read-b".to_string();
    let mut assistant = ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::text("Inspecting the change.")],
    );
    assistant.tool_calls = calls.clone();
    (
        vec![
            ChatMessage::new(
                ChatRole::User,
                vec![ChatFragment::text("Check the pane and lane geometry.")],
            ),
            assistant,
        ],
        calls,
    )
}

/// A table scene at the given width: `columns` headers and two rows.
fn table_message(header: &[&str], rows: &[&[&str]]) -> Vec<ChatMessage> {
    vec![ChatMessage::new(
        ChatRole::Assistant,
        vec![ChatFragment::table(
            header.iter().map(|cell| cell.to_string()).collect(),
            rows.iter()
                .map(|row| row.iter().map(|cell| cell.to_string()).collect())
                .collect(),
        )],
    )]
}

fn main() -> anyhow::Result<()> {
    let dir = PathBuf::from("/tmp/goble-work/out");
    std::fs::create_dir_all(&dir)?;
    // A deterministic fixture image, written next to the preview output and
    // rendered through the transcript like a workspace screenshot.
    let fixture = dir.join("chat-parity-fixture.png");
    let pixels = ::image::RgbaImage::from_fn(640, 320, |x, y| {
        ::image::Rgba([
            (32 + x / 5) as u8,
            (48 + y / 4) as u8,
            (96 + (x + y) / 8) as u8,
            255,
        ])
    });
    pixels.save(&fixture)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let calls = messages(&fixture).pop().unwrap().tool_calls;
        // Open the first run, so the preview shows the nested member rows and
        // their bodies; the group key is the first call's own fold key.
        let key = format!("verb-group:{}", tool_fold_key(&calls[0], 0));
        let key2 = format!("verb-group:{}", tool_fold_key(&calls[1], 1));
        let fold = HashMap::from([
            (key, ToolDisplayMode::Expanded),
            (key2, ToolDisplayMode::Expanded),
            (tool_fold_key(&calls[0], 0), ToolDisplayMode::Expanded),
            (tool_fold_key(&calls[1], 1), ToolDisplayMode::Expanded),
        ]);
        let mut view = ChatView::new()
            .without_composer()
            .with_messages(messages(&fixture))
            .with_tool_fold(Rc::new(RefCell::new(fold)))
            .with_tool_hover(Rc::new(RefCell::new(None)))
            .with_on_review_changes(|| {})
            .finish();
        let path = dir.join(format!("chat-parity-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut view, 920.0, 980.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let open = std::rc::Rc::new(std::cell::RefCell::new(true));
        let mut expanded = ChatView::new()
            .without_composer()
            .with_messages(messages(&fixture))
            .with_tool_fold(Rc::new(RefCell::new(HashMap::new())))
            .with_tool_hover(Rc::new(RefCell::new(None)))
            .with_changed_files_open(open)
            .with_on_review_changes(|| {})
            .finish();
        let path = dir.join(format!("chat-parity-card-open-{label}.png"));
        raster::render_element_to_png(
            &assets,
            &app,
            &mut expanded,
            920.0,
            1100.0,
            2.0,
            None,
            &path,
        )?;
        println!("wrote {}", path.display());

        // T: at a narrow card width only the path shrinks (leading ellipsis).
        let open = std::rc::Rc::new(std::cell::RefCell::new(true));
        let mut narrow = ChatView::new()
            .without_composer()
            .with_messages(messages(&fixture))
            .with_tool_fold(Rc::new(RefCell::new(HashMap::new())))
            .with_tool_hover(Rc::new(RefCell::new(None)))
            .with_changed_files_open(open)
            .with_on_review_changes(|| {})
            .finish();
        let path = dir.join(format!("chat-parity-card-narrow-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut narrow, 400.0, 1100.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        // N: the slash menu is an overlay above the composer; it must not
        // resize the transcript or the input.
        let items = vec![
            SlashMenuItem::new("review", "Review the working tree").with_icon("file"),
            SlashMenuItem::new("terminal", "Open a terminal").with_icon("terminal"),
            SlashMenuItem::new("clear", "Clear the transcript").with_icon("trash-02"),
        ];
        let slash = ChatView::new()
            .with_messages(vec![ChatMessage::new(
                ChatRole::Assistant,
                vec![ChatFragment::text("Type / to run a command.")],
            )])
            .with_composer_value("/")
            .with_composer_focused(true)
            .with_composer_slash_menu(
                items,
                std::rc::Rc::new(std::cell::RefCell::new(0)),
                std::rc::Rc::new(std::cell::RefCell::new(false)),
            )
            .with_on_review_changes(|| {})
            .finish();
        // The popover is queued on the window's last-painted layer; include
        // that layer so the preview shows what the app paints.
        let mut slash: Box<dyn Element> = Stack::new()
            .with_children(vec![slash, HoverChipLayer::new().finish()])
            .finish();
        let path = dir.join(format!("slash-menu-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut slash, 920.0, 760.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        // BY: the expandable cards, at the reference snippets' own scale.
        let mut card_view = |messages: Vec<ChatMessage>,
                             fold: HashMap<String, bool>,
                             width: f32,
                             height: f32,
                             scale: f32,
                             name: &str|
         -> anyhow::Result<()> {
            let mut view = ChatView::new()
                .without_composer()
                .with_messages(messages)
                .with_tool_fold(Rc::new(RefCell::new(HashMap::new())))
                .with_tool_hover(Rc::new(RefCell::new(None)))
                .with_card_fold(Rc::new(RefCell::new(fold)))
                .with_on_review_changes(|| {})
                .finish();
            let path = dir.join(format!("{name}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut view, width, height, scale, None, &path,
            )?;
            println!("wrote {}", path.display());
            Ok(())
        };
        // The reference snippets are 2× captures of a ~429 pt pane, so the
        // comparison previews render at that logical size and 2× scale: the
        // target and our card then share one pixel scale.
        card_view(
            questions_message(),
            HashMap::new(),
            474.0,
            300.0,
            2.0,
            "chat-questions",
        )?;
        card_view(
            work_thread_message(),
            HashMap::from([("preview-steps".to_string(), true)]),
            474.0,
            292.0,
            2.0,
            "chat-steps",
        )?;
        card_view(
            work_thread_message(),
            HashMap::new(),
            428.0,
            62.0,
            2.0,
            "chat-steps-collapsed",
        )?;
        card_view(
            command_message(),
            HashMap::from([("preview-command".to_string(), true)]),
            920.0,
            360.0,
            1.0,
            "chat-command",
        )?;
        card_view(
            command_message(),
            HashMap::new(),
            920.0,
            120.0,
            1.0,
            "chat-command-collapsed",
        )?;

        // The tool card: a cluster with its middle member opened. The shot
        // pins the flat 1 px card, the cluster indentation and the arrows; the
        // second shot puts the pointer on the member to show its card hover.
        let (tool_messages, tool_calls) = tool_card_scene();
        let tool_fold = HashMap::from([
            (
                format!("verb-group:{}", tool_fold_key(&tool_calls[0], 0)),
                ToolDisplayMode::Expanded,
            ),
            (
                tool_fold_key(&tool_calls[1], 1),
                ToolDisplayMode::Expanded,
            ),
        ]);
        let build_tool_card = |hover: Option<String>| -> Box<dyn Element> {
            ChatView::new()
                .without_composer()
                .with_messages(tool_messages.clone())
                .with_tool_fold(Rc::new(RefCell::new(tool_fold.clone())))
                .with_tool_hover(Rc::new(RefCell::new(hover)))
                .with_on_review_changes(|| {})
                .finish()
        };
        let mut flat = build_tool_card(None);
        let path = dir.join(format!("chat-tool-card-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut flat, 760.0, 470.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let mut probe = build_tool_card(None);
        let probe_commands = raster::render_commands(&mut probe, vec2f(760.0, 470.0), &app);
        let member_origin = probe_commands
            .iter()
            .find_map(|command| match command {
                RenderCommand::DrawText { text, origin, .. } if text == "Read src/lane.rs" => {
                    Some(*origin)
                }
                _ => None,
            })
            .expect("the opened member's row is drawn");
        let hover_key = tool_fold_key(&tool_calls[1], 1);
        let mut hovered = build_tool_card(Some(hover_key));
        let path = dir.join(format!("chat-tool-card-hover-{label}.png"));
        raster::render_element_to_png_at(
            &assets,
            &app,
            &mut hovered,
            760.0,
            470.0,
            2.0,
            member_origin + vec2f(24.0, 8.0),
            None,
            &path,
        )?;
        println!("wrote {}", path.display());

        // CJ: 3 columns fit; 4+ overflow; a narrow 3 also overflows.
        let fit_header = ["File", "Summary", "Notes"];
        let fit_rows = [
            &["src/main.rs", "entry point", "kept"][..],
            &["src/table.rs", "grid and widths", "changed"][..],
        ];
        card_view(
            table_message(&fit_header, &fit_rows),
            HashMap::new(),
            900.0,
            360.0,
            1.0,
            "chat-table-fit",
        )?;
        let wide_header = [
            "Deployment target environment",
            "Runtime container image",
            "Model artifact checkpoint",
            "Evaluation job name",
        ];
        let wide_rows = [
            &[
                "modal-l4-l40s-eu-west",
                "carlasim/carla:0.9.15-vulkan-headless",
                "policy_best_checkpoint_0042.pt",
                "closed-loop-baseline-video-eval",
            ][..],
            &[
                "modal-a100-us-east",
                "carlasim/carla:0.9.15-vulkan-server",
                "policy_next_checkpoint_0043.pt",
                "dagger-plus-ppo-final-eval",
            ][..],
        ];
        card_view(
            table_message(&wide_header, &wide_rows),
            HashMap::new(),
            700.0,
            360.0,
            1.0,
            "chat-table-wide",
        )?;
        let narrow_header = [
            "Deployment target environment",
            "Runtime container image",
            "Model artifact checkpoint",
        ];
        let narrow_rows = [
            &[
                "modal-l4-l40s-eu-west",
                "carlasim/carla:0.9.15-vulkan-headless",
                "policy_best_checkpoint_0042.pt",
            ][..],
            &[
                "modal-a100-us-east",
                "carlasim/carla:0.9.15-vulkan-server",
                "policy_next_checkpoint_0043.pt",
            ][..],
        ];
        card_view(
            table_message(&narrow_header, &narrow_rows),
            HashMap::new(),
            380.0,
            360.0,
            1.0,
            "chat-table-narrow",
        )?;
    }
    Ok(())
}
