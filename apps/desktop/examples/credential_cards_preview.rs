//! Headless previews for the inline credential-request cards.
//!
//! Usage: cargo run -p goble-app --example credential_cards_preview
//! Output: docs/design/previews/chat-credential-cards-{dark,light}.png,
//!         chat-credential-cards-orange-{dark,light}.png and their
//!         chat-credential-cards-narrow-* variants. Each frame shows the
//!         compact GitHub card with a one-line subtitle, the GitHub card with a
//!         two-line subtitle (pill vertically centred, subtitle wrapping inside
//!         the content column at the title's left edge and never ellipsized),
//!         the multi-line environment secret (top-aligned pill, description in
//!         the same content column below the title/meta), and both muted
//!         `Added` states. The logo, content and action are three distinct
//!         columns on every card. The default names use the purple
//!         Appearance accent; the `-orange` pair proves the action fill follows
//!         the chosen `custom_accent` rather than a hardcoded blue.

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};

use goble_core::harness::ToolCallStatus;
use goble_ui::elements::chat_content::ToolCall;
use goble_ui::elements::{AppContext, Element};
use goble_ui::theme::Theme;
use goble_ui::ColorU;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ChatView};

fn request(id: &str, name: &str, arguments: &str, result: Option<&str>) -> ToolCall {
    ToolCall {
        id: id.to_string(),
        name: name.to_string(),
        arguments: arguments.to_string(),
        status: ToolCallStatus::Finished,
        result: result.map(str::to_string),
        diff: None,
        auto_approved_sensitive: false,
    }
}

fn assistant(text: &str, call: ToolCall) -> ChatMessage {
    ChatMessage::new(ChatRole::Assistant, vec![ChatFragment::text(text)])
        .with_tool_calls(vec![call])
}

fn messages(showing: &[ToolCall]) -> Vec<ChatMessage> {
    let mut rows = vec![ChatMessage::new(
        ChatRole::User,
        vec![ChatFragment::text(
            "Run the Modal training job and clone the GitHub repo before it starts.",
        )],
    )];
    let captions = [
        "The GitHub card with a short one-line subtitle.",
        "The GitHub card whose subtitle needs a second line.",
        "The training job needs its Modal token before it can upload the dataset.",
        "The OpenAI key is already in the environment.",
        "GitHub is connected for this workspace.",
    ];
    for (index, call) in showing.iter().enumerate() {
        rows.push(assistant(
            captions.get(index).copied().unwrap_or("Continue."),
            call.clone(),
        ));
    }
    rows
}

fn requested_cards() -> Vec<ToolCall> {
    vec![
        // One compact GitHub card with a one-line subtitle ...
        request(
            "github-one-line",
            "request_credential",
            r#"{"kind":"github","title":"GitHub","description":"Connect your GitHub account to continue."}"#,
            Some("A credential request card is now shown in the conversation."),
        ),
        // ... and one whose subtitle needs a second line. The pill is centred
        // against the title + subtitle block and the subtitle gets all the
        // width left of it; neither description is ellipsized.
        request(
            "github-two-line",
            "request_credential",
            r#"{"kind":"github","title":"GitHub","description":"Access and clone GitHub repositories in remote projects. Connect your account to continue."}"#,
            Some("A credential request card is now shown in the conversation."),
        ),
        // The secret card is multi-line and keeps its top-aligned action; the
        // description wraps inside the content column at the title's left edge.
        request(
            "env-requested",
            "request_credential",
            r#"{"kind":"environment_variable","title":"Modal Token ID","variable":"MODAL_TOKEN_ID","scope":"global","description":"Modal needs this token to run the training job on a GPU. Add it once so the agent can continue without putting the value in the chat."}"#,
            Some("A credential request card is now shown in the conversation."),
        ),
    ]
}

fn added_cards() -> Vec<ToolCall> {
    vec![
        request(
            "env-added",
            "request_credential",
            r#"{"kind":"environment_variable","title":"OpenAI API Key","variable":"OPENAI_API_KEY","scope":"global","description":"The agent uses this key for the summariser step in the cloud environment."}"#,
            Some(r#"{"added":true}"#),
        ),
        request(
            "github-added",
            "request_credential",
            r#"{"kind":"github","title":"GitHub","description":"Access and clone GitHub repositories in remote projects. Connect your account to continue."}"#,
            Some(r#"{"connected":true}"#),
        ),
    ]
}

fn main() -> anyhow::Result<()> {
    let out_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out_dir)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    // Two different Appearance accents, each in both themes: the purple pair
    // keeps the historical preview names, the orange pair is the second proof.
    for (accent_name, accent) in [
        ("", ColorU::hex(0x8b5cf6)),
        ("-orange", ColorU::hex(0xf97316)),
    ] {
        for (label, base) in [("dark", Theme::dark()), ("light", Theme::light())] {
            let app = AppContext {
                theme: base.with_overrides(None, None, Some(accent), None, None),
                ..AppContext::default()
            };

            let mut all = requested_cards();
            all.extend(added_cards());
            let mut wide = ChatView::new()
                .without_composer()
                .with_messages(messages(&all))
                .with_on_credential_action(|_| {})
                .finish();
            let path = out_dir.join(format!("chat-credential-cards{accent_name}-{label}.png"));
            raster::render_element_to_png(
                &assets, &app, &mut wide, 900.0, 980.0, 2.0, None, &path,
            )?;
            println!("wrote {}", path.display());

            let mut narrow = ChatView::new()
                .without_composer()
                .with_messages(messages(&all))
                .with_on_credential_action(|_| {})
                .finish();
            let path = out_dir.join(format!(
                "chat-credential-cards-narrow{accent_name}-{label}.png"
            ));
            raster::render_element_to_png(
                &assets,
                &app,
                &mut narrow,
                420.0,
                1160.0,
                2.0,
                None,
                &path,
            )?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
