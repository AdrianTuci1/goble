use std::collections::HashMap;

use crate::platform::text_atlas::AtlasEntry;

/// The atlas is a square grid of 64px cells. 1024 holds 16x16 cells, enough for
/// the general icons plus the per-language file icons the project explorer
/// draws.
const ATLAS_SIZE: u32 = 1024;
const CELL_SIZE: u32 = 64;
const COLUMNS: u32 = ATLAS_SIZE / CELL_SIZE;

macro_rules! icon_bytes {
    ($name:literal, $file:literal) => {
        (
            $name,
            include_bytes!(concat!("../../assets/icons/", $file)) as &[u8],
        )
    };
}

const ICON_FILES: &[(&str, &[u8])] = &[
    icon_bytes!("close", "close.svg"),
    icon_bytes!("minimize-01", "minimize-01.svg"),
    icon_bytes!("maximize-01", "maximize-01.svg"),
    // The custom Linux/Windows title bar's caption glyphs: a horizontal
    // minimize line, a single maximized square, a two-square restore mark and
    // the plain caption X. Standard window-frame geometry distinct from the
    // diagonal-arrow pane/expand glyphs above.
    icon_bytes!("window-minimize", "window-minimize.svg"),
    icon_bytes!("window-maximize", "window-maximize.svg"),
    icon_bytes!("window-restore", "window-restore.svg"),
    icon_bytes!("window-close", "window-close.svg"),
    // The pane's fullscreen control (DeepSeek Harness' panel chrome): four
    // filled corners to expand the pane over the space, two inward arrows to
    // restore it. They are separate glyphs from `maximize-01`/`minimize-01`,
    // which other controls (floating-window chrome, the diff panel's
    // open-in-editor) keep using.
    icon_bytes!("fullscreen-enter", "fullscreen-enter.svg"),
    icon_bytes!("fullscreen-exit", "fullscreen-exit.svg"),
    icon_bytes!("upper-left-triangle", "upper-left-triangle.svg"),
    icon_bytes!("menu-01", "menu-01.svg"),
    icon_bytes!("search", "search.svg"),
    // The Browser side-tab and browser surface: a meridian globe. Without the
    // atlas entry `Icon::new("globe")` falls back to the close glyph, which made
    // the Browser chip's leading icon the wrong mark.
    icon_bytes!("globe", "globe.svg"),
    icon_bytes!("bell", "bell.svg"),
    icon_bytes!("user", "user.svg"),
    icon_bytes!("user-02", "user-02.svg"),
    icon_bytes!("settings", "settings.svg"),
    icon_bytes!("gear", "gear.svg"),
    // The topbar's agent-management control: a robot bust, one face for the
    // dashboard and its roster of agents.
    icon_bytes!("robot", "robot.svg"),
    icon_bytes!("chat-dashed", "chat-dashed.svg"),
    icon_bytes!("message-chat-square", "message-chat-square.svg"),
    icon_bytes!("message-plus-square", "message-plus-square.svg"),
    icon_bytes!("new-conversation", "new-conversation.svg"),
    icon_bytes!("layers-three-01", "layers-three-01.svg"),
    icon_bytes!("users-02", "users-02.svg"),
    icon_bytes!("chevron-down", "chevron-down.svg"),
    // The mirror of the disclosure chevron: the model control says "the list
    // opens up", the way the reference composer's chip does.
    icon_bytes!("chevron-up", "chevron-up.svg"),
    // The "Workspaces" sidebar's row set (DeepSeek Harness artwork): stroke
    // folders with the hover disclosure triangles, the section header's
    // sliders/project-add controls, the star-as-pin markers and the running
    // status ring.
    icon_bytes!("folder-close", "folder-close.svg"),
    icon_bytes!("folder-open", "folder-open.svg"),
    icon_bytes!("triangle-right-fill", "triangle-right-fill.svg"),
    icon_bytes!("triangle-down-fill", "triangle-down-fill.svg"),
    icon_bytes!("new-chat", "new-chat.svg"),
    icon_bytes!("project-add", "project-add.svg"),
    icon_bytes!("sliders-two", "sliders-two.svg"),
    icon_bytes!("pin-fill", "pin-fill.svg"),
    icon_bytes!("pin-outline", "pin-outline.svg"),
    icon_bytes!("status-running", "status-running.svg"),
    // The Workspaces header's view-options menu: the ordering rows.
    icon_bytes!("chevrons-up-down", "chevrons-up-down.svg"),
    icon_bytes!("clock", "clock.svg"),
    icon_bytes!("flat-list", "flat-list.svg"),
    // The panel-topbar file-sidebar toggle: lucide's "list" glyph (the three
    // dotted bullets and their rules). It names the sidebar toggle in the
    // Review and File/Code content topbars without borrowing the general
    // topbar's panel glyph.
    icon_bytes!("list", "list.svg"),
    // The sidebar session menu's own rows (DSH's `workspace.*` glyphs): the
    // rename pencil, the archive box, its restore arrow, the "hide archived"
    // box with the slash, and the archived-only box with the check.
    icon_bytes!("edit", "edit.svg"),
    icon_bytes!("archive", "archive.svg"),
    icon_bytes!("unarchive", "unarchive.svg"),
    icon_bytes!("archive-off", "archive-off.svg"),
    icon_bytes!("archive-check", "archive-check.svg"),
    // The prompt marker before a user's own message: a wide, short-armed
    // chevron. The bundled mono face draws `❯` tall and narrow, so the row's
    // marker comes from its own asset instead of that glyph.
    icon_bytes!("prompt-arrow", "prompt-arrow.svg"),
    icon_bytes!("chevron-left", "chevron-left.svg"),
    icon_bytes!("chevron-right", "chevron-right.svg"),
    icon_bytes!("plus", "plus.svg"),
    icon_bytes!("check", "check.svg"),
    icon_bytes!("x-circle", "x-circle.svg"),
    icon_bytes!("x-close", "x-close.svg"),
    icon_bytes!("cancelled", "cancelled.svg"),
    icon_bytes!("left-panel-close", "left-panel-close.svg"),
    icon_bytes!("left-panel-open", "left-panel-open.svg"),
    // DSH's own panel glyph (`panel-left-outline`), mirrored for the right
    // panel: the topbar's open/closed states use the real artwork, not a
    // custom look-alike.
    icon_bytes!("panel-left-outline", "panel-left-outline.svg"),
    icon_bytes!("panel-right-outline", "panel-right-outline.svg"),
    icon_bytes!("panel-left-filled", "panel-left-filled.svg"),
    icon_bytes!("panel-right-filled", "panel-right-filled.svg"),
    icon_bytes!("dots-horizontal", "dots-horizontal.svg"),
    // The vertical kebab (side panel's own actions) and the older horizontal
    // ellipsis name the topbar's More control asks for. Both files exist; the
    // atlas has to know them, or the renderer falls back to `x-close`.
    icon_bytes!("dots-vertical", "dots-vertical.svg"),
    icon_bytes!("ellipsis", "ellipsis.svg"),
    // The owner-supplied overview panel icon (square with text lines) and the
    // vertical ellipsis used for the More actions control.
    icon_bytes!("square-text", "square-text.svg"),
    icon_bytes!("ellipsis-vertical", "ellipsis-vertical.svg"),
    icon_bytes!("trash-02", "trash-02.svg"),
    icon_bytes!("paperclip", "paperclip.svg"),
    icon_bytes!("send", "send.svg"),
    icon_bytes!("inbox-01", "inbox-01.svg"),
    icon_bytes!("agentmode", "agentmode.svg"),
    icon_bytes!("conversation-local", "conversation-local.svg"),
    icon_bytes!("conversation-remote", "conversation-remote.svg"),
    // The rich input's environment control wears T3 Code's marks: its computer
    // (lucide `monitor`) for a local environment and its cloud (lucide `cloud`)
    // for a worker. The two DSH conversation glyphs above still name the same
    // places where the coarse pair is asked for (the topbar and sidebar keep
    // them); this pair is the reference app's artwork for the control itself.
    icon_bytes!("environment-computer", "environment-computer.svg"),
    icon_bytes!("environment-cloud", "environment-cloud.svg"),
    // Settings → Appearance's theme triple: Lucide's `monitor`, `sun` and
    // `moon` at their native 24-box geometry and 2pt stroke. The page asks for
    // these canonical names; without the atlas entries the real renderer drops
    // the glyphs even though the preview rasterizer finds the files on disk.
    icon_bytes!("monitor", "monitor.svg"),
    icon_bytes!("sun", "sun.svg"),
    icon_bytes!("moon", "moon.svg"),
    icon_bytes!("mic", "mic.svg"),
    icon_bytes!("key", "key.svg"),
    icon_bytes!("sliders", "sliders.svg"),
    icon_bytes!("sparkle", "sparkle.svg"),
    icon_bytes!("ai-assistant", "ai-assistant.svg"),
    icon_bytes!("copy", "copy.svg"),
    // The fenced code card's mention/insert control: the `@` mark, so the
    // action reads as putting the block into the composer rather than as a
    // second copy button.
    icon_bytes!("at-sign", "at-sign.svg"),
    // The review card's revert control: warp-new's curved undo arrow.
    icon_bytes!("undo", "undo.svg"),
    icon_bytes!("refresh", "refresh.svg"),
    // The standalone-file and diff topbars' word-wrap toggle: lucide's
    // `wrap-text` glyph, with `text-wrap` as its alternate spelling.
    icon_bytes!("wrap-text", "wrap-text.svg"),
    icon_bytes!("text-wrap", "wrap-text.svg"),
    icon_bytes!("terminal", "terminal.svg"),
    icon_bytes!("terminal-input", "terminal-input.svg"),
    icon_bytes!("prompt", "prompt.svg"),
    icon_bytes!("image", "image.svg"),
    // Native photo/video previews: the typed tab glyphs and the transport
    // controls (play/pause, volume/mute, loop) the video surface draws.
    icon_bytes!("video", "video.svg"),
    icon_bytes!("play", "play.svg"),
    icon_bytes!("pause", "pause.svg"),
    icon_bytes!("volume", "volume.svg"),
    icon_bytes!("volume-x", "volume-x.svg"),
    icon_bytes!("repeat", "repeat.svg"),
    icon_bytes!("zoom-in", "zoom-in.svg"),
    icon_bytes!("zoom-out", "zoom-out.svg"),
    icon_bytes!("code", "code.svg"),
    // Settings → General's Interface Layout cards: the briefcase for the
    // knowledge-work layout and the crossed hammer/wrench for the engineering
    // layout, both outline glyphs like the reference.
    icon_bytes!("briefcase", "briefcase.svg"),
    icon_bytes!("tools", "tools.svg"),
    icon_bytes!("link", "link.svg"),
    icon_bytes!("folder", "folder.svg"),
    // The composer's Pie popovers: a project-add folder, the crossed-out
    // folder that means "No Project", a branch with a plus for the new
    // worktree, and the recents clock.
    icon_bytes!("folder-plus", "folder-plus.svg"),
    icon_bytes!("folder-slash", "folder-slash.svg"),
    icon_bytes!("branch-plus", "branch-plus.svg"),
    icon_bytes!("history", "history.svg"),
    // The New Project dialog's Remote resource picker: Google Drive and
    // GitHub, the two providers the reference lists with their connection
    // state.
    icon_bytes!("google-drive", "google-drive.svg"),
    icon_bytes!("github", "github.svg"),
    // The harness a conversation runs on, one mark per provider family. They
    // lead the sidebar's conversation cards; the unfamiliar ones are the same
    // brand marks the providers publish, reduced to a silhouette because the
    // atlas tints every glyph a single colour.
    icon_bytes!("harness-agoragentic-acp", "harness-agoragentic-acp.svg"),
    icon_bytes!("harness-aider", "harness-aider.svg"),
    icon_bytes!("harness-amp-acp", "harness-amp-acp.svg"),
    icon_bytes!("harness-antigravity", "harness-antigravity.svg"),
    icon_bytes!("harness-auggie", "harness-auggie.svg"),
    icon_bytes!("harness-autohand", "harness-autohand.svg"),
    icon_bytes!("harness-claude", "harness-claude.svg"),
    icon_bytes!("harness-cline", "harness-cline.svg"),
    icon_bytes!("harness-codebuddy-code", "harness-codebuddy-code.svg"),
    icon_bytes!("harness-codewhale", "harness-codewhale.svg"),
    icon_bytes!("harness-codex", "harness-codex.svg"),
    icon_bytes!("harness-copilot", "harness-copilot.svg"),
    icon_bytes!("harness-cortex-code", "harness-cortex-code.svg"),
    icon_bytes!("harness-corust-agent", "harness-corust-agent.svg"),
    icon_bytes!("harness-crow-cli", "harness-crow-cli.svg"),
    icon_bytes!("harness-cursor", "harness-cursor.svg"),
    icon_bytes!("harness-deepagents", "harness-deepagents.svg"),
    // DeepSeek's own brand mark for the provider/model rows and schemas.
    icon_bytes!("harness-deepseek", "harness-deepseek.svg"),
    icon_bytes!("harness-devin", "harness-devin.svg"),
    icon_bytes!("harness-dimcode", "harness-dimcode.svg"),
    icon_bytes!("harness-dirac", "harness-dirac.svg"),
    icon_bytes!("harness-factory-droid", "harness-factory-droid.svg"),
    icon_bytes!("harness-fast-agent", "harness-fast-agent.svg"),
    icon_bytes!("harness-fx", "harness-fx.svg"),
    icon_bytes!("harness-gemini", "harness-gemini.svg"),
    icon_bytes!(
        "harness-github-copilot-cli",
        "harness-github-copilot-cli.svg"
    ),
    icon_bytes!("harness-gjc", "harness-gjc.svg"),
    icon_bytes!("harness-glm-acp-agent", "harness-glm-acp-agent.svg"),
    icon_bytes!("harness-goble", "harness-goble.svg"),
    icon_bytes!("harness-goose", "harness-goose.svg"),
    icon_bytes!("harness-grok", "harness-grok.svg"),
    icon_bytes!("harness-hermes", "harness-hermes.svg"),
    icon_bytes!("harness-hoplite", "harness-hoplite.svg"),
    icon_bytes!("harness-junie", "harness-junie.svg"),
    icon_bytes!("harness-kilo", "harness-kilo.svg"),
    icon_bytes!("harness-kimi", "harness-kimi.svg"),
    icon_bytes!("harness-kiro", "harness-kiro.svg"),
    icon_bytes!("harness-minimax", "harness-minimax.svg"),
    icon_bytes!("harness-minimax-code", "harness-minimax-code.svg"),
    icon_bytes!("harness-minion-code", "harness-minion-code.svg"),
    icon_bytes!("harness-mistral-vibe", "harness-mistral-vibe.svg"),
    icon_bytes!("harness-nova", "harness-nova.svg"),
    icon_bytes!("harness-omp", "harness-omp.svg"),
    icon_bytes!("harness-opencode", "harness-opencode.svg"),
    icon_bytes!("harness-pi", "harness-pi.svg"),
    icon_bytes!("harness-poolside", "harness-poolside.svg"),
    icon_bytes!("harness-qoder", "harness-qoder.svg"),
    icon_bytes!("harness-qwen-code", "harness-qwen-code.svg"),
    icon_bytes!("harness-sigit", "harness-sigit.svg"),
    icon_bytes!("harness-stakpak", "harness-stakpak.svg"),
    icon_bytes!("harness-traecli", "harness-traecli.svg"),
    icon_bytes!("harness-vtcode", "harness-vtcode.svg"),
    icon_bytes!("git-branch", "git-branch.svg"),
    // The DSH fork/branch mark: a trunk forking into two round nodes. It is a
    // fork affordance, not a git-graph glyph, so `git-branch` above keeps the
    // git concept.
    icon_bytes!("branch", "branch.svg"),
    // The conversation footer's token-usage pill and details title.
    icon_bytes!("database", "database.svg"),
    icon_bytes!("stop", "stop.svg"),
    icon_bytes!("arrow-up", "arrow-up.svg"),
    icon_bytes!("arrow-left", "arrow-left.svg"),
    // The send circle's arrow: the mirror of `arrow-left`, for the composer's
    // send affordance parity with the reference.
    icon_bytes!("arrow-right", "arrow-right.svg"),
    // The keyboard keys the instruction strips draw as caps. The bundled text
    // faces carry none of the modifier symbols (`⌘ ⇧ ⌥ ⌃ ↵ ⌫`), so a cap that
    // drew its character would paint the font's `.notdef` box instead.
    icon_bytes!("key-command", "key-command.svg"),
    icon_bytes!("key-shift", "key-shift.svg"),
    icon_bytes!("key-option", "key-option.svg"),
    icon_bytes!("key-control", "key-control.svg"),
    icon_bytes!("key-return", "key-return.svg"),
    icon_bytes!("key-delete", "key-delete.svg"),
    icon_bytes!("key-tab", "key-tab.svg"),
    icon_bytes!("key-arrow-up", "key-arrow-up.svg"),
    icon_bytes!("key-arrow-down", "key-arrow-down.svg"),
    icon_bytes!("key-arrow-left", "key-arrow-left.svg"),
    icon_bytes!("key-arrow-right", "key-arrow-right.svg"),
    icon_bytes!("diamond", "diamond.svg"),
    icon_bytes!("info", "info.svg"),
    icon_bytes!("cloud", "cloud.svg"),
    icon_bytes!("cloud-off", "cloud-off.svg"),
    icon_bytes!("workflow", "workflow.svg"),
    icon_bytes!("activity", "activity.svg"),
    icon_bytes!("timeline", "timeline.svg"),
    icon_bytes!("costs", "costs.svg"),
    icon_bytes!("plug", "plug.svg"),
    icon_bytes!("star", "star.svg"),
    icon_bytes!("star-filled", "star-filled.svg"),
    icon_bytes!("folder-closed", "folder-closed.svg"),
    // The project explorer's file-type icons, taken from warp-new's bundled
    // set: one per language the tree can name, with a generic document for the
    // rest. `folder` is that set's own folder glyph, so a directory row and a
    // file row are drawn from one family.
    icon_bytes!("file", "file.svg"),
    icon_bytes!("file-angular", "file_type/angular.svg"),
    icon_bytes!("file-c", "file_type/c.svg"),
    icon_bytes!("file-cpp", "file_type/cpp.svg"),
    icon_bytes!("file-cython", "file_type/cython.svg"),
    icon_bytes!("file-flash", "file_type/flash.svg"),
    icon_bytes!("file-go", "file_type/go.svg"),
    icon_bytes!("file-javascript", "file_type/javascript.svg"),
    icon_bytes!("file-json", "file_type/json.svg"),
    icon_bytes!("file-kotlin", "file_type/kotlin.svg"),
    icon_bytes!("file-markdown", "file_type/markdown.svg"),
    icon_bytes!("file-text", "file_type/text.svg"),
    icon_bytes!("file-pdf", "file_type/pdf.svg"),
    icon_bytes!("file-archive", "file_type/archive.svg"),
    icon_bytes!("file-mermaid", "file_type/mermaid.svg"),
    icon_bytes!("file-npm", "file_type/npm.svg"),
    icon_bytes!("file-perl", "file_type/perl.svg"),
    icon_bytes!("file-php", "file_type/php.svg"),
    icon_bytes!("file-python", "file_type/python.svg"),
    icon_bytes!("file-rust", "file_type/rust.svg"),
    icon_bytes!("file-sql", "file_type/sql.svg"),
    icon_bytes!("file-terraform", "file_type/terraform.svg"),
    icon_bytes!("file-typescript", "file_type/typescript.svg"),
    icon_bytes!("file-wasm", "file_type/wasm.svg"),
    icon_bytes!("file-zig", "file_type/zig.svg"),
    icon_bytes!("file-svg", "file_type/svg.svg"),
    icon_bytes!("file-toml", "file_type/toml.svg"),
    icon_bytes!("file-yaml", "file_type/yaml.svg"),
    icon_bytes!("file-shell", "file_type/shell.svg"),
    icon_bytes!("file-html", "file_type/html.svg"),
    icon_bytes!("file-css", "file_type/css.svg"),
    icon_bytes!("file-java", "file_type/java.svg"),
    icon_bytes!("file-ruby", "file_type/ruby.svg"),
    icon_bytes!("file-swift", "file_type/swift.svg"),
    icon_bytes!("lock", "lock.svg"),
    icon_bytes!("shield-lock", "shield-lock.svg"),
    icon_bytes!("shield-alert", "shield-alert.svg"),
    icon_bytes!("eye", "eye.svg"),
    // The shared running-work set: the two terminal frames keep a running
    // command distinct from a finished one. The status marks in
    // `chat_content/status_mark.rs` draw these. The retired seen eye is not
    // part of the shared set.
    icon_bytes!("status-terminal-running", "status-terminal-running.svg"),
    icon_bytes!("status-terminal-finished", "status-terminal-finished.svg"),
    icon_bytes!("pencil", "pencil.svg"),
    icon_bytes!("pin", "pin.svg"),
    icon_bytes!("archive-arrow-down", "archive-arrow-down.svg"),
    icon_bytes!("download", "download.svg"),
    icon_bytes!("folder-off", "folder-off.svg"),
    icon_bytes!("apps-add", "apps-add.svg"),
    icon_bytes!("square-split-horizontal", "square-split-horizontal.svg"),
    icon_bytes!("files", "files.svg"),
    icon_bytes!("terminal-square", "terminal-square.svg"),
    icon_bytes!("review-file", "review-file.svg"),
    icon_bytes!("overview", "overview.svg"),
    icon_bytes!("side-question", "side-question.svg"),
    icon_bytes!("terminal-2", "terminal-2.svg"),
    icon_bytes!("circle-x", "circle-x.svg"),
    icon_bytes!("timer", "timer.svg"),
];

