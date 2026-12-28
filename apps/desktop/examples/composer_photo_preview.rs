//! Headless dark/light previews for composer photo attachments and transcript
//! photo frames above a user message, plus the enlarged transcript preview.
//!
//! The frames are the real `RootView` with real temporary PNG files: the
//! composer thumbnails decode through `goble-ui`'s shared worker/LRU, the
//! transcript rows are seeded through the store and re-read with
//! `refresh_messages` (the same path a history reload takes), and the preview
//! overlay is the real modal `photo_lightbox` element.
//!
//! Usage: cargo run -p goble-app --example composer_photo_preview
//! Output: docs/design/previews/composer-photo-*.png and transcript-photo-*.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState, SIDE_AGENT_PANE_ID};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::{rectf, RectF, Vector2F};
use goble_ui::platform::text_atlas::measure_text_family;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::vec2f;

const SCALE: f32 = 2.0;
/// Close-up previews crop to the mention's prose line(s) and render at a
/// higher scale than the full-window captures, so spacing and alignment are
/// legible.
const MENTION_CLOSEUP_SCALE: f32 = 4.0;

const CONFIG: &str = r#"[app]
friendly_name = "Ada"
telemetry = true

[theme]
dark = true
preset = "goble-night"

[models]
default = "deepseek"

[model.deepseek]
model = "deepseek-flash"
name = "DeepSeek V4 Flash"
api_key = "sk-preview"
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    ComposerNone,
    ComposerSingle,
    ComposerMultiple,
    ComposerNarrow,
    ComposerSidePanel,
    ComposerFloatingPanel,
    ComposerFileTags,
    ComposerFileTagsNarrow,
    TranscriptSingle,
    TranscriptMultiple,
    TranscriptNoText,
    TranscriptHistory,
    TranscriptPreview,
    TranscriptPreviewNarrow,
    TranscriptPreviewSidePanel,
    TranscriptFirstGapText,
    TranscriptFirstGapPhoto,
    TranscriptFirstGapSidePanel,
    TranscriptFileTags,
    AssistantMentionRest,
    AssistantMentionHover,
    UserFileTagRest,
    UserFileTagHover,
    AssistantMentionsMultiple,
    AssistantMentionsSidePanel,
    AgentPhotoMentionSidePanel,
    UserPhotoAttachmentOverlay,
}

impl Scene {
    fn name(self) -> &'static str {
        match self {
            Self::ComposerNone => "composer-photo-none",
            Self::ComposerSingle => "composer-photo-single",
            Self::ComposerMultiple => "composer-photo-multiple",
            Self::ComposerNarrow => "composer-photo-narrow",
            Self::ComposerSidePanel => "composer-photo-sidepanel",
            Self::ComposerFloatingPanel => "composer-photo-floating-panel",
            Self::ComposerFileTags => "composer-file-tags",
            Self::ComposerFileTagsNarrow => "composer-file-tags-narrow",
            Self::TranscriptSingle => "transcript-photo-single",
            Self::TranscriptMultiple => "transcript-photo-multiple",
            Self::TranscriptNoText => "transcript-photo-no-text",
            Self::TranscriptHistory => "transcript-photo-history",
            Self::TranscriptPreview => "transcript-photo-preview",
            Self::TranscriptPreviewNarrow => "transcript-photo-preview-narrow",
            Self::TranscriptPreviewSidePanel => "transcript-photo-preview-sidepanel",
            Self::TranscriptFirstGapText => "transcript-first-gap-text",
            Self::TranscriptFirstGapPhoto => "transcript-first-gap-photo",
            Self::TranscriptFirstGapSidePanel => "transcript-first-gap-side-panel",
            Self::TranscriptFileTags => "transcript-file-tags",
            Self::AssistantMentionRest => "assistant-file-mention-rest",
            Self::AssistantMentionHover => "assistant-file-mention-hover",
            Self::UserFileTagRest => "user-file-tag-rest",
            Self::UserFileTagHover => "user-file-tag-hover",
            Self::AssistantMentionsMultiple => "assistant-file-mentions-multiple",
            Self::AssistantMentionsSidePanel => "assistant-file-mentions-side-panel",
            Self::AgentPhotoMentionSidePanel => "agent-photo-mention-sidepanel",
            Self::UserPhotoAttachmentOverlay => "user-photo-attachment-overlay",
        }
    }

    fn size(self) -> Vector2F {
        match self {
            Self::ComposerNarrow
            | Self::ComposerFileTagsNarrow
            | Self::TranscriptPreviewNarrow => vec2f(480.0, 820.0),
            Self::TranscriptSingle
            | Self::TranscriptMultiple
            | Self::TranscriptNoText
            | Self::TranscriptHistory
            | Self::TranscriptPreview
            | Self::TranscriptPreviewSidePanel
            | Self::TranscriptFirstGapText
            | Self::TranscriptFirstGapPhoto
            | Self::TranscriptFirstGapSidePanel
            | Self::TranscriptFileTags
            | Self::AssistantMentionRest
            | Self::AssistantMentionHover
            | Self::UserFileTagRest
            | Self::UserFileTagHover
            | Self::AssistantMentionsMultiple
            | Self::AssistantMentionsSidePanel
            | Self::AgentPhotoMentionSidePanel
            | Self::UserPhotoAttachmentOverlay => vec2f(1280.0, 860.0),
            _ => vec2f(1440.0, 900.0),
        }
    }
}

