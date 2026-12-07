//! Headless dark+light previews of the Customizations -> Plugins surface.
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
//!   docs/design/previews/plugins-icon-map-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::UiState;
use goble_app::ui::customizations::{
    PluginCardEntry, PluginMcpEntry, PluginMcpTool, PluginsPageState,
};
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{
    AppContext, Container, CrossAxisAlignment, EdgeInsets, Element, Fill, Flex, Icon,
    LayoutContext, MainAxisSize, PaintContext, SizeConstraint, Text,
};
use goble_ui::geometry::{vec2f, Vector2F};
use goble_ui::platform::text_atlas::FontWeight;
use goble_ui::render::RenderCommand;
use goble_ui::theme::{ColorToken, Theme};
use goble_ui::ConversationEntry;

const PAGE_W: f32 = 1400.0;
const PAGE_H: f32 = 1240.0;
const NARROW_W: f32 = 840.0;
const NARROW_H: f32 = 1200.0;
const TITLE_H: f32 = 130.0;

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
    // Keep the shipped page state, so the shots render the real five built-ins
    // and the real grouped rows; no fixture mock.
    let _ = PluginsPageState::default();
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

/// The docs' icon map: the five plugin cards' DSH icon, the label, and the
/// asset the card resolves to. This is a documentation sheet, not a product
/// surface, but it draws the product's own icon assets.
fn icon_map(app: &AppContext) -> Box<dyn Element> {
    let cards = PluginsPageState::built_in_cards();
    let mut row = Flex::row()
        .with_main_axis_size(MainAxisSize::Max)
        .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
        .with_spacing(12.0);
    for card in cards {
        row = row.with_child(icon_map_card(app, &card));
    }
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(6.0)
            .with_child(
                Text::new("Plugins icon map")
                    .with_font_size(20.0)
                    .with_weight(FontWeight::Bold)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new("DSH icon names used by the five built-in plugin cards.")
                    .with_font_size(12.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .with_child(
                Container::new(row.finish())
                    .with_padding(EdgeInsets::new(0.0, 12.0, 0.0, 0.0))
                    .finish(),
            )
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::ContentBg)))
    .with_padding(EdgeInsets::uniform(24.0))
    .finish()
}

fn icon_map_card(app: &AppContext, card: &PluginCardEntry) -> Box<dyn Element> {
    let icon = Container::new(
        Icon::new(card.icon)
            .with_size(20.0)
            .with_theme_color(ColorToken::Text, app)
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::SurfaceRaised)))
    .with_corner_radius(10.0)
    .with_padding(EdgeInsets::uniform(10.0))
    .finish();
    Container::new(
        Flex::column()
            .with_main_axis_size(MainAxisSize::Min)
            .with_cross_axis_alignment(CrossAxisAlignment::Start)
            .with_spacing(6.0)
            .with_child(icon)
            .with_child(
                Text::new(card.name.clone())
                    .with_font_size(13.0)
                    .with_weight(FontWeight::Medium)
                    .with_theme_color(ColorToken::Text, app)
                    .finish(),
            )
            .with_child(
                Text::new(format!("DSH icon: {}", card.icon))
                    .with_font_size(11.0)
                    .with_theme_color(ColorToken::Muted, app)
                    .finish(),
            )
            .finish(),
    )
    .with_background(Fill::Solid(app.theme.color(ColorToken::Surface)))
    .with_padding(EdgeInsets::uniform(14.0))
    .with_corner_radius(12.0)
    .finish()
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

        // One hover shot per row type. The pointer sits on that row only, so
        // the frame proves the independent 12pt card and that no other row
        // gains a band at the same time.
        for (label, offset, name) in [
            ("Subagent", vec2f(48.0, 8.0), "hover-plugin"),
            ("/commit", vec2f(30.0, 8.0), "hover-skill"),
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

        // The docs icon map, drawn from the same icon names the cards use.
        let mut map = icon_map(&app);
        let path = out.join(format!("plugins-icon-map-{}.png", theme_label(&app)));
        raster::render_element_to_png(&assets, &app, &mut map, 1180.0, 230.0, 2.0, None, &path)?;
        println!("wrote {}", path.display());
    }
    Ok(())
}