/// Whether `name` is a canonical icon file registered in the atlas.
pub fn is_registered(name: &str) -> bool {
    ICON_FILES.iter().any(|(candidate, _)| *candidate == name)
}

pub struct IconAtlas {
    #[allow(dead_code)]
    texture: wgpu::Texture,
    texture_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    bind_group_layout: wgpu::BindGroupLayout,
    entries: HashMap<String, AtlasEntry>,
}

impl IconAtlas {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("goble-ui icon atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let texture_view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("goble-ui icon sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("goble-ui icon bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        // Placeholder bind group; will be recreated after rasterization once the
        // uniform buffer handle is available from the render engine. We keep the
        // layout and texture/sampler here; the renderer supplies the uniform.
        let placeholder_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("goble-ui icon atlas placeholder uniform"),
            size: std::mem::size_of::<[f32; 2]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("goble-ui icon bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: placeholder_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let mut entries = HashMap::new();
        let mut cell_index = 0usize;
        let mut texture_data = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE) as usize];

        for (name, bytes) in ICON_FILES {
            if cell_index >= (COLUMNS * COLUMNS) as usize {
                log::warn!("icon atlas full; skipping {}", name);
                break;
            }
            if let Some((image, width, height)) = rasterize_icon(bytes) {
                let col = cell_index % COLUMNS as usize;
                let row = cell_index / COLUMNS as usize;
                let base_x = col as u32 * CELL_SIZE;
                let base_y = row as u32 * CELL_SIZE;
                let offset_x = ((CELL_SIZE.saturating_sub(width)) / 2) as f32;
                let offset_y = ((CELL_SIZE.saturating_sub(height)) / 2) as f32;
                let x = base_x + offset_x as u32;
                let y = base_y + offset_y as u32;

                for row_y in 0..height {
                    let src_offset = (row_y * width) as usize;
                    let dst_offset = ((y + row_y) * ATLAS_SIZE + x) as usize;
                    texture_data[dst_offset..dst_offset + width as usize]
                        .copy_from_slice(&image[src_offset..src_offset + width as usize]);
                }

                let uv_origin = [x as f32 / ATLAS_SIZE as f32, y as f32 / ATLAS_SIZE as f32];
                let uv_size = [
                    width as f32 / ATLAS_SIZE as f32,
                    height as f32 / ATLAS_SIZE as f32,
                ];
                let entry = AtlasEntry {
                    uv_origin,
                    uv_size,
                    size: [width as f32, height as f32],
                    offset: [offset_x, offset_y],
                };
                entries.insert(name.to_string(), entry);
                cell_index += 1;
            } else {
                log::warn!("failed to rasterize icon {}", name);
            }
        }

        queue.write_texture(
            texture.as_image_copy(),
            &texture_data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ATLAS_SIZE),
                rows_per_image: Some(ATLAS_SIZE),
            },
            wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
        );

        Self {
            texture,
            texture_view,
            sampler,
            bind_group,
            bind_group_layout,
            entries,
        }
    }

    pub fn bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.bind_group_layout
    }

    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }

    pub fn set_uniform_bind_group(&mut self, device: &wgpu::Device, uniform_buffer: &wgpu::Buffer) {
        self.bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("goble-ui icon bind group"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
    }

    pub fn entry(&self, name: &str) -> Option<&AtlasEntry> {
        self.entries.get(name)
    }

    pub fn names(&self) -> Vec<&str> {
        self.entries.keys().map(|s| s.as_str()).collect()
    }
}

