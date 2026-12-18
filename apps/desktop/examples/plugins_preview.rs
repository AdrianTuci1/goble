//! Headless dark+light previews of the Customizations -> Plugins surface,
//! including the sixteen bundled Skills & Rules rows.
//!
//! The shots come from the real `RootView` tree, exactly like the other design
//! previews: the sidebar is the product sidebar, the page is
//! `customizations::build_customizations_page`, and the hover shot is the same
//! tree painted with the pointer over the Subagent card.
//!
//! Usage: cargo run -p goble-app --example plugins_preview
//! Output:
//!   docs/design/previews/plugins-title-{dark,light}.png
//!   docs/design/previews/plugins-page-{dark,light}.png
//!   docs/design/previews/plugins-skills-builtins-{dark,light}.png
//!   docs/design/previews/plugins-hover-plugin-{dark,light}.png
//!   docs/design/previews/plugins-hover-skill-{dark,light}.png
//!   docs/design/previews/plugins-hover-agent-{dark,light}.png
//!   docs/design/previews/plugins-hover-mcp-{dark,light}.png
//!   docs/design/previews/plugins-mcp-expanded-{dark,light}.png
//!   docs/design/previews/plugins-mcp-kebab-{dark,light}.png
//!   docs/design/previews/plugins-mcp-menu-{dark,light}.png
//!   docs/design/previews/plugins-mcp-chips-{dark,light}.png
//!   docs/design/previews/plugins-mcp-chip-hover-{dark,light}.png
//!   docs/design/previews/plugins-mcp-chips-narrow-{dark,light}.png
//!   docs/design/previews/plugins-collapsed-{dark,light}.png
//!   docs/design/previews/plugins-narrow-{dark,light}.png
//!   docs/design/previews/plugins-search-{entry,surface,api,model,back}-{dark,light}.png
//!   docs/design/previews/plugins-cua-{entry,surface,open,back}-{dark,light}.png
//!   docs/design/previews/plugins-agent-loop-{entry,surface,changed,validation,back}-{dark,light}.png
//!   docs/design/previews/plugins-shell-limits-{entry,surface,changed,validation,back}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::customizations::{PluginMcpEntry, PluginMcpTool};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::render::RenderCommand;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::ConversationEntry;

const PAGE_W: f32 = 1400.0;
const PAGE_H: f32 = 1900.0;
const NARROW_W: f32 = 840.0;
const NARROW_H: f32 = 1900.0;
const TITLE_H: f32 = 130.0;

/// The `[app]` view the preview's saved config projects through. The live
/// builder takes a `UiSnapshot`; the example owns a `UiState`, so it reads the
/// same projection directly.
fn app_view(state: &UiState) -> goble_core::config::AppView {
    state
        .settings
        .config
        .as_ref()
        .map(|view| view.sections.app.clone())
        .unwrap_or_default()
}

