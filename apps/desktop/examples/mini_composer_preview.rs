//! Full-window dark+light evidence for the FULLSCREEN side panel's floating
//! composer.
//!
//! Every frame is the REAL app tree: `RootView`'s shell, topbar, sidebar, the
//! production side panel and its content (a real source file in the Files tab),
//! and the product `ChatComposer` mounted over it. The side panel is genuinely
//! FULLSCREEN in the window's maximized-side-panel mode — the whole main content
//! area is the panel — and the floating composer overlays the panel's bottom
//! edge. It is the main composer card in every state: the same editor, footer,
//! model chip and spacing, never a bespoke pill. The main pane's own composer
//! keeps its normal card whenever the main pane is visible. The window is the
//! production 1280x800 launch size and the sidebar keeps its real 300 pt column.
//!
//! States, in both themes:
//! - `mini-composer-rest`     — no side turn yet: the normal card, no tool strip,
//!   floating over the fullscreen file content.
//! - `mini-composer-extended` — after a sent side question with a running tool:
//!   the same card plus the compact live tool strip above it. The strip names
//!   only the executing tool — no project/branch/environment/directory chips.
//! - `mini-composer-idle`     — the sent side conversation with no tool in
//!   flight: the strip is absent and the card keeps the same geometry.
//! - `mini-composer-focused`  — the focused card, same geometry as the main
//!   composer, still over the panel content.
//! - `mini-composer-wide`     — the side panel back at the equal split with the
//!   main chat visible: the MAIN composer is the normal card, proving the
//!   floating composer belongs to the fullscreen panel and not to the main chat.
//!
//! Usage: cargo run -p goble-app --example mini_composer_preview
//! Output: docs/design/previews/mini-composer-*.png (2x device pixels).

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use goble_app::root_view::RootView;
use goble_app::state::{SideTabKind, UiState, SIDE_AGENT_PANE_ID};
use goble_app::ui::SIDEBAR_WIDTH;
use goble_core::harness::ToolCallStatus;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element};
use goble_ui::geometry::vec2f;
use goble_ui::theme::Theme;
use goble_ui::{ChatFragment, ChatMessage, ChatRole, ConversationEntry, ToolCall};

/// The window the app opens at on the production launch path.
const WINDOW_W: f32 = 1280.0;
const WINDOW_H: f32 = 800.0;
const SCALE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Rest,
    Extended,
    Idle,
    Focused,
    Wide,
}

impl Scene {
    fn file(self, theme: &str) -> String {
        let stem = match self {
            Self::Rest => "mini-composer-rest",
            Self::Extended => "mini-composer-extended",
            Self::Idle => "mini-composer-idle",
            Self::Focused => "mini-composer-focused",
            Self::Wide => "mini-composer-wide",
        };
        format!("{stem}-{theme}.png")
    }

    fn has_messages(self) -> bool {
        !matches!(self, Self::Rest)
    }

    fn focused(self) -> bool {
        matches!(self, Self::Focused)
    }

    /// The extended evidence is a side turn with a tool genuinely in flight, so
    /// the strip's one row has something to show. The idle evidence is the same
    /// sent conversation with no tool, where the strip must be absent.
    fn running_tool(self) -> bool {
        matches!(self, Self::Extended)
    }

    /// The corrected geometry: the mini states put the side panel fullscreen
    /// (the whole workspace area), not just at a wide split. The wide control
    /// keeps the equal split and the main chat visible so the main composer can
    /// be seen untouched.
    fn side_panel_fullscreen(self) -> bool {
        !matches!(self, Self::Wide)
    }

    fn side_split_ratio(self) -> f32 {
        match self {
            Self::Wide => 0.5,
            _ => 0.75,
        }
    }
}