/// The pixel bounds of the ink a rasterised icon actually draws.
///
/// Several bundled file-type SVGs carry transparent padding inside their
/// `viewBox` (the 16×16 set insets its plate by one unit, the 32×32 set by two
/// or more), and a few leave more room on one side than the other. Centring the
/// whole SVG box would then centre that padding instead of the visible glyph.
/// The bounds here are in raster pixels, with `right`/`bottom` exclusive, so a
/// row can put the glyph's own centre on the line it belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconInk {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl IconInk {
    /// The centre of the visible ink, in raster pixels.
    pub fn centre(&self) -> (f32, f32) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }
}

/// A full-colour file-type icon: its RGBA raster plus the bounds of the ink it
/// draws. The bounds let a file row centre the visible glyph rather than the
/// asset's own padded box.
#[derive(Clone, Debug)]
pub struct ColoredIcon {
    pub width: u32,
    pub height: u32,
    pub data: std::sync::Arc<[u8]>,
    pub ink: IconInk,
}

/// 665: full-colour RGBA for the file-type family. The icon element's normal
/// path draws a tinted alpha silhouette; these assets carry their own brand
/// colours, so file rows use this instead.
pub fn colored_icon(name: &str) -> Option<(u32, u32, std::sync::Arc<[u8]>)> {
    let icon = colored_icon_details(name)?;
    Some((icon.width, icon.height, icon.data))
}