fn stored_search_mode(state: &UiState) -> goble_core::harness::WebSearchMode {
    app_view(state)
        .web_search_mode
        .as_deref()
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

fn stored_parallel_tool_calls(state: &UiState) -> u32 {
    app_view(state)
        .parallel_tool_calls
        .map(|value| value.max(1) as u32)
        .unwrap_or(goble_core::harness::DEFAULT_PARALLEL_TOOL_CALLS)
}

fn stored_shell_limits(state: &UiState) -> (u32, u32) {
    let app = app_view(state);
    (
        app.shell_command_timeout_ms
            .map(|value| value.max(1) as u32)
            .unwrap_or(goble_core::harness::DEFAULT_SHELL_TIMEOUT_MS as u32),
        app.shell_output_cap_bytes
            .map(|value| value.max(1) as u32)
            .unwrap_or(goble_core::harness::DEFAULT_SHELL_OUTPUT_CAP_BYTES as u32),
    )
}

fn seed(state: &mut UiState, workspace: &Path) {
    state.show_workspace_choice = false;
    state.show_llm_key_banner = false;
    state.show_onboarding_tip = false;
    state.sidebar_visible = true;
    state.sidebar_width = 250.0;
    state.right_sidebar_open = false;
    state.customizations_restore_sidebar = Some(false);
    state.customizations_open = true;
    let workspace = workspace.display().to_string();
    state.add_workspace(&workspace, None);
    state.conversations = vec![
        ConversationEntry::new(
            "preview-plugins-storefront",
            "Acme Storefront checkout totals",
            "Fix the checkout totals regression.",
            "2m",
        )
        .with_folder("Acme Storefront")
        .with_directory(&workspace),
        ConversationEntry::new(
            "preview-plugins-side",
            "Side panel tab strip overflow",
            "Tight widths keep the + reachable.",
            "1h",
        )
        .with_folder("Acme Storefront")
        .with_directory(&workspace),
        ConversationEntry::new(
            "preview-plugins-copy",
            "Copy flyout values",
            "Copy the conversation id and project name.",
            "3h",
        )
        .with_folder("Goble")
        .with_directory("/workspace"),
    ];
    // Keep the shipped page state, so the shots render the real plugin inventory
    // and the real grouped rows; no fixture data or preview-only row builder.
}

/// Lay the live tree out and paint it, returning the frame's commands. Two
/// calls settle the previous frame's window size into the snapshot.
fn frame(root: &mut Box<dyn Element>, app: &AppContext, size: Vector2F) -> Vec<RenderCommand> {
    let _ = root.layout(
        SizeConstraint::loose(size),
        &mut LayoutContext::default(),
        app,
    );
    let mut ctx = PaintContext::new(goble_ui::render::Renderer::new());
    ctx.cursor_inside = false;
    root.paint(Vector2F::zero(), &mut ctx, app);
    ctx.renderer
        .take()
        .map(|renderer| renderer.commands().to_vec())
        .unwrap_or_default()
}

fn text_at(commands: &[RenderCommand], needle: &str) -> Option<Vector2F> {
    commands.iter().find_map(|command| match command {
        RenderCommand::DrawText { text, origin, .. } if text == needle => Some(*origin),
        _ => None,
    })
}

fn theme_label(app: &AppContext) -> &'static str {
    if app.theme.color(ColorToken::ContentBg).r < 128 {
        "dark"
    } else {
        "light"
    }
}

fn page_shot(
    assets: &raster::PreviewAssets,
    app: &AppContext,
    root: &mut Box<dyn Element>,
    size: Vector2F,
    cursor: Option<Vector2F>,
    name: &str,
    out: &Path,
) -> anyhow::Result<()> {
    let path = out.join(format!("plugins-{name}-{}.png", theme_label(app)));
    // Two steady passes, so a hovered row has recorded its hover cell and the
    // next build paints the bright ink on top of the band.
    for _ in 0..2 {
        match cursor {
            Some(cursor) => raster::render_element_to_png_at(
                assets, app, root, size.x, size.y, 2.0, cursor, None, &path,
            )?,
            None => {
                raster::render_element_to_png(assets, app, root, size.x, size.y, 2.0, None, &path)?
            }
        }
    }
    println!("wrote {}", path.display());
    Ok(())
}

