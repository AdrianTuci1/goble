//! Dark+light previews for JP/JQ: the Conversations Add host modal, the empty
//! About page, the Projects list at the end of the settings rail, and the
//! individual project page states.
//!
//! Usage: cargo run -p goble-app --example settings_conversations_project_preview
//! Output: docs/design/previews/settings-{conversations-overlay-*,about-empty,
//!         projects-list,project-*}-{dark,light}.png

#[path = "../../../crates/goble-ui/examples/composer_preview/raster.rs"]
mod raster;

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use goble_app::root_view::RootView;
use goble_app::state::{SidebarWorkspace, UiState};
use goble_app::ui::settings::state::{
    HostFormField, ProjectBreakdown, ProjectBreakdownDetail, ProjectCustomizations, ProjectPlugin,
    SettingsAction,
};
use goble_app::ui::SettingsCategory;
use goble_core::store::Store;
use goble_desktop_service::{DesktopState, ThreadStore};
use goble_ui::elements::{AppContext, Element, LayoutContext, PaintContext, SizeConstraint};
use goble_ui::geometry::Vector2F;
use goble_ui::render::{RenderCommand, Renderer};
use goble_ui::vec2f;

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
base_url = "https://api.deepseek.com"
api_key = "sk-preview"
"#;

const HOSTS: &str = r#"# saved hosts.

[[hosts]]
name = "staging"
host = "staging.example.com"
user = "deploy"
port = 22
"#;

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
    app_context.borrow().clone()
}

fn fixture_customizations() -> ProjectCustomizations {
    ProjectCustomizations {
        breakdowns: vec![
            ProjectBreakdown::new("skills", "Skills", 8_420).with_details(vec![
                ProjectBreakdownDetail {
                    name: "project-context".to_string(),
                    tokens: 3_120,
                },
                ProjectBreakdownDetail {
                    name: "code-review".to_string(),
                    tokens: 2_480,
                },
                ProjectBreakdownDetail {
                    name: "release-notes".to_string(),
                    tokens: 1_660,
                },
                ProjectBreakdownDetail {
                    name: "testing".to_string(),
                    tokens: 1_160,
                },
            ]),
            ProjectBreakdown::new("mcp-tools", "Mcp Tools", 3_160).with_details(vec![
                ProjectBreakdownDetail {
                    name: "browser".to_string(),
                    tokens: 1_680,
                },
                ProjectBreakdownDetail {
                    name: "filesystem".to_string(),
                    tokens: 1_480,
                },
            ]),
        ],
    }
}

fn fixture_plugins() -> Vec<ProjectPlugin> {
    vec![
        ProjectPlugin::new(
            "search",
            "Web Search",
            "Search the web and fetch pages while working in this project.",
            false,
        ),
        ProjectPlugin::new(
            "subagent",
            "Subagent",
            "Delegate focused work to child agents that run with their own context and tool set.",
            true,
        ),
        ProjectPlugin::new(
            "remote-execution",
            "Remote Execution",
            "Run agent work on a connected remote host or sandbox.",
            true,
        ),
        ProjectPlugin {
            id: "shell-limits".to_string(),
            name: "Shell Limits".to_string(),
            description: "Cap command time and per-stream output for this project's shell tool."
                .to_string(),
            global: true,
            enabled: false,
        },
    ]
}

fn workspace(
    path: &str,
    title: &str,
    folders: Option<Vec<String>>,
    plugins: Option<Vec<ProjectPlugin>>,
    customizations: Option<ProjectCustomizations>,
) -> SidebarWorkspace {
    let mut workspace = SidebarWorkspace::new(path);
    workspace.title = title.to_string();
    workspace.folders = folders;
    workspace.plugins = plugins;
    workspace.customizations = customizations;
    workspace
}

fn seed_projects(state: &mut UiState) {
    state.sidebar_workspaces = vec![
        workspace(
            "/tmp/goble-work/alpha-studio",
            "Alpha Studio",
            None,
            None,
            Some(fixture_customizations()),
        ),
        workspace(
            "/tmp/goble-work/beta-analytics",
            "Beta Analytics",
            None,
            None,
            None,
        ),
        workspace(
            "/tmp/goble-work/gamma-notes",
            "Gamma Notes",
            None,
            None,
            None,
        ),
    ];
    state.sync_settings_projects();
}