/// The full-colour icon plus the visible ink's bounds. Callers that centre a
/// file glyph must use these bounds: the asset's transparent padding is part of
/// the raster, not part of the glyph.
pub fn colored_icon_details(name: &str) -> Option<ColoredIcon> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, ColoredIcon>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().ok()?.get(name) {
        return Some(hit.clone());
    }
    let (_, bytes) = ICON_FILES.iter().find(|(icon, _)| *icon == name)?;
    let (rgba, width, height, ink) = rasterize_icon_rgba(bytes)?;
    let icon = ColoredIcon {
        width,
        height,
        data: Arc::<[u8]>::from(rgba),
        ink,
    };
    cache.lock().ok()?.insert(name.to_string(), icon.clone());
    Some(icon)
}

fn rasterize_icon_rgba(data: &[u8]) -> Option<(Vec<u8>, u32, u32, IconInk)> {
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &options).ok()?;
    let size = tree.size();
    let scale = CELL_SIZE as f32 / size.width().max(size.height());
    let width = (size.width() * scale).ceil().max(1.0) as u32;
    let height = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    let mut ink = IconInk {
        left: width as f32,
        top: height as f32,
        right: 0.0,
        bottom: 0.0,
    };
    let mut any_ink = false;
    for (index, pixel) in pixmap.pixels().iter().enumerate() {
        let a = pixel.alpha();
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            // tiny-skia stores premultiplied RGBA.
            let unpremultiply = |v: u8| ((v as u16 * 255) / a as u16).min(255) as u8;
            rgba.extend_from_slice(&[
                unpremultiply(pixel.red()),
                unpremultiply(pixel.green()),
                unpremultiply(pixel.blue()),
                a,
            ]);
            let x = (index as u32 % width) as f32;
            let y = (index as u32 / width) as f32;
            ink.left = ink.left.min(x);
            ink.top = ink.top.min(y);
            ink.right = ink.right.max(x + 1.0);
            ink.bottom = ink.bottom.max(y + 1.0);
            any_ink = true;
        }
    }
    if !any_ink {
        ink = IconInk {
            left: 0.0,
            top: 0.0,
            right: width as f32,
            bottom: height as f32,
        };
    }
    // Normalise the raster so the visible glyph, not the asset's transparent
    // padding, is what a caller scales and centres. The longest ink side keeps
    // the 16 px set's one-pixel inset (14/16 of the box), so a 32 px asset with
    // a different margin still reads at the same visual size as the rest.
    let content_w = (ink.right - ink.left).round().max(1.0) as u32;
    let content_h = (ink.bottom - ink.top).round().max(1.0) as u32;
    let inset = (content_w.max(content_h) as f32 / 0.875).ceil() as u32;
    let side = inset.max(content_w).max(content_h);
    let offset_x = (side - content_w) / 2;
    let offset_y = (side - content_h) / 2;
    let mut centred = vec![0u8; (side * side * 4) as usize];
    for row in 0..content_h {
        let src_x = (ink.left as u32) * 4;
        let src_y = (ink.top as u32) + row;
        let src_start = ((src_y * width) * 4 + src_x) as usize;
        let src_end = src_start + (content_w * 4) as usize;
        let dst_start = (((offset_y + row) * side + offset_x) * 4) as usize;
        centred[dst_start..dst_start + (content_w * 4) as usize]
            .copy_from_slice(&rgba[src_start..src_end]);
    }
    let ink = IconInk {
        left: offset_x as f32,
        top: offset_y as f32,
        right: (offset_x + content_w) as f32,
        bottom: (offset_y + content_h) as f32,
    };
    Some((centred, side, side, ink))
}