fn write_workspace() -> anyhow::Result<PathBuf> {
    // A fixed scratch parent, so re-running the preview writes the same path
    // into the breadcrumb and the PNGs stay reproducible. The project folder
    // itself is named "goble", the name the sidebar and file tree draw.
    let base = std::env::temp_dir().join("goble-mini-composer-preview");
    if base.exists() {
        std::fs::remove_dir_all(&base)?;
    }
    let root = base.join("goble");
    std::fs::create_dir_all(&root)?;
    std::fs::create_dir_all(root.join("src").join("ui"))?;
    std::fs::create_dir_all(root.join("docs"))?;
    let mut source = String::from(
        "//! Checkout totals: the exact-cent rounding fix.\n//!\n//! The fullscreen side panel shows this real file while the floating\n//! mini composer sits over the panel's bottom edge.\n\n",
    );
    for i in 0..36 {
        source.push_str(&format!(
            "pub fn line_total_{i:02}(cents: u64, quantity: u32) -> u64 {{\n    let unit = cents * u64::from(quantity);\n    unit + {i}\n}}\n\n"
        ));
    }
    std::fs::write(root.join("src").join("checkout.rs"), source)?;
    std::fs::write(
        root.join("src").join("ui").join("receipt.rs"),
        "pub fn receipt_total(lines: &[u64]) -> u64 {\n    lines.iter().sum()\n}\n",
    )?;
    std::fs::write(root.join("README.md"), "# Goble\n\nA real project root.\n")?;
    std::fs::write(root.join("docs").join("notes.md"), "# Notes\n")?;
    Ok(root)
}

fn messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Keep the checkout receipt totals exact while rounding the line items.",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "Fixed the cent rounding in checkout totals. The receipt total now matches the \
             line items, and the suite passes.\n\n- `checkout::line_total` sums exact cents\n- \
             the receipt matches its lines\n- the full test suite is green",
        ),
    ]
}

fn side_messages() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(
            ChatRole::User,
            vec![ChatFragment::text(
                "Does the receipt round each line or the total?",
            )],
        ),
        ChatMessage::from_markdown(
            ChatRole::Assistant,
            "Each line total is computed in exact cents and the receipt sums those \
             integers, so no intermediate fractional cent is ever rounded. The \
             file shown here is the implementation the question is about.",
        ),
    ]
}