/// The reference's 26-tool server: a Blender MCP with a realistic spread of
/// enabled and disabled tools, used only to exercise the wrapping chip flow at
/// wide and narrow widths. It is a preview fixture, not shipped page data.
fn blender_mcp() -> PluginMcpEntry {
    let names = [
        "create_scene",
        "delete_object",
        "get_scene_info",
        "get_object_info",
        "execute_blender_code",
        "add_cube",
        "add_sphere",
        "add_cylinder",
        "add_plane",
        "add_light",
        "add_camera",
        "set_camera_view",
        "render_frame",
        "render_animation",
        "export_scene",
        "import_model",
        "apply_material",
        "create_material",
        "select_object",
        "transform_object",
        "duplicate_object",
        "join_objects",
        "subdivide_mesh",
        "bevel_mesh",
        "smooth_shading",
        "bake_textures",
    ];
    PluginMcpEntry {
        id: "mcp-blender".into(),
        name: "Blender".into(),
        enabled: true,
        tools: names
            .into_iter()
            .enumerate()
            .map(|(i, name)| PluginMcpTool {
                name: name.into(),
                enabled: i % 5 != 3,
            })
            .collect(),
    }
}

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/previews");
    std::fs::create_dir_all(&out)?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;
    let store_dir = tempfile::tempdir()?;
    let workspace = tempfile::tempdir()?;

    for (_, theme) in [("dark", Theme::dark()), ("light", Theme::light())] {
        let app = AppContext {
            theme,
            ..AppContext::default()
        };
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(store_dir.path())?,
        ));
        // A real config.toml so the limits surface can read back what it saves.
        let config_path = store_dir.path().join("config.toml");
        std::fs::write(&config_path, "")?;
        desktop.set_config_path(config_path.clone());
        let view = RootView::new(&app, &desktop, None);
        let state = view.state_rc();
        seed(&mut state.borrow_mut(), workspace.path());
        let plugins = state.borrow().plugins_page.clone();
        let mut root: Box<dyn Element> = Box::new(view);

        // Settle the page at the wide size, then take the clean full-page shot.
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let commands = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "page",
            &out,
        )?;

        // The Skills & Rules section holds all sixteen bundled skills; the
        // tall page shot above keeps them all in one frame, and this shot
        // scrolls the list so the section reads as its own evidence sheet.
        plugins.borrow().scroll.borrow_mut().scroll_by(240.0);
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "skills-builtins",
            &out,
        )?;
        plugins.borrow().scroll.borrow_mut().scroll_by(-240.0);
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));

        // Plugins → Subagent limits: the entry in the Plugins inventory.
        let entry_point = text_at(&commands, "Subagent limits").expect("the Subagent limits entry")
            + vec2f(12.0, 8.0);
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(entry_point),
            "subagent-limits-entry",
            &out,
        )?;

        // The surface over the Plugins page, on its 1/8 defaults with Back.
        plugins.borrow().open_limits(1, 8);
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "subagent-limits-surface",
            &out,
        )?;

        // Inline validation: empty depth and an out-of-range parallelism.
        {
            let page = plugins.borrow();
            page.set_limits_depth_draft(String::new());
            page.set_limits_parallel_draft("0".into());
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "subagent-limits-validation",
            &out,
        )?;

        // Persisted values: write the pair through config.toml, refresh the
        // page's projection, then show the surface on that stored pair. The
        // entry behind it reports 2 depth · 12 parallel.
        std::fs::write(
            &config_path,
            "[app]\nmax_subagent_depth = 2\nsubagent_parallelism = 12\n",
        )?;
        state.borrow_mut().refresh_settings_all(&desktop);
        {
            let page = plugins.borrow();
            page.set_limits_depth_draft("2".into());
            page.set_limits_parallel_draft("12".into());
            page.mark_limits_saved(
                2,
                12,
                "Saved to config.toml: depth 2, parallelism 12.".into(),
            );
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "subagent-limits-saved",
            &out,
        )?;

        // The same surface at the narrow window: the body scrolls rather than
        // clipping, and Back stays at the top.
        let _ = frame(&mut root, &app, vec2f(NARROW_W, NARROW_H));
        let _ = frame(&mut root, &app, vec2f(NARROW_W, NARROW_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(NARROW_W, NARROW_H),
            None,
            "subagent-limits-narrow",
            &out,
        )?;

        // Back to the Plugins page for the remaining inventory shots.
        plugins.borrow().close_limits();
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));

        // Plugins → Search, Agent loop and Shell: each entry, the surface on
        // its defaults and changed values, numeric validation, and the page
        // after Back. The config is written for real and re-read, so the
        // surfaces and the entries behind them show persisted values.
        let commands = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let mut config_text =
            String::from("[app]\nmax_subagent_depth = 2\nsubagent_parallelism = 12\n");
        std::fs::write(&config_path, &config_text)?;

        // Search: entry, Automatic, API, Model, then Back.
        let at = text_at(&commands, "Search mode").expect("the Search mode entry");
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(at + vec2f(12.0, 8.0)),
            "search-entry",
            &out,
        )?;
        plugins
            .borrow()
            .open_search(goble_core::harness::WebSearchMode::Automatic);
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "search-surface",
            &out,
        )?;
        config_text.push_str("web_search_mode = \"api\"\n");
        std::fs::write(&config_path, &config_text)?;
        state.borrow_mut().refresh_settings_all(&desktop);
        plugins
            .borrow()
            .open_search(stored_search_mode(&*state.borrow()));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "search-api",
            &out,
        )?;
        config_text =
            config_text.replace("web_search_mode = \"api\"", "web_search_mode = \"model\"");
        std::fs::write(&config_path, &config_text)?;
        state.borrow_mut().refresh_settings_all(&desktop);
        plugins
            .borrow()
            .open_search(stored_search_mode(&*state.borrow()));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "search-model",
            &out,
        )?;
        plugins.borrow().close_search();
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let commands = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "search-back",
            &out,
        )?;

        // Computer use: entry, the three selectors, one open menu, then Back.
        let at = text_at(&commands, "Computer use").expect("the Computer use entry");
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(at + vec2f(12.0, 8.0)),
            "cua-entry",
            &out,
        )?;
        plugins.borrow().open_cua(false, false, "ask");
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "cua-surface",
            &out,
        )?;
        {
            let menu = plugins.borrow().flag("cua-enabled-menu");
            *menu.borrow_mut() = true;
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "cua-open",
            &out,
        )?;
        {
            let menu = plugins.borrow().flag("cua-enabled-menu");
            *menu.borrow_mut() = false;
        }
        plugins.borrow().close_cua();
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let commands = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "cua-back",
            &out,
        )?;

        // Agent loop: entry, 10, 4, invalid 0, then Back.
        let at = text_at(&commands, "Agent loop").expect("the Agent loop entry");
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(at + vec2f(12.0, 8.0)),
            "agent-loop-entry",
            &out,
        )?;
        plugins
            .borrow()
            .open_agent_loop(stored_parallel_tool_calls(&*state.borrow()));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "agent-loop-surface",
            &out,
        )?;
        config_text.push_str("parallel_tool_calls = 4\n");
        std::fs::write(&config_path, &config_text)?;
        state.borrow_mut().refresh_settings_all(&desktop);
        plugins
            .borrow()
            .open_agent_loop(stored_parallel_tool_calls(&*state.borrow()));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "agent-loop-changed",
            &out,
        )?;
        plugins.borrow().agent_loop.set_draft(0, "0".into());
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "agent-loop-validation",
            &out,
        )?;
        plugins.borrow().close_agent_loop();
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let commands = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "agent-loop-back",
            &out,
        )?;

        // Shell: entry, 60000/64000, 9000/32000, invalid, then Back.
        let at = text_at(&commands, "Shell limits").expect("the Shell limits entry");
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(at + vec2f(12.0, 8.0)),
            "shell-limits-entry",
            &out,
        )?;
        plugins.borrow().open_shell(
            stored_shell_limits(&*state.borrow()).0,
            stored_shell_limits(&*state.borrow()).1,
        );
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "shell-limits-surface",
            &out,
        )?;
        config_text.push_str("shell_command_timeout_ms = 9000\nshell_output_cap_bytes = 32000\n");
        std::fs::write(&config_path, &config_text)?;
        state.borrow_mut().refresh_settings_all(&desktop);
        let (timeout, cap) = stored_shell_limits(&*state.borrow());
        plugins.borrow().open_shell(timeout, cap);
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "shell-limits-changed",
            &out,
        )?;
        plugins.borrow().shell.set_draft(0, "0".into());
        plugins.borrow().shell.set_draft(1, String::new());
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "shell-limits-validation",
            &out,
        )?;
        plugins.borrow().close_shell();
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let commands = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "shell-limits-back",
            &out,
        )?;

        // One hover shot per row type. The pointer sits on that row only, so
        // the frame proves the independent 12pt card and that no other row
        // gains a band at the same time.
        for (label, offset, name) in [
            ("Subagent", vec2f(48.0, 8.0), "hover-plugin"),
            ("/octomus-guide", vec2f(48.0, 8.0), "hover-skill"),
            ("Explore", vec2f(30.0, 8.0), "hover-agent"),
            ("Browser", vec2f(30.0, 8.0), "hover-mcp"),
        ] {
            let at = text_at(&commands, label).unwrap_or_else(|| panic!("the {label:?} row"));
            page_shot(
                &assets,
                &app,
                &mut root,
                vec2f(PAGE_W, PAGE_H),
                Some(at + offset),
                name,
                &out,
            )?;
        }

        // MCP expanded: the Browser server draws its tools as rounded mono
        // pills in a wrapping flow; disabled pills are muted and struck.
        {
            let model = plugins.borrow_mut();
            if !model.is_mcp_expanded("mcp-browser") {
                model.toggle_mcp_expanded("mcp-browser");
            }
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let expanded = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "mcp-expanded",
            &out,
        )?;

        // The kebab is hover-only: the pointer sits on the Browser row.
        let browser = text_at(&expanded, "Browser").expect("the Browser row");
        let browser_point = browser + vec2f(24.0, 8.0);
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(browser_point),
            "mcp-kebab",
            &out,
        )?;

        // Its standard popover: Restart, Enable/Disable, Delete.
        {
            let flag = plugins.borrow().flag("mcp-menu:mcp-browser".to_string());
            *flag.borrow_mut() = true;
        }
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(browser_point),
            "mcp-menu",
            &out,
        )?;
        {
            let flag = plugins.borrow().flag("mcp-menu:mcp-browser".to_string());
            *flag.borrow_mut() = false;
        }

        // The 26-tool Blender fixture, first in the MCP list: the chips wrap
        // across the full card width with a mix of enabled and disabled tools.
        // The wide, hovered and narrow shots all come from the same page.
        {
            let mut model = plugins.borrow_mut();
            if model.is_mcp_expanded("mcp-browser") {
                model.toggle_mcp_expanded("mcp-browser");
            }
            if !model.mcps.iter().any(|mcp| mcp.id == "mcp-blender") {
                model.mcps.insert(0, blender_mcp());
            }
            if !model.is_mcp_expanded("mcp-blender") {
                model.toggle_mcp_expanded("mcp-blender");
            }
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let chips = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "mcp-chips",
            &out,
        )?;
        let blender_tool =
            text_at(&chips, "execute_blender_code").expect("the Blender server's chip flow");
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            Some(blender_tool + vec2f(18.0, 8.0)),
            "mcp-chip-hover",
            &out,
        )?;
        let _ = frame(&mut root, &app, vec2f(NARROW_W, NARROW_H));
        let _ = frame(&mut root, &app, vec2f(NARROW_W, NARROW_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(NARROW_W, NARROW_H),
            None,
            "mcp-chips-narrow",
            &out,
        )?;
        // Restore the shipped server set and the Browser expansion before the
        // remaining shots, so those previews keep their original premise.
        {
            let mut model = plugins.borrow_mut();
            model.mcps.retain(|mcp| mcp.id != "mcp-blender");
            if model.is_mcp_expanded("mcp-blender") {
                model.toggle_mcp_expanded("mcp-blender");
            }
            if !model.is_mcp_expanded("mcp-browser") {
                model.toggle_mcp_expanded("mcp-browser");
            }
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));

        // Plugins is a collapsible list section, like the groups below it.
        {
            let model = plugins.borrow_mut();
            model.toggle_mcp_expanded("mcp-browser");
            if !model.is_collapsed("plugins") {
                model.toggle_section("plugins");
            }
        }
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, PAGE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, PAGE_H),
            None,
            "collapsed",
            &out,
        )?;
        {
            let model = plugins.borrow_mut();
            if model.is_collapsed("plugins") {
                model.toggle_section("plugins");
            }
        }

        // Narrow: every list is still a single full-width row column.
        let _ = frame(&mut root, &app, vec2f(NARROW_W, NARROW_H));
        let _ = frame(&mut root, &app, vec2f(NARROW_W, NARROW_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(NARROW_W, NARROW_H),
            None,
            "narrow",
            &out,
        )?;

        // Title only: a short viewport shows the large heading and confirms
        // there is no tagline/subtitle under it.
        let _ = frame(&mut root, &app, vec2f(PAGE_W, TITLE_H));
        let _ = frame(&mut root, &app, vec2f(PAGE_W, TITLE_H));
        page_shot(
            &assets,
            &app,
            &mut root,
            vec2f(PAGE_W, TITLE_H),
            None,
            "title",
            &out,
        )?;
    }
    Ok(())
}