fn rasterize_icon(data: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &options).ok()?;

    let size = tree.size();
    let scale = CELL_SIZE as f32 / size.width().max(size.height());
    let width = (size.width() * scale).ceil().max(1.0) as u32;
    let height = (size.height() * scale).ceil().max(1.0) as u32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let alpha: Vec<u8> = pixmap.pixels().iter().map(|pixel| pixel.alpha()).collect();
    Some((alpha, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GP: the panel topbars' sidebar toggle is a stroked, round-capped lucide
    /// glyph. A path resvg cannot parse (or a `currentColor` stroke the
    /// rasterizer dropped) would leave the 14 pt control blank.
    #[test]
    fn the_list_toggle_icon_rasterizes() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "list")
            .expect("list is registered in the icon atlas");
        let (alpha, width, height) = rasterize_icon(bytes).expect("list.svg rasterizes");
        assert!(width > 0 && height > 0);
        assert!(
            alpha.iter().any(|&a| a > 0),
            "the list glyph rendered no opaque pixels"
        );
    }

    /// KC (TODOs 2132-2133) + LW (TODOs 2353): the vertical ellipsis is a
    /// compact three-dot column — the conversation card's smaller, closer dots.
    /// The atlas still has to paint three separate round dots in the icon's
    /// tint (no hard-coded colour), centred and neither too tall nor too thick.
    #[test]
    fn the_ellipsis_vertical_is_a_compact_three_dot_column() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "ellipsis-vertical")
            .expect("ellipsis-vertical is registered in the icon atlas");
        let svg = std::str::from_utf8(bytes).expect("ellipsis-vertical.svg is UTF-8");
        for expected in [
            r#"viewBox="0 0 24 24""#,
            r#"fill="none""#,
            r#"stroke="currentColor""#,
            r#"stroke-width="2""#,
            r#"stroke-linecap="round""#,
            r#"stroke-linejoin="round""#,
        ] {
            assert!(svg.contains(expected), "missing {expected}: {svg}");
        }
        for cy in ["6.5", "12", "17.5"] {
            let circle = format!(r#"<circle cx="12" cy="{cy}" r="0.8"/>"#);
            assert!(svg.contains(&circle), "missing {circle}: {svg}");
        }
        assert_eq!(
            svg.matches("<circle").count(),
            3,
            "exactly three dots: {svg}"
        );
        assert!(
            !svg.to_ascii_lowercase().contains("#ff0000"),
            "the atlas tints the glyph from currentColor, not a baked colour: {svg}"
        );

        let (alpha, width, height) = rasterize_icon(bytes).expect("ellipsis-vertical rasterizes");
        assert_eq!(
            (width, height),
            (CELL_SIZE, CELL_SIZE),
            "the 24x24 asset fills the atlas cell"
        );
        let ink = |x: u32, y: u32| alpha[(y * width + x) as usize] > 0;
        let mut min_x = width;
        let mut max_x = 0;
        let mut min_y = height;
        let mut max_y = 0;
        let mut bands = 0usize;
        let mut in_band = false;
        for y in 0..height {
            let row_has_ink = (0..width).any(|x| ink(x, y));
            for x in 0..width {
                if ink(x, y) {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
            if row_has_ink && !in_band {
                bands += 1;
            }
            in_band = row_has_ink;
        }
        let ink_width = max_x - min_x + 1;
        let ink_height = max_y - min_y + 1;
        assert_eq!(bands, 3, "the three dots paint as three separate bands");
        assert!(
            (34..=42).contains(&ink_height),
            "the compact three-dot column is shorter than the old 18/24 column: {ink_height}"
        );
        assert!(
            (6..=12).contains(&ink_width),
            "each dot is a smaller r=0.8 stroke circle: width {ink_width}"
        );
        assert!(
            ((min_x + max_x) as i32 - width as i32 + 1).abs() <= 2,
            "the dot column is horizontally centred in the 64 px cell: {min_x}..={max_x}"
        );
    }

    /// KD (TODOs 2135-2136): the Overview glyph matches the side-panel icon's
    /// rounded outer frame and stroke weight. It is authored in the same 16-unit
    /// box with the same 1.2 stroke as `panel-right-outline`, its outer ink
    /// bounds agree with that icon, and its corners are genuinely round (no ink
    /// in the corner pixels of the outer bounds).
    #[test]
    fn the_overview_icon_matches_the_panel_side_icon_weight_and_rounded_corners() {
        let bytes = |name: &str| {
            ICON_FILES
                .iter()
                .find(|(candidate, _)| *candidate == name)
                .unwrap_or_else(|| panic!("{name} is registered"))
                .1
        };
        let overview_svg = std::str::from_utf8(bytes("overview")).expect("overview.svg is UTF-8");
        let panel_svg = std::str::from_utf8(bytes("panel-right-outline"))
            .expect("panel-right-outline.svg is UTF-8");
        for (label, svg) in [("overview", overview_svg), ("panel", panel_svg)] {
            assert!(
                svg.contains(r#"viewBox="0 0 16 16""#),
                "{label} uses the shared 16-unit box: {svg}"
            );
            assert!(
                svg.contains(r#"stroke-width="1.2""#),
                "{label} uses the side panel's 1.2 stroke: {svg}"
            );
        }
        assert!(
            overview_svg.contains(r#"stroke="currentColor""#),
            "the atlas tints Overview from currentColor: {overview_svg}"
        );
        assert!(
            overview_svg.contains(r#"rx="1""#),
            "Overview's outer frame has the panel icon's 1-unit rounded corners: {overview_svg}"
        );

        let raster =
            |name: &str| rasterize_icon(bytes(name)).unwrap_or_else(|| panic!("{name} rasterizes"));
        let bounds = |alpha: &[u8], width: u32, height: u32| {
            let mut left = width;
            let mut right = 0u32;
            let mut top = height;
            let mut bottom = 0u32;
            for y in 0..height {
                for x in 0..width {
                    if alpha[(y * width + x) as usize] > 0 {
                        left = left.min(x);
                        right = right.max(x);
                        top = top.min(y);
                        bottom = bottom.max(y);
                    }
                }
            }
            (left, top, right, bottom)
        };
        let (overview, overview_w, overview_h) = raster("overview");
        let (panel, panel_w, panel_h) = raster("panel-right-outline");
        assert_eq!((overview_w, overview_h), (CELL_SIZE, CELL_SIZE));
        assert_eq!((panel_w, panel_h), (CELL_SIZE, CELL_SIZE));
        let overview_bounds = bounds(&overview, overview_w, overview_h);
        let panel_bounds = bounds(&panel, panel_w, panel_h);
        for (overview_edge, panel_edge, edge) in [
            (overview_bounds.0, panel_bounds.0, "left"),
            (overview_bounds.1, panel_bounds.1, "top"),
            (overview_bounds.2, panel_bounds.2, "right"),
            (overview_bounds.3, panel_bounds.3, "bottom"),
        ] {
            assert!(
                (overview_edge as i32 - panel_edge as i32).abs() <= 1,
                "the {edge} ink edge matches the side-panel icon: overview {overview_bounds:?} vs panel {panel_bounds:?}"
            );
        }

        let ink = |alpha: &[u8], width: u32, x: u32, y: u32| alpha[(y * width + x) as usize] > 0;
        for (label, alpha, width, bounds) in [
            ("overview", &overview, overview_w, overview_bounds),
            ("panel", &panel, panel_w, panel_bounds),
        ] {
            assert!(
                !ink(alpha, width, bounds.0, bounds.1),
                "{label}'s outer top-left corner is rounded, not a sharp square corner"
            );
            assert!(
                ink(alpha, width, width / 2, bounds.1),
                "{label}'s top edge still has ink at its middle"
            );
        }

        // Compare the left outer stroke's thickness on a row between
        // Overview's text lines and clear of the panel divider.
        let left_run = |alpha: &[u8], width: u32, height: u32| -> u32 {
            let y = (height as f32 * 0.40) as u32;
            (0..width)
                .skip_while(|&x| alpha[(y * width + x) as usize] == 0)
                .take_while(|&x| alpha[(y * width + x) as usize] > 0)
                .count() as u32
        };
        let overview_stroke = left_run(&overview, overview_w, overview_h);
        let panel_stroke = left_run(&panel, panel_w, panel_h);
        assert!(overview_stroke > 0 && panel_stroke > 0);
        assert!(
            (overview_stroke as i32 - panel_stroke as i32).abs() <= 1,
            "the outer stroke weight matches the side-panel icon: {overview_stroke} vs {panel_stroke} px"
        );
    }

    #[test]
    fn context_pill_icons_rasterize() {
        let mut found = 0;
        for (name, bytes) in ICON_FILES {
            if *name == "folder" || *name == "git-branch" {
                let img =
                    rasterize_icon(bytes).unwrap_or_else(|| panic!("icon {name} should rasterize"));
                assert!(
                    img.0.iter().any(|&a| a > 0),
                    "icon {name} rendered no opaque pixels"
                );
                found += 1;
            }
        }
        assert_eq!(found, 2, "expected both new context-pill icons");
    }

    /// Every harness mark is a filled silhouette in the atlas's one tint. A
    /// path that resvg cannot parse, or one that only sets `currentColor`,
    /// would draw nothing at the 16 pt the sidebar gives it.
    /// 665: brand file marks keep their own colours instead of the atlas tint.
    #[test]
    fn file_type_icons_keep_their_colours() {
        let (width, height, data) = colored_icon("file-python").expect("python file icon");
        assert!(width > 0 && height > 0);
        assert!(
            data.chunks_exact(4).any(|pixel| {
                pixel[3] > 0
                    && (pixel[0] != pixel[1] || pixel[1] != pixel[2] || pixel[0] != pixel[2])
            }),
            "python file icon rasterized monochrome"
        );
    }

    #[test]
    fn harness_marks_rasterize_with_ink() {
        for (name, bytes) in ICON_FILES
            .iter()
            .filter(|(icon, _)| icon.starts_with("harness-"))
        {
            let (alpha, width, height) =
                rasterize_icon(bytes).unwrap_or_else(|| panic!("{name} should rasterize"));
            assert!(width > 0 && height > 0, "{name} rasterized to an empty box");
            assert!(
                alpha.iter().any(|&a| a > 0),
                "{name} rendered no opaque pixels"
            );
        }
    }

    /// The explorer's tab drew the reference tool's *prohibition* banner: the
    /// asset behind `folder-closed` was a 24×24 red (`#FF0000`) folder with a
    /// slash through it. The tab's icon is the closed folder itself — one
    /// filled path in the same 16×14 box the file set's own `folder.svg` draws
    /// in, which is what the atlas's silhouette and the element's recolour
    /// both need.
    #[test]
    fn the_closed_folder_is_a_monochrome_folder_glyph() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "folder-closed")
            .expect("the closed folder is registered");
        let svg = std::str::from_utf8(bytes).expect("the asset is UTF-8");
        assert_eq!(
            svg.matches("<path").count(),
            1,
            "one path, as every glyph of the family: {svg}"
        );
        assert!(
            !svg.to_ascii_lowercase().contains("#ff0000"),
            "a banner red is not this glyph: {svg}"
        );
        assert!(
            svg.contains(r#"fill="black""#) && !svg.contains(r#"fill="white""#),
            "monochrome in the family's fill: {svg}"
        );
        assert!(
            svg.contains(r#"viewBox="0 0 16 14""#),
            "the file set's own box: {svg}"
        );

        let img = rasterize_icon(bytes).expect("the closed folder rasterizes");
        assert!(img.0.iter().any(|&a| a > 0), "and it renders opaque pixels");
    }

    /// The agent-management control is a robot bust: the asset has to rasterize
    /// like the rest of the bar's faces, and the antenna leaves ink above the
    /// head so the silhouette is not just a rounded rectangle.
    #[test]
    fn the_robot_icon_rasterizes() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "robot")
            .expect("the robot is registered");
        let (alpha, width, height) = rasterize_icon(bytes).expect("the robot rasterizes");
        assert!(alpha.iter().any(|&a| a > 0), "and it renders opaque pixels");
        let ink = |x: u32, y: u32| alpha[(y * width + x) as usize] > 0;
        assert!(
            ink(width / 2, height / 20),
            "the antenna reaches the top of the box"
        );
        assert!(!ink(1, height / 2), "and the sides stay clear of the edges");
    }

    /// The focused pane's corner mark has to reach the pane's own edges: the
    /// atlas scales a glyph to the cell and paints only its alpha, so a mark
    /// that did not fill its box would leave a gap between the corner and the
    /// pane's top and left borders. The shape is the corner right triangle —
    /// full top edge, full left edge, nothing at the opposite corner — which is
    /// what warp-new's active-pane indicator is.
    #[test]
    fn the_focus_marker_fills_its_box_and_leaves_the_opposite_corner_empty() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "upper-left-triangle")
            .expect("the focus marker is registered");
        let (alpha, width, height) = rasterize_icon(bytes).expect("the marker rasterizes");
        assert_eq!(
            (width, height),
            (CELL_SIZE as u32, CELL_SIZE as u32),
            "a square glyph scales to the whole cell"
        );
        let at = |x: u32, y: u32| alpha[(y * width + x) as usize];
        assert!(at(0, 0) > 0, "the mark covers the corner it sits in");
        assert!(at(width - 1, 0) > 0, "and runs the pane's whole top edge");
        assert!(at(0, height - 1) > 0, "and the pane's whole left edge");
        assert_eq!(
            at(width - 1, height - 1),
            0,
            "while the diagonal leaves the opposite corner empty"
        );
    }

    /// The prompt marker before a user's message is a wide, short-armed
    /// chevron: the bundled mono face's `❯` is tall and narrow, so the row
    /// draws this asset instead. Its ink is wider than it is tall, and the
    /// tip reaches the right edge while the arms stay short.
    #[test]
    fn the_prompt_arrow_is_a_wide_short_armed_chevron() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "prompt-arrow")
            .expect("the prompt arrow is registered");
        let (alpha, width, height) = rasterize_icon(bytes).expect("the prompt arrow rasterizes");
        let ink = |x: u32, y: u32| alpha[(y * width + x) as usize] > 0;

        let mut min_x = width;
        let mut max_x = 0;
        let mut min_y = height;
        let mut max_y = 0;
        for y in 0..height {
            for x in 0..width {
                if ink(x, y) {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let ink_width = max_x - min_x + 1;
        let ink_height = max_y - min_y + 1;
        assert!(
            ink_width > ink_height,
            "the marker is wider than tall: {ink_width} x {ink_height}"
        );
        assert!(
            ink(max_x, height / 2),
            "the tip reaches the right edge at the row's middle"
        );
        let leftmost_in = |rows: std::ops::Range<u32>| {
            let mut best = width;
            for y in rows {
                for x in 0..width {
                    if ink(x, y) {
                        best = best.min(x);
                    }
                }
            }
            best
        };
        let (top_left, bottom_left) = (leftmost_in(0..height / 2), leftmost_in(height / 2..height));
        assert!(
            (top_left as i32 - bottom_left as i32).abs() <= 1,
            "the arms are symmetric: top ends at {top_left}, bottom at {bottom_left}"
        );
        assert!(
            min_x < max_x && min_y < max_y,
            "the marker is a chevron, not a point"
        );
    }

    /// The DSH-derived glyphs this task adds: the footer's usage `database`, the
    /// fork `branch`, the pane's `fullscreen-enter`/`fullscreen-exit` pair and
    /// the composer's mirrored `arrow-right`. Each has to rasterize with ink in
    /// the atlas's one tint; the fullscreen pair also has to read as its two
    /// distinct states — four filled corners to expand, two inward arrows to
    /// restore (no ink at the outer corners).
    #[test]
    fn the_dsh_misc_icons_rasterize_with_the_expected_ink() {
        let icon = |name: &str| {
            ICON_FILES
                .iter()
                .find(|(candidate, _)| *candidate == name)
                .unwrap_or_else(|| panic!("{name} is registered"))
                .1
        };
        let raster =
            |name: &str| rasterize_icon(icon(name)).unwrap_or_else(|| panic!("{name} rasterizes"));
        for name in ["database", "branch", "arrow-right"] {
            let (alpha, width, height) = raster(name);
            assert!(width > 0 && height > 0, "{name} rasterized to an empty box");
            assert!(alpha.iter().any(|&a| a > 0), "{name} draws ink");
        }

        // `fullscreen-enter` is four filled corner brackets: every quadrant's
        // outer corner holds ink.
        let (alpha, width, height) = raster("fullscreen-enter");
        let ink = |x: u32, y: u32| alpha[(y * width + x) as usize] > 0;
        let corner_ink = |left: bool, top: bool| -> bool {
            let (x0, x1) = if left {
                (0, width / 4)
            } else {
                (width - width / 4, width)
            };
            let (y0, y1) = if top {
                (0, height / 4)
            } else {
                (height - height / 4, height)
            };
            (y0..y1).any(|y| (x0..x1).any(|x| ink(x, y)))
        };
        for (left, top) in [(true, true), (false, true), (true, false), (false, false)] {
            assert!(
                corner_ink(left, top),
                "the enter glyph fills the {left}/{top} corner"
            );
        }

        // `fullscreen-exit` is two stroke arrows pointing inward: ink in the
        // box, none in those same outer corners.
        let (alpha, width, height) = raster("fullscreen-exit");
        let ink = |x: u32, y: u32| alpha[(y * width + x) as usize] > 0;
        assert!(alpha.iter().any(|&a| a > 0), "the exit glyph draws ink");
        let corner_empty = |left: bool, top: bool| -> bool {
            let (x0, x1) = if left {
                (0, width / 8)
            } else {
                (width - width / 8, width)
            };
            let (y0, y1) = if top {
                (0, height / 8)
            } else {
                (height - height / 8, height)
            };
            (y0..y1).all(|y| (x0..x1).all(|x| !ink(x, y)))
        };
        for (left, top) in [(true, true), (false, true), (true, false), (false, false)] {
            assert!(
                corner_empty(left, top),
                "the exit glyph leaves the {left}/{top} corner to the enter glyph"
            );
        }
    }

    /// Settings → General's Interface Layout cards lead with a briefcase and
    /// with crossed tools. Both are stroke-only assets, so the atlas has to
    /// rasterize their outlines (a path it cannot parse would leave a blank
    /// leading glyph in the card).
    #[test]
    fn the_interface_layout_icons_rasterize() {
        for name in ["briefcase", "tools"] {
            let (_, bytes) = ICON_FILES
                .iter()
                .find(|(icon, _)| *icon == name)
                .unwrap_or_else(|| panic!("{name} is registered"));
            let (alpha, width, height) =
                rasterize_icon(bytes).unwrap_or_else(|| panic!("{name} rasterizes"));
            assert!(width > 0 && height > 0, "{name} rasterized to an empty box");
            assert!(
                alpha.iter().any(|&a| a > 0),
                "{name} rendered no opaque pixels"
            );
        }
    }

    #[test]
    fn conversation_icons_rasterize() {
        let mut found = 0;
        for (name, bytes) in ICON_FILES {
            if *name == "conversation-local" || *name == "conversation-remote" {
                let img =
                    rasterize_icon(bytes).unwrap_or_else(|| panic!("icon {name} should rasterize"));
                assert!(
                    img.0.iter().any(|&a| a > 0),
                    "icon {name} rendered no opaque pixels"
                );
                found += 1;
            }
        }
        assert_eq!(found, 2, "expected both environment conversation icons");
    }

    /// The rich input's environment pair from T3 Code: the computer (lucide
    /// `monitor`) for a local environment and the cloud (lucide `cloud`) for a
    /// worker. Both are stroke glyphs, so the atlas has to rasterize their
    /// lines: the computer's screen is a hollow frame with a stand reaching the
    /// bottom of the box, and the cloud's outline leaves the bottom corners.
    #[test]
    fn the_environment_icons_rasterize_as_the_t3_glyphs() {
        let bytes = |name: &str| {
            ICON_FILES
                .iter()
                .find(|(candidate, _)| *candidate == name)
                .unwrap_or_else(|| panic!("{name} is registered"))
                .1
        };
        let raster =
            |name: &str| rasterize_icon(bytes(name)).unwrap_or_else(|| panic!("{name} rasterizes"));
        let ink = |alpha: &[u8], width: u32, x: u32, y: u32| -> bool {
            alpha[(y * width + x) as usize] > 0
        };

        let (alpha, width, height) = raster("environment-computer");
        assert!(alpha.iter().any(|&a| a > 0), "the computer draws ink");
        assert!(
            (0..width).any(|x| ink(&alpha, width, x, height / 8)),
            "the computer's top rail is drawn"
        );
        assert!(
            !ink(&alpha, width, width / 2, height / 2),
            "the computer's screen is a frame, not a filled box"
        );
        assert!(
            (height * 3 / 4..height).any(|y| ink(&alpha, width, width / 2, y)),
            "the computer's stand reaches the bottom of the box"
        );

        let (alpha, width, height) = raster("environment-cloud");
        assert!(alpha.iter().any(|&a| a > 0), "the cloud draws ink");
        assert!(
            (height / 3..height / 2).any(|y| (0..width).any(|x| ink(&alpha, width, x, y))),
            "the cloud's middle band is drawn"
        );
        assert!(
            !ink(&alpha, width, width / 8, height - 1),
            "the cloud leaves the bottom-left corner to the box"
        );
    }

    /// The remote-routing glyph is drawn from its own asset, so it has to
    /// rasterize like the conversation icons it sits beside.
    #[test]
    fn the_cloud_icon_rasterizes() {
        let (_, bytes) = ICON_FILES
            .iter()
            .find(|(name, _)| *name == "cloud")
            .expect("the cloud icon is registered");
        let img = rasterize_icon(bytes).expect("icon cloud should rasterize");
        assert!(
            img.0.iter().any(|&a| a > 0),
            "icon cloud rendered no opaque pixels"
        );
    }

    /// The disclosure chevrons are tight to their ink and centred in the
    /// square cell, so a caller can size them at the row's font size and get a
    /// glyph whose visual middle is exactly the box middle at every size.
    #[test]
    fn the_disclosure_chevrons_fill_and_centre_their_cell() {
        for name in [
            "chevron-right",
            "chevron-down",
            "chevron-left",
            "chevron-up",
        ] {
            let (_, bytes) = ICON_FILES
                .iter()
                .find(|(icon, _)| *icon == name)
                .unwrap_or_else(|| panic!("{name} is registered"));
            let (alpha, width, height) =
                rasterize_icon(bytes).unwrap_or_else(|| panic!("{name} rasterizes"));
            assert_eq!(
                (width, height),
                (CELL_SIZE, CELL_SIZE),
                "{name} keeps the square cell"
            );

            let mut min_x = width;
            let mut max_x = 0;
            let mut min_y = height;
            let mut max_y = 0;
            for y in 0..height {
                for x in 0..width {
                    if alpha[(y * width + x) as usize] > 0 {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            let ink_width = max_x - min_x + 1;
            let ink_height = max_y - min_y + 1;
            let half = CELL_SIZE as f32 / 2.0;
            let centre_x = (min_x + max_x + 1) as f32 / 2.0;
            let centre_y = (min_y + max_y + 1) as f32 / 2.0;
            assert!(
                (centre_x - half).abs() <= 1.0 && (centre_y - half).abs() <= 1.0,
                "{name}'s ink is centred in the cell: centre ({centre_x}, {centre_y}) vs {half}"
            );
            assert!(
                ink_width.max(ink_height) >= CELL_SIZE - 1,
                "{name}'s long side fills the cell: {ink_width} x {ink_height}"
            );
            assert!(
                ink_width.min(ink_height) < ink_width.max(ink_height),
                "{name} is an arrow, not a square"
            );
        }
    }

    /// The sidebar session menu's five glyphs are each a real asset: the rename
    /// pencil, the archive box, the restore arrow, the "hide archived" slash and
    /// the archived-only check. A path the rasterizer cannot parse would leave
    /// an empty row in the tray or the view-options menu, so each has to
    /// rasterize with ink in its box.
    #[test]
    fn the_session_menu_icons_rasterize() {
        let mut found = 0;
        for name in [
            "edit",
            "archive",
            "unarchive",
            "archive-off",
            "archive-check",
        ] {
            let (_, bytes) = ICON_FILES
                .iter()
                .find(|(icon, _)| *icon == name)
                .unwrap_or_else(|| panic!("icon {name} is registered"));
            let (alpha, width, height) =
                rasterize_icon(bytes).unwrap_or_else(|| panic!("icon {name} should rasterize"));
            assert!(width > 0 && height > 0, "{name} rasterized to an empty box");
            assert!(
                alpha.iter().any(|&a| a > 0),
                "{name} rendered no opaque pixels"
            );
            found += 1;
        }
        assert_eq!(found, 5, "expected all five session-menu icons");
    }

    /// NC (TODOs 2461-2462): the Appearance theme triple's three glyphs are
    /// registered atlas entries authored from Lucide's native 24-box geometry.
    /// They must tint from currentColor (never a baked white stroke) and
    /// rasterize with real ink: an unregistered name leaves the real renderer
    /// with no glyph at all, which the disk-backed preview rasterizer hides.
    #[test]
    fn the_theme_triple_icons_are_lucide_geometry_and_rasterize() {
        for (name, expected) in [
            (
                "monitor",
                &[
                    r#"viewBox="0 0 24 24""#,
                    r#"stroke="currentColor""#,
                    r#"stroke-width="2""#,
                    r#"stroke-linecap="round""#,
                    r#"stroke-linejoin="round""#,
                    r#"<rect width="20" height="14" x="2" y="3" rx="2"/>"#,
                    r#"<line x1="8" x2="16" y1="21" y2="21"/>"#,
                    r#"<line x1="12" x2="12" y1="17" y2="21"/>"#,
                ][..],
            ),
            (
                "sun",
                &[
                    r#"viewBox="0 0 24 24""#,
                    r#"stroke="currentColor""#,
                    r#"stroke-width="2""#,
                    r#"stroke-linecap="round""#,
                    r#"stroke-linejoin="round""#,
                    r#"<circle cx="12" cy="12" r="4"/>"#,
                    r#"<path d="M12 2v2"/>"#,
                    r#"<path d="M12 20v2"/>"#,
                    r#"<path d="M2 12h2"/>"#,
                    r#"<path d="M20 12h2"/>"#,
                ][..],
            ),
            (
                "moon",
                &[
                    r#"viewBox="0 0 24 24""#,
                    r#"stroke="currentColor""#,
                    r#"stroke-width="2""#,
                    r#"stroke-linecap="round""#,
                    r#"stroke-linejoin="round""#,
                    r#"<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>"#,
                ][..],
            ),
        ] {
            assert!(
                is_registered(name),
                "{name} is registered in the icon atlas"
            );
            let (_, bytes) = ICON_FILES
                .iter()
                .find(|(candidate, _)| *candidate == name)
                .unwrap_or_else(|| panic!("{name} is registered"));
            let svg = std::str::from_utf8(bytes).expect("theme icon is UTF-8");
            for needle in expected {
                assert!(
                    svg.contains(needle),
                    "{name}.svg is missing {needle}: {svg}"
                );
            }
            assert!(
                !svg.contains(r#"stroke="white""#) && !svg.to_ascii_lowercase().contains("#ff0000"),
                "{name}.svg is tinted from currentColor, not a baked colour: {svg}"
            );
            let (alpha, width, height) =
                rasterize_icon(bytes).unwrap_or_else(|| panic!("{name}.svg should rasterize"));
            assert_eq!(
                (width, height),
                (CELL_SIZE, CELL_SIZE),
                "{name} fills the cell"
            );
            let inked = alpha.iter().filter(|&&a| a > 8).count();
            assert!(
                inked > 100,
                "{name}.svg rendered too little ink ({inked} px) at the atlas cell"
            );
        }
    }
}
