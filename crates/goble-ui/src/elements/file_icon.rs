//! The icon a file row draws: the language a file is written in when the tree
//! knows it, a plain document when it does not. The set is warp-new's, taken
//! with its bundled file-type SVGs.

use crate::elements::{
    AppContext, Element, Icon, IconName, LayoutContext, PaintContext, Point, SizeConstraint,
};
use crate::geometry::{rectf, vec2f, Vector2F};

/// The icon name for the file called `name`, chosen by its extension.
pub fn file_icon_name(name: &str) -> IconName {
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "rs" => "file-rust",
        "json" | "jsonc" => "file-json",
        "toml" => "file-toml",
        "yaml" | "yml" => "file-yaml",
        "ts" | "tsx" | "mts" | "cts" => "file-typescript",
        "js" | "jsx" | "mjs" | "cjs" => "file-javascript",
        "py" | "pyi" => "file-python",
        "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "cc" | "mm" => "file-cpp",
        "c" | "h" => "file-c",
        "go" => "file-go",
        "md" | "mdx" => "file-markdown",
        "kt" | "kts" => "file-kotlin",
        "php" => "file-php",
        "pl" | "pm" => "file-perl",
        "pyx" | "pxd" => "file-cython",
        "swf" => "file-flash",
        "wasm" => "file-wasm",
        "zig" => "file-zig",
        "sql" => "file-sql",
        "ng" | "ngml" => "file-angular",
        "tf" | "hcl" | "tfvars" => "file-terraform",
        "mmd" | "mermaid" => "file-mermaid",
        "svg" => "file-svg",
        "sh" | "bash" | "zsh" | "fish" => "file-shell",
        "html" | "htm" => "file-html",
        "css" | "scss" | "sass" | "less" => "file-css",
        "java" => "file-java",
        "rb" => "file-ruby",
        "swift" => "file-swift",
        _ => "file",
    }
}

/// The icon for a file called `name`, ready to place in a row.
pub fn file_icon(name: &str) -> Icon {
    Icon::new(file_icon_name(name))
}

/// A file-type icon drawn in its bundled brand colours.
///
/// The ordinary [`Icon`] pipeline paints a single-tint alpha silhouette, which
/// is right for chrome glyphs but loses the language colours the file-type
/// assets carry. A row that names a file draws this instead: the same atlas
/// asset, rasterised as RGBA and painted as an image.
pub struct FileTypeIcon {
    name: IconName,
    size: f32,
    size_out: Option<Vector2F>,
    origin: Option<Point>,
}

impl FileTypeIcon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: 14.0,
            size_out: None,
            origin: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl Element for FileTypeIcon {
    fn layout(
        &mut self,
        _constraint: SizeConstraint,
        _ctx: &mut LayoutContext,
        _app: &AppContext,
    ) -> Vector2F {
        self.size_out = Some(vec2f(self.size, self.size));
        vec2f(self.size, self.size)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some((width, height, data)) = crate::platform::icon_atlas::colored_icon(self.name)
        else {
            return;
        };
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.draw_image(
                rectf(origin.x, origin.y, self.size, self.size),
                format!("file-type:{}", self.name),
                width,
                height,
                1,
                data,
            );
        }
    }

    fn size(&self) -> Option<Vector2F> {
        self.size_out
    }

    fn origin(&self) -> Option<Point> {
        self.origin
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::icon_atlas::is_registered;

    #[test]
    fn a_known_extension_names_its_language() {
        assert_eq!(file_icon_name("main.rs"), "file-rust");
        assert_eq!(file_icon_name("package.json"), "file-json");
        assert_eq!(file_icon_name("view/View.TSX"), "file-typescript");
        assert_eq!(file_icon_name("mod.py"), "file-python");
        assert_eq!(file_icon_name("schema.sql"), "file-sql");
        assert_eq!(file_icon_name("assets/logo.svg"), "file-svg");
        assert_eq!(file_icon_name("Cargo.toml"), "file-toml");
        assert_eq!(file_icon_name("deploy.yaml"), "file-yaml");
        assert_eq!(file_icon_name("scripts/release.sh"), "file-shell");
        assert_eq!(file_icon_name("index.html"), "file-html");
        assert_eq!(file_icon_name("theme.css"), "file-css");
    }

    #[test]
    fn an_unknown_or_absent_extension_is_a_plain_document() {
        for name in [
            "Makefile",
            "LICENSE",
            "archive.tar.gz",
            "notes.txt",
            ".gitignore",
        ] {
            assert_eq!(file_icon_name(name), "file", "{name}");
        }
    }

    /// Every icon a row can name is really in the atlas, so a file type the tree
    /// maps is never drawn as the fallback cross.
    #[test]
    fn every_file_icon_the_tree_can_choose_is_registered() {
        for name in [
            "a.rs",
            "a.json",
            "a.ts",
            "a.js",
            "a.py",
            "a.cpp",
            "a.c",
            "a.go",
            "a.md",
            "a.kt",
            "a.php",
            "a.pl",
            "a.pyx",
            "a.swf",
            "a.wasm",
            "a.zig",
            "a.sql",
            "a.ng",
            "a.tf",
            "a.mmd",
            "a.svg",
            "a.toml",
            "a.yaml",
            "a.sh",
            "a.html",
            "a.css",
            "a.java",
            "a.rb",
            "a.swift",
            "a.unknown",
        ] {
            let icon = file_icon_name(name);
            assert!(is_registered(icon), "{icon} is not in the icon atlas");
        }
    }
}
