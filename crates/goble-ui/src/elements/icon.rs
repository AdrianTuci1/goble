use crate::color::ColorU;
use crate::elements::{AppContext, Element, LayoutContext, PaintContext, Point, SizeConstraint};
use crate::geometry::{vec2f, Vector2F};
use crate::platform::icon_atlas::is_registered;
use crate::theme::ColorToken;

const DEFAULT_ICON_SIZE: f32 = 16.0;

pub type IconName = &'static str;

pub struct Icon {
    name: IconName,
    size: f32,
    color: ColorU,
    layout_size: Option<Vector2F>,
    origin: Option<Point>,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: DEFAULT_ICON_SIZE,
            color: ColorU::default(),
            layout_size: None,
            origin: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    pub fn with_color(mut self, color: impl Into<ColorU>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_theme_color(mut self, token: ColorToken, app: &AppContext) -> Self {
        self.color = app.theme.color(token);
        self
    }

    pub fn name(&self) -> IconName {
        self.name
    }

    pub fn icon_size(&self) -> f32 {
        self.size
    }
}

impl Element for Icon {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        let size = vec2f(self.size, self.size);
        self.layout_size = Some(size);
        size
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let color = if self.color.a == 0 {
            app.theme.color(ColorToken::Text)
        } else {
            self.color
        };
        let atlas_name = icon_atlas_name(self.name);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.draw_icon(origin, atlas_name, self.size, color);
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.layout_size
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

/// Maps logical icon names used by components to canonical SVG file names in the icon atlas.
pub(crate) fn icon_atlas_name(name: IconName) -> IconName {
    match name {
        "close" => "close",
        "x" => "x-close",
        "minimize" => "minimize-01",
        "maximize" => "maximize-01",
        // The custom window controls' restore state reuses the pane chrome's
        // restore glyph; the alias keeps the window-control call site named
        // for its state.
        "restore" => "fullscreen-exit",
        "menu" | "hamburger" => "menu-01",
        "search" => "search",
        "bell" | "notification" => "bell",
        "user" | "account" => "user",
        "user-02" => "user-02",
        "gear" | "settings" => "settings",
        "chat" | "chat-dashed" => "message-chat-square",
        "agent" | "agents" => "agentmode",
        "threads" => "message-chat-square",
        "drive" | "layers" => "layers-three-01",
        "plug" | "mcp" | "connector" | "connectors" => "plug",
        "workflow" | "workflows" => "workflow",
        "activity" | "execution" | "executions" | "run" => "activity",
        "timeline" => "timeline",
        "history" => "history",
        "costs" | "cost" => "costs",
        "users" | "team" => "users-02",
        "chevron-down" => "chevron-down",
        "chevron-left" => "chevron-left",
        "chevron-right" => "chevron-right",
        "plus" | "add" => "plus",
        "new-conversation" => "new-conversation",
        "message-plus-square" => "message-plus-square",
        "circle" => "x-circle",
        "circle-outline" => "x-circle",
        "check" => "check",
        "x-circle" => "x-circle",
        "cancelled" => "cancelled",
        "left-panel-close" => "left-panel-close",
        "left-panel-open" => "left-panel-open",
        "dots" | "dots-horizontal" => "dots-horizontal",
        "ellipsis" => "ellipsis",
        "trash" | "delete" => "trash-02",
        "pencil" | "edit" => "pencil",
        "paperclip" | "attach" => "paperclip",
        "send" => "send",
        "mic" | "voice" | "microphone" => "mic",
        "key" => "key",
        "sliders" | "sliders-04" | "variant" => "sliders",
        "cpu" | "model" => "prompt",
        "sparkle" | "ai" | "stars" => "sparkle",
        "ai-assistant" | "agent-logo" => "ai-assistant",
        "copy" | "copy-transcript" => "copy",
        "at" | "at-sign" | "mention" | "insert-code" => "at-sign",
        "refresh" | "restart" | "rerun" => "refresh",
        "terminal" => "terminal",
        "terminal-input" => "terminal-input",
        "prompt" => "prompt",
        "image" | "photo" => "image",
        "folder" | "dir" | "directory" | "working-dir" => "folder",
        "folder-plus" => "folder-plus",
        "slash-folder" | "folder-slash" | "no-project" => "folder-slash",
        "branch-plus" => "branch-plus",
        "git-branch" => "git-branch",
        "code" | "code-block" => "code",
        "link" | "url" => "link",
        "stop" | "stop-generation" => "stop",
        "arrow-up" | "send-up" => "arrow-up",
        "inbox" | "inbox-01" | "mail" => "inbox-01",
        "monitor" | "display" | "follow-system" => "monitor",
        "sun" | "light-mode" => "sun",
        "moon" | "dark-mode" => "moon",
        "computer" | "agentmode" => "agentmode",
        "conversation-local" | "agent-local" | "avatar-local" | "local-agent" => {
            "conversation-local"
        }
        "conversation-remote" | "agent-remote" | "avatar-remote" | "remote-agent" => {
            "conversation-remote"
        }
        "info" => "info",
        "cloud" | "remote" => "cloud",
        "local-only" | "cloud-off" | "not-synced" => "cloud-off",
        other if is_registered(other) => other,
        _ => {
            log::warn!("unknown icon name: {name}");
            "x-close"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_size_defaults_to_square() {
        let app = AppContext::default();
        let mut icon = Icon::new("send");
        let size = icon.layout(
            SizeConstraint::loose(vec2f(200.0, 200.0)),
            &mut LayoutContext::default(),
            &app,
        );
        assert_eq!(size.x, size.y);
        assert_eq!(size.x, DEFAULT_ICON_SIZE);
    }

    #[test]
    fn icon_atlas_name_resolves_aliases() {
        assert_eq!(icon_atlas_name("threads"), "message-chat-square");
        assert_eq!(icon_atlas_name("x"), "x-close");
        assert_eq!(icon_atlas_name("settings"), "settings");
        // The DSH fork mark is its own glyph: only the git-graph name keeps the
        // old branch asset.
        assert_eq!(icon_atlas_name("branch"), "branch");
        assert_eq!(icon_atlas_name("git-branch"), "git-branch");
    }

    #[test]
    fn icon_atlas_name_passes_canonical_names_through() {
        assert_eq!(icon_atlas_name("menu-01"), "menu-01");
        assert_eq!(icon_atlas_name("minimize-01"), "minimize-01");
        assert_eq!(icon_atlas_name("maximize-01"), "maximize-01");
        // The Browser chip and browser surface ask for a canonical atlas
        // entry; an unregistered name would be silently replaced by x-close.
        assert_eq!(icon_atlas_name("globe"), "globe");
        // GP: the panel topbars' sidebar toggle is a canonical atlas entry.
        assert_eq!(icon_atlas_name("list"), "list");
    }

    #[test]
    fn theme_triple_aliases_resolve_to_registered_canonical_glyphs() {
        for (alias, canonical) in [
            ("monitor", "monitor"),
            ("display", "monitor"),
            ("follow-system", "monitor"),
            ("sun", "sun"),
            ("light-mode", "sun"),
            ("moon", "moon"),
            ("dark-mode", "moon"),
        ] {
            assert_eq!(icon_atlas_name(alias), canonical, "{alias} alias");
            assert!(
                is_registered(canonical),
                "{canonical} must be in ICON_FILES so the real renderer draws it"
            );
        }
    }
}