fn render_scene(
    assets: &raster::PreviewAssets,
    desktop: &Arc<DesktopState>,
    preview_dir: &Path,
    size: Vector2F,
    scene: &str,
    dark: bool,
    setup: impl FnOnce(&Rc<RefCell<UiState>>, &Arc<DesktopState>),
) -> anyhow::Result<()> {
    let app_context = Rc::new(RefCell::new(AppContext::default()));
    let view = RootView::new(&app_context.borrow(), desktop, None)
        .with_app_context(Rc::clone(&app_context));
    let state: Rc<RefCell<UiState>> = view.state_rc();
    {
        let mut s = state.borrow_mut();
        s.show_workspace_choice = false;
        s.show_llm_key_banner = false;
        s.show_onboarding_tip = false;
        s.right_sidebar_open = false;
        s.crons_open = false;
        s.sidebar_visible = false;
        s.refresh_settings_all(desktop);
        s.open_settings_tab(Some(desktop));
        s.settings_overlay_wide = true;
        s.settings.page = SettingsCategory::Hosts;
        s.settings.region = goble_app::ui::settings::SettingsRegion::Rail;
        s.settings_dark_mode = dark;
        s.theme_preset = Some(if dark { "goble-night" } else { "goble-day" }.to_string());
        if !dark {
            if let Some(view) = s.settings.config.as_mut() {
                view.sections.theme.dark = Some(false);
                view.sections.theme.mode = Some("light".to_string());
                view.sections.theme.preset = None;
            }
        }
    }
    setup(&state, desktop);
    let mut root: Box<dyn Element> = Box::new(view);
    let app = prepare(&mut root, &app_context, size);
    let theme = if dark { "dark" } else { "light" };
    let out = preview_dir.join(format!("{scene}-{theme}.png"));
    let _ = paint_frame(&app, &mut root, size);
    raster::render_element_to_png(&assets, &app, &mut root, size.x, size.y, 2.0, None, &out)?;
    println!("{scene} · {theme} · {}", out.display());
    Ok(())
}

fn make_actions(
    state: &Rc<RefCell<UiState>>,
    desktop: &Arc<DesktopState>,
) -> goble_app::ui::settings::SettingsActions {
    goble_app::actions::settings_actions::make_settings_actions(
        Rc::clone(state),
        Some(Arc::clone(desktop)),
        Rc::new(RefCell::new(goble_app::media::MediaState::mock())),
    )
}

fn dispatch_all(
    state: &Rc<RefCell<UiState>>,
    desktop: &Arc<DesktopState>,
    actions: &[SettingsAction],
) {
    let settings_actions = make_actions(state, desktop);
    for action in actions {
        (settings_actions.dispatch.borrow_mut())(action.clone());
    }
}