fn seed(state: &mut UiState, desktop: &DesktopState, scene: Scene, workspace: &Path) {
    let root_path = workspace.to_string_lossy().to_string();
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.crons_open = false;
    state.customizations_open = false;
    state.automations_open = false;
    state.onboarding_open = false;
    state.sidebar_visible = true;
    state.sidebar_width = SIDEBAR_WIDTH;
    state.sidebar_dragging = false;
    state.sidebar_anim = None;
    state.conversations_expanded = true;
    *state.sidebar_flat_list.borrow_mut() = false;
    state.right_sidebar_open = true;
    state.side_panel_maximized = scene.side_panel_fullscreen();
    state.side_panel_anim = None;
    state.side_split_ratio = scene.side_split_ratio();
    state.active_side_tab = 0;
    state.side_file_tree_open = true;
    state.side_files_show_explorer = false;
    *state.side_file_tree_width.borrow_mut() = 224.0;

    state.add_workspace(&root_path, Some(desktop));
    state.set_active_pane_path(root_path.clone());
    state.composer_branch = "feature/desktop-redesign".to_string();
    state.selected_model = "Claude Sonnet 4.5".to_string();

    state.conversations = vec![
        ConversationEntry::new(
            "preview-mini",
            "Exact checkout receipt totals",
            "Rounding the line items without losing a cent.",
            "now",
        )
        .with_folder("goble")
        .with_directory(&root_path)
        .with_workspace_routing("local")
        .with_harness("goble"),
        ConversationEntry::new(
            "preview-sidebar",
            "A real sidebar row behind the sheet",
            "The shell stays the production one.",
            "12m",
        )
        .with_folder("goble")
        .with_directory(&root_path)
        .with_workspace_routing("local")
        .with_harness("goble"),
    ];
    state.selected_id = Some("preview-mini".to_string());
    state.read_conversations.insert("preview-mini".to_string());
    state
        .read_conversations
        .insert("preview-sidebar".to_string());
    state.composer_draft.clear();

    let turn = if scene.has_messages() {
        messages()
    } else {
        Vec::new()
    };
    state.chat_messages = turn.clone().into();
    let pane = state.active_pane_id;
    {
        let runtime = state.pane_runtime.entry(pane).or_default();
        runtime.messages = turn.into();
        runtime.busy = false;
        runtime.turn_error = None;
    }
    state.ensure_pane_controls();
    let controls = state.pane_controls_mut(pane);
    controls.branch = "feature/desktop-redesign".to_string();
    controls.model = "Claude Sonnet 4.5".to_string();
    controls.harness_mode = true;
    // The main composer is never the mini; a wide control still shows its
    // normal card, so leave the main pane's focus flag alone for the panel
    // states (the main pane is hidden there anyway).
    state.composer_focused = false;

    // The floating composer's conversation is the side panel's own quick-ask
    // session. The extended state is a real sent side question in that session,
    // with one tool genuinely running; the idle state is the same conversation
    // with nothing in flight.
    let side = state.pane_sessions.entry(SIDE_AGENT_PANE_ID).or_default();
    side.path = root_path.clone();
    let side_runtime = state.pane_runtime.entry(SIDE_AGENT_PANE_ID).or_default();
    side_runtime.messages = if scene.has_messages() {
        side_messages().into()
    } else {
        Vec::new().into()
    };
    side_runtime.busy = scene.running_tool();
    side_runtime.turn_started_at = scene
        .running_tool()
        .then(|| Instant::now() - Duration::from_secs(2));
    side_runtime.in_flight_tools.clear();
    if scene.running_tool() {
        side_runtime.in_flight_tools.insert(
            "preview-side-tool".to_string(),
            ToolCall {
                id: "preview-side-tool".to_string(),
                name: "run_command".to_string(),
                arguments: r#"{"command":"cargo test --quiet"}"#.to_string(),
                status: ToolCallStatus::Running,
                result: None,
                diff: None,
                auto_approved_sensitive: false,
            },
        );
    }
    state.side_composer_focused = scene.focused();

    // A real source file in the side panel's Files tab: the panel is genuinely
    // fullscreen with product content, not an empty preview surface.
    let path = workspace.join("src").join("checkout.rs");
    state.open_file_side(path.to_string_lossy().to_string());
    state.active_side_tab = state
        .side_tabs
        .iter()
        .position(|tab| *tab == SideTabKind::Files)
        .unwrap_or(state.active_side_tab);
    // `open_file_side` opens the panel; re-assert the scene's fullscreen mode.
    state.side_panel_maximized = scene.side_panel_fullscreen();
    state.right_sidebar_open = true;
    state.ensure_pane_controls();
    state.ensure_side_tabs();
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let workspace = write_workspace()?;
    let canvas = vec2f(WINDOW_W, WINDOW_H);

    for (label, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        for scene in [
            Scene::Rest,
            Scene::Extended,
            Scene::Idle,
            Scene::Focused,
            Scene::Wide,
        ] {
            let app = AppContext {
                theme: theme.clone(),
                ..AppContext::default()
            };
            app.set_window_size(canvas);
            let desktop = Arc::new(DesktopState::new(
                Store::open_in_memory()?,
                ThreadStore::new(store_dir.path())?,
            ));
            let view = RootView::new(&app, &desktop, None);
            seed(
                &mut view.state_rc().borrow_mut(),
                &desktop,
                scene,
                &workspace,
            );
            let mut root: Box<dyn Element> = Box::new(view);
            // The first pass publishes the measured window into the snapshot
            // the next pass builds; the second is the shot.
            let _ = raster::render_commands(&mut root, canvas, &app);
            let commands = raster::render_commands(&mut root, canvas, &app);
            let path = out.join(scene.file(label));
            raster::rasterize_to_png(&assets, &app, &commands, canvas, SCALE, None, &path)?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}