struct Photos {
    flower: PathBuf,
    tall: PathBuf,
    wide: PathBuf,
    notes: PathBuf,
    code: PathBuf,
    pdf: PathBuf,
    archive: PathBuf,
    long_notes: PathBuf,
}

fn write_workspace() -> anyhow::Result<(tempfile::TempDir, Photos)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("workspace");
    std::fs::create_dir_all(&root)?;
    let flower = root.join("flower.png");
    let tall = root.join("portrait.png");
    let wide = root.join("panorama.png");
    let notes = root.join("notes.md");
    std::fs::write(&notes, "# Preview notes\n\nA real non-image attachment.\n")?;
    let code = root.join("main.rs");
    std::fs::write(&code, "fn main() {\n    println!(\"preview\");\n}\n")?;
    let pdf = root.join("report.pdf");
    std::fs::write(&pdf, "%PDF-1.4\n% preview fixture\n")?;
    let archive = root.join("bundle.zip");
    std::fs::write(&archive, b"PK\x03\x04preview")?;
    let long_notes = root.join("architecture_decision_record_for_the_photo_preview_overlay.md");
    std::fs::write(&long_notes, "# Long name\n")?;

    let mut flower_pixels = ::image::RgbaImage::new(640, 640);
    for (x, y, pixel) in flower_pixels.enumerate_pixels_mut() {
        let cx = x as f32 - 320.0;
        let cy = y as f32 - 320.0;
        let radius = (cx * cx + cy * cy).sqrt();
        let petal = (radius / 28.0).sin().abs();
        let hue = (cx.atan2(cy) / std::f32::consts::TAU + 0.5) * 255.0;
        let r = (120.0 + petal * 110.0 + hue * 0.18) as u8;
        let g = (70.0 + (1.0 - petal) * 130.0) as u8;
        let b = (190.0 - hue * 0.45 + petal * 40.0).clamp(0.0, 255.0) as u8;
        *pixel = ::image::Rgba([r, g, b, 255]);
    }
    flower_pixels.save(&flower)?;

    let mut portrait = ::image::RgbaImage::new(360, 600);
    for (x, y, pixel) in portrait.enumerate_pixels_mut() {
        let r = (30 + x * 170 / 359) as u8;
        let g = (40 + y * 150 / 599) as u8;
        let b = (190 - y * 90 / 599) as u8;
        *pixel = ::image::Rgba([r, g, b, 255]);
    }
    portrait.save(&tall)?;

    let mut panorama = ::image::RgbaImage::new(840, 360);
    for (x, y, pixel) in panorama.enumerate_pixels_mut() {
        let r = (40 + x * 170 / 839) as u8;
        let g = (120 + y * 80 / 359) as u8;
        let b = (70 + (x + y) * 100 / 1198) as u8;
        *pixel = ::image::Rgba([r, g, b, 255]);
    }
    panorama.save(&wide)?;

    Ok((
        dir,
        Photos {
            flower,
            tall,
            wide,
            notes,
            code,
            pdf,
            archive,
            long_notes,
        },
    ))
}