fn main() -> anyhow::Result<()> {
    let preview_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/design/previews")
        .canonicalize()?;
    let assets_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/goble-ui/assets")
        .canonicalize()?;
    let assets = raster::PreviewAssets::load(&assets_dir)?;

    for dark in [true, false] {
        let dir = tempfile::tempdir()?;
        let config = dir.path().join("config.toml");
        std::fs::write(&config, CONFIG)?;
        let hosts_path = dir.path().join("hosts.toml");
        std::fs::write(&hosts_path, HOSTS)?;
        let desktop = Arc::new(DesktopState::new(
            Store::open_in_memory()?,
            ThreadStore::new(dir.path())?,
        ));
        desktop.set_config_path(config);

        let wide = vec2f(1440.0, 900.0);
        let tall = vec2f(1440.0, 1220.0);
        let narrow = vec2f(760.0, 640.0);

        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "settings-conversations-overlay-closed",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::Hosts);
                seed_projects(&mut s);
            },
        )?;
        // Open the modal through the real action.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "settings-conversations-overlay-open",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::Hosts);
                    seed_projects(&mut s);
                }
                dispatch_all(state, desktop, &[SettingsAction::NewHost]);
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "settings-conversations-overlay-validation",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::Hosts);
                    seed_projects(&mut s);
                }
                dispatch_all(
                    state,
                    desktop,
                    &[
                        SettingsAction::NewHost,
                        SettingsAction::HostFormText {
                            field: HostFormField::Name,
                            value: "staging-2".to_string(),
                        },
                        SettingsAction::SaveHostForm,
                    ],
                );
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "settings-conversations-overlay-open-narrow",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::Hosts);
                    seed_projects(&mut s);
                }
                dispatch_all(state, desktop, &[SettingsAction::NewHost]);
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            narrow,
            "settings-conversations-overlay-validation-narrow",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::Hosts);
                    seed_projects(&mut s);
                }
                dispatch_all(
                    state,
                    desktop,
                    &[
                        SettingsAction::NewHost,
                        SettingsAction::HostFormText {
                            field: HostFormField::Name,
                            value: "staging-2".to_string(),
                        },
                        SettingsAction::SaveHostForm,
                    ],
                );
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "settings-conversations-overlay-added",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::Hosts);
                    seed_projects(&mut s);
                }
                dispatch_all(
                    state,
                    desktop,
                    &[
                        SettingsAction::NewHost,
                        SettingsAction::HostFormText {
                            field: HostFormField::Name,
                            value: "staging-2".to_string(),
                        },
                        SettingsAction::HostFormText {
                            field: HostFormField::Host,
                            value: "staging2.example.com".to_string(),
                        },
                        SettingsAction::HostFormText {
                            field: HostFormField::User,
                            value: "deploy".to_string(),
                        },
                        SettingsAction::HostFormText {
                            field: HostFormField::Port,
                            value: "2222".to_string(),
                        },
                        SettingsAction::SaveHostForm,
                    ],
                );
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "settings-about-empty",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::About);
                seed_projects(&mut s);
            },
        )?;
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            wide,
            "settings-projects-list",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::General);
                seed_projects(&mut s);
            },
        )?;

        // Project page: default.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-default",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::General);
                seed_projects(&mut s);
                s.settings.open_project = Some("/tmp/goble-work/alpha-studio".to_string());
            },
        )?;
        // Project page: with folders (multiple folders in the Folders card).
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-folders",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::General);
                seed_projects(&mut s);
                s.sidebar_workspaces[0].folders = Some(vec![
                    "/tmp/goble-work/alpha-studio".to_string(),
                    "/tmp/goble-work/alpha-studio/docs".to_string(),
                    "/tmp/goble-work/alpha-studio/design".to_string(),
                ]);
                s.sync_settings_projects();
                s.settings.open_project = Some("/tmp/goble-work/alpha-studio".to_string());
            },
        )?;
        // Project page: customizations (expanded breakdown details).
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-customizations",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::General);
                seed_projects(&mut s);
                s.settings.open_project = Some("/tmp/goble-work/alpha-studio".to_string());
                s.settings
                    .project_breakdowns_open
                    .insert("/tmp/goble-work/alpha-studio:skills".to_string());
            },
        )?;
        // Project page: plugins (mixed toggles, global badge, custom row).
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-plugins",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::General);
                seed_projects(&mut s);
                s.sidebar_workspaces[0].plugins = Some(fixture_plugins());
                s.sync_settings_projects();
                s.settings.open_project = Some("/tmp/goble-work/alpha-studio".to_string());
            },
        )?;
        // Project page: danger zone (full height, all sections visible).
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-danger",
            dark,
            |state, _desktop| {
                let mut s = state.borrow_mut();
                s.settings_set_page(SettingsCategory::General);
                seed_projects(&mut s);
                s.sidebar_workspaces[0].folders = Some(vec![
                    "/tmp/goble-work/alpha-studio".to_string(),
                    "/tmp/goble-work/alpha-studio/docs".to_string(),
                ]);
                s.sidebar_workspaces[0].plugins = Some(fixture_plugins());
                s.sync_settings_projects();
                s.settings.open_project = Some("/tmp/goble-work/alpha-studio".to_string());
            },
        )?;
        // Switching projects through the sidebar: Beta becomes the single
        // selected row and its page replaces Alpha's in the same content pane.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-beta",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::General);
                    seed_projects(&mut s);
                }
                dispatch_all(
                    state,
                    desktop,
                    &[
                        SettingsAction::OpenProject("/tmp/goble-work/alpha-studio".to_string()),
                        SettingsAction::OpenProject("/tmp/goble-work/beta-analytics".to_string()),
                    ],
                );
            },
        )?;
        // Switching back to a normal Settings menu item via the sidebar swaps
        // the right-hand page normally and clears the project selection.
        render_scene(
            &assets,
            &desktop,
            &preview_dir,
            tall,
            "settings-project-general",
            dark,
            |state, desktop| {
                {
                    let mut s = state.borrow_mut();
                    s.settings_set_page(SettingsCategory::General);
                    seed_projects(&mut s);
                }
                dispatch_all(
                    state,
                    desktop,
                    &[
                        SettingsAction::OpenProject("/tmp/goble-work/alpha-studio".to_string()),
                        SettingsAction::Navigate(SettingsCategory::General),
                    ],
                );
            },
        )?;
    }
    Ok(())
}
