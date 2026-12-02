//! Headless previews for the inline chip and the end-of-turn artifact card.
//!
//! Usage: cargo run -p goble-app --example chips_artifact_preview
//! Output: docs/design/previews/chat-inline-chips-{dark,light}.png and
//!         chat-artifact-{card,cards,none}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::{ChatArtifact, ToolCall};
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::ColorU;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

fn call(id: &str, name: &str, arguments: &str, diff: Option<&str>) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status: ToolCallStatus::Finished,
        result: Some("ok".to_string()),
        diff: diff.map(str::to_string),
    }
}

fn artifact(path: &str, title: &str, preview: &str) -> ChatArtifact {
    ChatArtifact::new(path, title, preview)
}

/// A paragraph of chips mixed with words, links and punctuation, in both an
/// assistant reply and a user bubble.
fn chip_messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Run `cargo test -p goble-ui` and open `src/main.rs:42`, please.",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "Inline chips sit on the text line: `cargo test -p goble-ui`, `src/main.rs:42`, \
             and `ARTIFACT.md` are chips, while [the guide](https://example.com) stays a link. \
             Punctuation (`;`, `,`, `!`) keeps its place.\n\nA command tag like `--release` and \
             a file tag like `crates/goble-ui/src/lib.rs` use the same accent ink.",
        ),
    ]
}

/// One completed turn with a document write and a code edit: one artifact above
/// the changed-files card, and the same turn without the artifact card.
fn artifact_turn(artifacts: Vec<ChatArtifact>) -> Vec<ChatMessage> {
    let write = call(
        "w1",
        "write_file",
        r#"{"path":"/workspace/.goble/release-notes.md"}"#,
        Some(
            "--- /dev/null\n+++ b/.goble/release-notes.md\n@@ -0,0 +1,4 @@\n+# Release notes\n+\n+The release adds inline chip alignment.\n+It closes each turn with its artifact.\n",
        ),
    );
    let edit = call(
        "e1",
        "edit_file",
        r#"{"path":"src/chip.rs"}"#,
        Some(
            "--- a/src/chip.rs\n+++ b/src/chip.rs\n@@ -1,2 +1,3 @@\n-old\n+new\n+line\n unchanged\n",
        ),
    );
    let assistant = ChatMessage::from_markdown(
        ChatRole::Assistant,
        "The chip alignment and the end-of-turn artifact card are in.\n\n\
         The artifact card names the document and shows its opening text; the \
         changed-files card follows it.",
    )
    .with_tool_calls(vec![write, edit])
    .with_artifacts(artifacts);
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text("Ship the release notes.")],
        ),
        assistant,
    ]
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for (label, base, accent) in [
        ("dark", Theme::dark(), ColorU::hex(0x6c8cff)),
        ("light", Theme::light(), ColorU::hex(0x3a62d8)),
    ] {
        // A blue accent override makes the chip's low-saturation tint visible;
        // the app's accent is whatever the Appearance page writes.
        let theme = base.with_overrides(None, None, Some(accent), None, None);
        let app = AppContext {
            theme,
            ..AppContext::default()
        };

        let mut chips = ChatView::new()
            .without_composer()
            .with_messages(chip_messages())
            .finish();
        let path = out_dir.join(format!("chat-inline-chips-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut chips, 780.0, 340.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let one = vec![artifact(
            "/workspace/.goble/release-notes.md",
            "Release notes",
            "This release aligns inline chips on the text line and closes a turn with \
             the document it created. The card shows the opening text, then the \
             changed files that follow it.",
        )];
        let mut card = ChatView::new()
            .without_composer()
            .with_messages(artifact_turn(one))
            .with_on_review_changes(|| {})
            .with_on_open_artifact(|_| {})
            .finish();
        let path = out_dir.join(format!("chat-artifact-card-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut card, 780.0, 620.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let many = vec![
            artifact(
                "/workspace/.goble/release-notes.md",
                "Release notes",
                "This release aligns inline chips on the text line and closes a turn with \
                 the document it created.",
            ),
            artifact(
                "/workspace/.goble/migration.md",
                "Migration checklist",
                "Move the old notes into .goble, then let the artifact card find them \
                 from the turn's own write calls.",
            ),
        ];
        let mut cards = ChatView::new()
            .without_composer()
            .with_messages(artifact_turn(many))
            .with_on_review_changes(|| {})
            .with_on_open_artifact(|_| {})
            .finish();
        let path = out_dir.join(format!("chat-artifact-cards-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut cards, 780.0, 760.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());

        let mut none = ChatView::new()
            .without_composer()
            .with_messages(artifact_turn(Vec::new()))
            .with_on_review_changes(|| {})
            .with_on_open_artifact(|_| {})
            .finish();
        let path = out_dir.join(format!("chat-artifact-none-{label}.png"));
        raster::render_element_to_png(&assets, &app, &mut none, 780.0, 500.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