fn paint_frame(
    app: &AppContext,
    root: &mut Box<dyn Element>,
    size: Vector2F,
) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(Renderer::new());
    root.paint(vec2f(0.0, 0.0), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn prepare(
    root: &mut Box<dyn Element>,
    app_context: &Rc<RefCell<AppContext>>,
    size: Vector2F,
) -> AppContext {
    let snapshot = app_context.borrow().clone();
    let _ = paint_frame(&snapshot, root, size);
    let _ = app_context
        .borrow()
        .wait_for_image_decodes(Duration::from_secs(15));
    app_context.borrow().clone()
}

fn attachment_block(paths: &[&Path]) -> String {
    let mut block = String::from("Attached files:\n");
    for path in paths {
        let length = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        block.push_str(&format!(
            "- {} (binary file, {} B)\n",
            path.to_string_lossy(),
            length
        ));
    }
    block
}

/// A tight close-up around the inline mention line(s) painted with `sources`
/// inside `pane_x` (window coordinates). The crop includes the whole prose
/// line(s) carrying those mentions, so a preview shows the normal word spacing,
/// text/icon alignment and the compact hover chip in context. File mentions
/// never show a path tooltip, so no extra room is reserved above them.
fn mention_closeup_crop(
    commands: &[RenderCommand],
    sources: &[&str],
    pane_x: (f32, f32),
    window: Vector2F,
) -> Option<RectF> {
    let icons: Vec<RectF> = commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::DrawImage { source, rect, .. }
                if sources.iter().any(|wanted| wanted == source)
                    && rect.center().x >= pane_x.0
                    && rect.center().x <= pane_x.1
                    && rect.center().y > 60.0 =>
            {
                Some(*rect)
            }
            _ => None,
        })
        .collect();
    let (Some(min_icon_y), Some(max_icon_y)) = (
        icons.iter().map(|rect| rect.min_y()).reduce(f32::min),
        icons.iter().map(|rect| rect.max_y()).reduce(f32::max),
    ) else {
        return None;
    };
    let top = (min_icon_y - 17.0).max(0.0);
    let bottom = (max_icon_y + 13.0).min(window.y);
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    for rect in &icons {
        min_x = min_x.min(rect.min_x());
        max_x = max_x.max(rect.max_x());
    }
    for command in commands {
        if let RenderCommand::DrawText {
            origin,
            text,
            font_size,
            line_height,
            max_width,
            font_weight,
            font_family,
            font_italic,
            ..
        } = command
        {
            if origin.x < pane_x.0 - 20.0
                || origin.x > pane_x.1
                || origin.y < top - 2.0
                || origin.y > bottom
            {
                continue;
            }
            let measured = measure_text_family(
                text,
                *font_size,
                *line_height,
                *max_width,
                *font_weight,
                *font_family,
                *font_italic,
            );
            min_x = min_x.min(origin.x);
            max_x = max_x.max(origin.x + measured.x.min(*max_width));
        }
    }
    if !min_x.is_finite() || !max_x.is_finite() {
        return None;
    }
    let pad_x = 18.0;
    let left = (min_x - pad_x).max(0.0).min(window.x);
    let right = (max_x + pad_x).min(window.x).max(left + 1.0);
    Some(rectf(left, top, right - left, (bottom - top).max(1.0)))
}

fn file_icon_center(commands: &[RenderCommand], source: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawImage {
            source: found,
            rect,
            ..
        } if found == source => {
            let center = rect.center();
            Some(vec2f(center.x, center.y))
        }
        _ => None,
    })
}

fn render_scene(
    assets: &raster::PreviewAssets,
    preview_dir: &Path,
    workspace: &Path,
    photos: &Photos,
    scene: Scene,
    dark: bool,
) -> anyhow::Result<()> {
    let store_dir = tempfile::tempdir()?;
    let config = store_dir.path().join("preview.toml");
    std::fs::write(&config, CONFIG)?;
    let desktop = Arc::new(DesktopState::new(
        Store::open_in_memory()?,
        ThreadStore::new(store_dir.path())?,
    ));
    desktop.set_config_path(config);

    let app_context = Rc::new(RefCell::new(AppContext::default()));
    let view = RootView::new(&app_context.borrow(), &desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state: Rc<RefCell<UiState>> = view.state_rc();
    let flower = photos.flower.to_string_lossy().to_string();
    let tall = photos.tall.to_string_lossy().to_string();
    let wide = photos.wide.to_string_lossy().to_string();
    let notes = photos.notes.to_string_lossy().to_string();
    let code = photos.code.to_string_lossy().to_string();
    let pdf = photos.pdf.to_string_lossy().to_string();
    let archive = photos.archive.to_string_lossy().to_string();
    let long_notes = photos.long_notes.to_string_lossy().to_string();

    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.crons_open = false;
        s.sidebar_visible = false;
        s.right_sidebar_open = false;
        s.settings_dark_mode = dark;
        s.theme_preset = Some(if dark { "goble-night" } else { "goble-day" }.to_string());
        s.set_active_pane_path(workspace.to_string_lossy().to_string());
        s.ensure_pane_controls();
        let pane = s.active_pane_id;

        match scene {
            Scene::ComposerNone => {
                s.composer_focused = true;
            }
            Scene::ComposerSingle => {
                s.composer_focused = true;
                s.attach_pane_file(pane, flower.clone());
            }
            Scene::ComposerMultiple => {
                s.composer_focused = true;
                s.attach_pane_file(pane, flower.clone());
                s.attach_pane_file(pane, notes.clone());
                s.attach_pane_file(pane, tall.clone());
                s.attach_pane_file(pane, wide.clone());
            }
            Scene::ComposerFileTags => {
                s.composer_focused = true;
                s.attach_pane_file(pane, notes.clone());
                s.attach_pane_file(pane, code.clone());
                s.attach_pane_file(pane, pdf.clone());
                s.attach_pane_file(pane, archive.clone());
            }
            Scene::ComposerFileTagsNarrow => {
                s.composer_focused = true;
                s.attach_pane_file(pane, notes.clone());
                s.attach_pane_file(pane, code.clone());
                s.attach_pane_file(pane, pdf.clone());
                s.attach_pane_file(pane, archive.clone());
                s.attach_pane_file(pane, long_notes.clone());
            }
            Scene::ComposerNarrow => {
                s.composer_focused = true;
                s.attach_pane_file(pane, flower.clone());
                s.attach_pane_file(pane, tall.clone());
                s.attach_pane_file(pane, wide.clone());
                s.attach_pane_file(pane, notes.clone());
            }
            Scene::ComposerSidePanel => {
                s.right_sidebar_open = true;
                s.side_panel_maximized = false;
                s.side_split_ratio = 0.42;
                s.side_tabs = vec![SideTabKind::Agent];
                s.active_side_tab = 0;
                s.side_composer_focused = true;
                s.composer_focused = false;
                s.attach_pane_file(SIDE_AGENT_PANE_ID, flower.clone());
                s.attach_pane_file(SIDE_AGENT_PANE_ID, notes.clone());
                s.attach_pane_file(SIDE_AGENT_PANE_ID, code.clone());
                s.attach_pane_file(SIDE_AGENT_PANE_ID, tall.clone());
            }
            Scene::ComposerFloatingPanel => {
                s.right_sidebar_open = true;
                s.side_panel_maximized = true;
                s.side_tabs = vec![SideTabKind::Overview];
                s.active_side_tab = 0;
                s.side_composer_focused = true;
                s.composer_focused = false;
                s.attach_pane_file(SIDE_AGENT_PANE_ID, flower.clone());
                s.attach_pane_file(SIDE_AGENT_PANE_ID, wide.clone());
            }
            Scene::TranscriptSingle
            | Scene::TranscriptMultiple
            | Scene::TranscriptNoText
            | Scene::TranscriptHistory
            | Scene::TranscriptPreview
            | Scene::TranscriptPreviewNarrow
            | Scene::TranscriptPreviewSidePanel
            | Scene::TranscriptFirstGapText
            | Scene::TranscriptFirstGapPhoto
            | Scene::TranscriptFirstGapSidePanel
            | Scene::TranscriptFileTags
            | Scene::AssistantMentionRest
            | Scene::AssistantMentionHover
            | Scene::UserFileTagRest
            | Scene::UserFileTagHover
            | Scene::AssistantMentionsMultiple
            | Scene::AssistantMentionsSidePanel
            | Scene::AgentPhotoMentionSidePanel
            | Scene::UserPhotoAttachmentOverlay => {
                s.composer_focused = false;
                let chat = desktop.create_chat("Photo attachments", None, None)?;
                let now = chrono::Utc::now().to_rfc3339();
                let store = desktop.store_clone();
                let insert_user = |id: &str, content: &str| -> anyhow::Result<()> {
                    store.insert_chat_message(id, &chat, "user", content, None, &now)?;
                    Ok(())
                };
                match scene {
                    Scene::TranscriptSingle => {
                        let mut content = String::from("Look at the screenshot from the run.");
                        content.push_str("\n\n");
                        content.push_str(&attachment_block(&[Path::new(&flower)]));
                        insert_user("user-single", &content)?;
                        store.insert_chat_message(
                            "assistant-single",
                            &chat,
                            "assistant",
                            "The screenshot is rendered above your message bubble, with the composer cleared after sending.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::TranscriptMultiple => {
                        let mut content = String::from("Compare these two photos.");
                        content.push_str("\n\n");
                        content
                            .push_str(&attachment_block(&[Path::new(&flower), Path::new(&wide)]));
                        insert_user("user-multiple", &content)?;
                        store.insert_chat_message(
                            "assistant-multiple",
                            &chat,
                            "assistant",
                            "Both photos sit above the text bubble in order; they wrap when the lane narrows.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::TranscriptNoText => {
                        let mut content =
                            String::from("The user submitted these files with no message:\n");
                        content.push_str(
                            &attachment_block(&[Path::new(&flower), Path::new(&wide)])
                                .trim_start_matches("Attached files:\n"),
                        );
                        insert_user("user-no-text", &content)?;
                        store.insert_chat_message(
                            "assistant-no-text",
                            &chat,
                            "assistant",
                            "An attachment-only message has no empty text bubble.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::TranscriptHistory => {
                        let mut content = String::from(
                            "Reloaded from stored history: a photo and a non-image note.",
                        );
                        content.push_str("\n\n");
                        content
                            .push_str(&attachment_block(&[Path::new(&flower), Path::new(&notes)]));
                        insert_user("user-history", &content)?;
                        store.insert_chat_message(
                            "assistant-history",
                            &chat,
                            "assistant",
                            "The photo path is parsed out of the stored `Attached files:` block, while the note is now a file tag with its real icon and basename only.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::TranscriptPreview
                    | Scene::TranscriptPreviewNarrow
                    | Scene::TranscriptPreviewSidePanel => {
                        let mut content = String::from("Open the photo to preview it larger.");
                        content.push_str("\n\n");
                        content.push_str(&attachment_block(&[Path::new(&flower)]));
                        insert_user("user-preview", &content)?;
                        store.insert_chat_message(
                            "assistant-preview",
                            &chat,
                            "assistant",
                            "Clicking the photo opens the enlarged preview; Escape, the backdrop and the visible X close it, and the dimmed backdrop covers the whole window including the topbar.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::TranscriptFileTags => {
                        let mut content = String::from("These files ride the turn as file tags, never raw paths.");
                        content.push_str("\n\n");
                        content.push_str(&attachment_block(&[
                            Path::new(&notes),
                            Path::new(&code),
                            Path::new(&pdf),
                            Path::new(&archive),
                        ]));
                        insert_user("user-files", &content)?;
                        store.insert_chat_message(
                            "assistant-files",
                            &chat,
                            "assistant",
                            "Each tag leads with its real file-type icon and shows only the basename.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::AssistantMentionRest | Scene::AssistantMentionHover => {
                        insert_user(
                            "user-mention",
                            "Where does the file mention tag live?",
                        )?;
                        store.insert_chat_message(
                            "assistant-mention",
                            &chat,
                            "assistant",
                            "The tag renders from `crates/goble-ui/src/elements/chat_content/file_mention.rs:53` and opens the file at the mentioned line.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::UserFileTagRest | Scene::UserFileTagHover => {
                        let mut content = String::from("Please read the attached note before editing.");
                        content.push_str("\n\n");
                        content.push_str(&attachment_block(&[Path::new(&notes)]));
                        insert_user("user-file-tag", &content)?;
                        store.insert_chat_message(
                            "assistant-file-tag",
                            &chat,
                            "assistant",
                            "I will open the note and keep its path out of the chat prose.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::AssistantMentionsMultiple | Scene::AssistantMentionsSidePanel => {
                        insert_user(
                            "user-mentions-multiple",
                            "Show me the files involved in the mention tag work.",
                        )?;
                        store.insert_chat_message(
                            "assistant-mentions-multiple",
                            &chat,
                            "assistant",
                            "The work touches `crates/goble-ui/src/elements/file_attachment.rs`, `crates/goble-ui/src/elements/inline_text.rs`, `crates/goble-ui/src/elements/chat_content/file_mention.rs`, and `crates/goble-ui/src/views/chat_view/transcript.rs:2236`.",
                            None,
                            &now,
                        )?;
                        if scene == Scene::AssistantMentionsSidePanel {
                            let side_chat = desktop.create_chat("Side question", None, None)?;
                            let side_store = desktop.store_clone();
                            side_store.insert_chat_message(
                                "side-user-mentions",
                                &side_chat,
                                "user",
                                "Which side-panel files render file tags too?",
                                None,
                                &now,
                            )?;
                            side_store.insert_chat_message(
                                "side-assistant-mentions",
                                &side_chat,
                                "assistant",
                                "The side panel shares the transcript renderer: `crates/goble-ui/src/views/chat_view/transcript.rs` and `crates/goble-ui/src/elements/file_attachment.rs` stay in sync with the main chat.",
                                None,
                                &now,
                            )?;
                            {
                                let side_session = s
                                    .pane_sessions
                                    .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                                    .or_default();
                                side_session.conversation_id = side_chat.clone();
                                side_session.path = workspace.to_string_lossy().to_string();
                            }
                            s.right_sidebar_open = true;
                            s.side_panel_maximized = false;
                            s.side_split_ratio = 0.46;
                            s.side_tabs = vec![SideTabKind::Agent];
                            s.active_side_tab = 0;
                            s.side_composer_focused = false;
                            s.composer_focused = false;
                        }
                    }
                    Scene::AgentPhotoMentionSidePanel => {
                        insert_user(
                            "user-agent-photo",
                            "Show me the screenshot the agent mentioned.",
                        )?;
                        store.insert_chat_message(
                            "assistant-agent-photo",
                            &chat,
                            "assistant",
                            "Here is the screenshot: `flower.png:12`. It opens in the side panel's ImagePreview tab.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::UserPhotoAttachmentOverlay => {
                        let mut content =
                            String::from("Open the attached photo to preview it larger.");
                        content.push_str("\n\n");
                        content.push_str(&attachment_block(&[Path::new(&flower)]));
                        insert_user("user-photo-overlay", &content)?;
                        store.insert_chat_message(
                            "assistant-photo-overlay",
                            &chat,
                            "assistant",
                            "Only the user-attached photo tile opens the full-window borderless overlay; agent mentions stay in the side panel.",
                            None,
                            &now,
                        )?;
                    }
                    Scene::TranscriptFirstGapText
                    | Scene::TranscriptFirstGapPhoto
                    | Scene::TranscriptFirstGapSidePanel => {
                        let with_photo = scene == Scene::TranscriptFirstGapPhoto
                            || scene == Scene::TranscriptFirstGapSidePanel;
                        let mut content = String::from(if with_photo {
                            "The first message opens the transcript with 50 px above its photo."
                        } else {
                            "The first message opens the transcript with 50 px of free space."
                        });
                        if with_photo {
                            content.push_str("\n\n");
                            content.push_str(&attachment_block(&[Path::new(&flower)]));
                        }
                        insert_user("user-first-gap", &content)?;
                        store.insert_chat_message(
                            "assistant-first-gap",
                            &chat,
                            "assistant",
                            "The first reply sits at the normal row rhythm, with no second top gap.",
                            None,
                            &now,
                        )?;
                        for index in 0..12 {
                            insert_user(
                                &format!("user-gap-{index}"),
                                &format!("Follow-up message {index} keeps the normal spacing."),
                            )?;
                            store.insert_chat_message(
                                &format!("assistant-gap-{index}"),
                                &chat,
                                "assistant",
                                "A normal reply row for the scrolling transcript.",
                                None,
                                &now,
                            )?;
                        }
                    }
                    _ => unreachable!(),
                }
                {
                    let session = s.pane_sessions.entry(pane).or_default();
                    session.conversation_id = chat.clone();
                    session.path = workspace.to_string_lossy().to_string();
                }
                if scene == Scene::TranscriptPreviewSidePanel {
                    let side_chat = desktop.create_chat("Side question", None, None)?;
                    let store = desktop.store_clone();
                    let side_store = desktop.store_clone();
                    side_store.insert_chat_message(
                        "side-user-preview",
                        &side_chat,
                        "user",
                        &{
                            let mut content = String::from("The side panel has its own photo too.");
                            content.push_str("\n\n");
                            content.push_str(&attachment_block(&[Path::new(&flower)]));
                            content
                        },
                        None,
                        &now,
                    )?;
                    store.insert_chat_message(
                        "side-assistant-preview",
                        &side_chat,
                        "assistant",
                        "The full-window preview dims the main pane, the side panel and the general topbar alike.",
                        None,
                        &now,
                    )?;
                    {
                        let side_session = s
                            .pane_sessions
                            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                            .or_default();
                        side_session.conversation_id = side_chat.clone();
                        side_session.path = workspace.to_string_lossy().to_string();
                    }
                    s.right_sidebar_open = true;
                    s.side_panel_maximized = false;
                    s.side_split_ratio = 0.42;
                    s.side_tabs = vec![SideTabKind::Agent];
                    s.active_side_tab = 0;
                    s.side_composer_focused = false;
                    s.composer_focused = false;
                }
                if scene == Scene::TranscriptFirstGapSidePanel {
                    let side_chat = desktop.create_chat("Side question", None, None)?;
                    let store = desktop.store_clone();
                    let side_store = desktop.store_clone();
                    let side_user = side_chat.clone();
                    // The side-panel agent keeps its own conversation; seed the
                    // same first-message gap case in that separate transcript.
                    side_store.insert_chat_message(
                        "side-user-first-gap",
                        &side_user,
                        "user",
                        &{
                            let mut content = String::from(
                                "The side-panel agent transcript opens with 50 px above its photo.",
                            );
                            content.push_str("\n\n");
                            content.push_str(&attachment_block(&[Path::new(&flower)]));
                            content
                        },
                        None,
                        &now,
                    )?;
                    side_store.insert_chat_message(
                        "side-assistant-first-gap",
                        &side_chat,
                        "assistant",
                        "The side reply keeps the normal spacing under the user turn.",
                        None,
                        &now,
                    )?;
                    for index in 0..12 {
                        store.insert_chat_message(
                            &format!("side-user-gap-{index}"),
                            &side_chat,
                            "user",
                            &format!("Side follow-up message {index} keeps the normal spacing."),
                            None,
                            &now,
                        )?;
                        store.insert_chat_message(
                            &format!("side-assistant-gap-{index}"),
                            &side_chat,
                            "assistant",
                            "A normal side reply row for scrolling.",
                            None,
                            &now,
                        )?;
                    }
                    {
                        let side_session = s
                            .pane_sessions
                            .entry(goble_app::state::SIDE_AGENT_PANE_ID)
                            .or_default();
                        side_session.conversation_id = side_chat.clone();
                        side_session.path = workspace.to_string_lossy().to_string();
                    }
                    s.right_sidebar_open = true;
                    s.side_panel_maximized = false;
                    s.side_split_ratio = 0.42;
                    s.side_tabs = vec![SideTabKind::Agent];
                    s.active_side_tab = 0;
                    s.side_composer_focused = true;
                    s.composer_focused = false;
                } else {
                    s.selected_id = Some(chat.clone());
                }
                s.refresh_messages(&desktop);
                if scene == Scene::AgentPhotoMentionSidePanel {
                    s.side_tabs.clear();
                    s.active_side_tab = 0;
                    s.open_file_from_chat(format!("{flower}:12"));
                }
                if matches!(
                    scene,
                    Scene::TranscriptPreview
                        | Scene::TranscriptPreviewNarrow
                        | Scene::TranscriptPreviewSidePanel
                        | Scene::UserPhotoAttachmentOverlay
                ) {
                    let preview_pane = if scene == Scene::TranscriptPreviewSidePanel {
                        goble_app::state::SIDE_AGENT_PANE_ID
                    } else {
                        pane
                    };
                    let controls = s.pane_controls_mut(preview_pane);
                    *controls.photo_preview.borrow_mut() = Some(flower.clone());
                }
            }
        }
    }

    if scene == Scene::AgentPhotoMentionSidePanel {
        for _ in 0..300 {
            let ready = {
                let mut s = state.borrow_mut();
                s.poll_previews();
                s.preview_tabs.iter().all(|tab| {
                    let data = tab.data.borrow();
                    data.image.is_some() || data.image_error.is_some()
                })
            };
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    let size = scene.size();
    app_context.borrow().set_window_size(size);
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, size);
    // The first-gap transcript scenes are long enough to scroll and must open
    // at the top so the 50 px breathing room above the first user message is
    // visible in the capture. `prepare` has already laid the transcript out
    // once, so reset the real pane scroll now and repaint from offset zero.
    if matches!(
        scene,
        Scene::TranscriptFirstGapText
            | Scene::TranscriptFirstGapPhoto
            | Scene::TranscriptFirstGapSidePanel
    ) {
        let main_pane = state.borrow().active_pane_id;
        let snapshot = state.borrow().pane_chat_snapshot();
        let ids: Vec<u64> = if scene == Scene::TranscriptFirstGapSidePanel {
            vec![main_pane, goble_app::state::SIDE_AGENT_PANE_ID]
        } else {
            vec![main_pane]
        };
        for id in ids {
            if let Some(session) = snapshot.get(&id) {
                session.scroll.borrow_mut().reset();
            }
        }
        let _ = paint_frame(&app, &mut root, size);
    }
    // One more painted frame after the decode worker answered, so the preview
    // captures the real decoded pixels rather than the placeholder.
    let app = {
        let snapshot = app;
        let _ = paint_frame(&snapshot, &mut root, size);
        app_context.borrow().clone()
    };
    let commands = paint_frame(&app, &mut root, size);
    let texts = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawText { .. }))
        .count();
    let images = commands
        .iter()
        .filter(|command| matches!(command, RenderCommand::DrawImage { .. }))
        .count();
    let cursor = match scene {
        Scene::AssistantMentionHover => file_icon_center(&commands, "file-type:file-rust"),
        Scene::UserFileTagHover => file_icon_center(&commands, "file-type:file-markdown"),
        _ => None,
    };
    let theme = if dark { "dark" } else { "light" };
    let out = preview_dir.join(format!("{}-{theme}.png", scene.name()));
    let closeup = match scene {
        Scene::AssistantMentionRest => mention_closeup_crop(
            &commands,
            &["file-type:file-rust"],
            (0.0, size.x),
            size,
        ),
        Scene::AssistantMentionHover => mention_closeup_crop(
            &commands,
            &["file-type:file-rust"],
            (0.0, size.x),
            size,
        ),
        Scene::UserFileTagRest => mention_closeup_crop(
            &commands,
            &["file-type:file-markdown"],
            (0.0, size.x),
            size,
        ),
        Scene::UserFileTagHover => mention_closeup_crop(
            &commands,
            &["file-type:file-markdown"],
            (0.0, size.x),
            size,
        ),
        Scene::AssistantMentionsMultiple => mention_closeup_crop(
            &commands,
            &["file-type:file-rust", "file-type:file-markdown"],
            (0.0, size.x),
            size,
        ),
        Scene::AssistantMentionsSidePanel => mention_closeup_crop(
            &commands,
            &["file-type:file-rust", "file-type:file-markdown"],
            (size.x * 0.54, size.x),
            size,
        ),
        _ => None,
    };
    if let Some(crop) = closeup {
        raster::render_element_region_to_png(
            &assets,
            &app,
            &mut root,
            size.x,
            size.y,
            MENTION_CLOSEUP_SCALE,
            cursor,
            crop,
            None,
            &out,
        )?;
    } else {
        match cursor {
            Some(cursor) => raster::render_element_to_png_at(
                &assets,
                &app,
                &mut root,
                size.x,
                size.y,
                SCALE,
                cursor,
                None,
                &out,
            )?,
            None => raster::render_element_to_png(
                &assets,
                &app,
                &mut root,
                size.x,
                size.y,
                SCALE,
                None,
                &out,
            )?,
        }
    }
    println!(
        "{} · {theme} · {texts} text runs · {images} images · {}",
        scene.name(),
        out.display()
    );
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let preview_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/design/previews")
        .canonicalize()?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let (_dir, photos) = write_workspace()?;
    let workspace = photos
        .flower
        .parent()
        .expect("workspace parent")
        .to_path_buf();
    let scenes = [
        Scene::ComposerNone,
        Scene::ComposerSingle,
        Scene::ComposerMultiple,
        Scene::ComposerNarrow,
        Scene::ComposerSidePanel,
        Scene::ComposerFloatingPanel,
        Scene::ComposerFileTags,
        Scene::ComposerFileTagsNarrow,
        Scene::TranscriptSingle,
        Scene::TranscriptMultiple,
        Scene::TranscriptNoText,
        Scene::TranscriptHistory,
        Scene::TranscriptPreview,
        Scene::TranscriptPreviewNarrow,
        Scene::TranscriptPreviewSidePanel,
        Scene::TranscriptFirstGapText,
        Scene::TranscriptFirstGapPhoto,
        Scene::TranscriptFirstGapSidePanel,
        Scene::TranscriptFileTags,
        Scene::AssistantMentionRest,
        Scene::AssistantMentionHover,
        Scene::UserFileTagRest,
        Scene::UserFileTagHover,
        Scene::AssistantMentionsMultiple,
        Scene::AssistantMentionsSidePanel,
        Scene::AgentPhotoMentionSidePanel,
        Scene::UserPhotoAttachmentOverlay,
    ];
    let only: Vec<String> = std::env::args().skip(1).collect();
    for dark in [true, false] {
        for scene in scenes {
            if !only.is_empty() && !only.iter().any(|name| name == scene.name()) {
                continue;
            }
            render_scene(&assets, &preview_dir, &workspace, &photos, scene, dark)?;
        }
    }
    println!("done · {}", preview_dir.display());
    Ok(())
}
