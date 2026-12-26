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
        "txt" | "text" | "log" | "csv" | "tsv" | "doc" | "docx" | "rtf" | "odt"
        | "pages" => "file-text",
        "pdf" => "file-pdf",
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "lz4"
        | "war" | "jar" => "file-archive",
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
    /// The vertical box the icon occupies. For a row that names a file this is
    /// the label's line box, not the glyph's own square: the two children then
    /// share one vertical extent and cannot drift apart at a different row
    /// height. `None` keeps the icon's square box for chrome uses.
    line_height: Option<f32>,
    /// The y the glyph's visible centre takes inside that box. File rows pass
    /// the text's optical centre (the middle of its cap-height band); `None`
    /// centres the glyph in the box.
    optical_centre: Option<f32>,
    size_out: Option<Vector2F>,
    origin: Option<Point>,
}

impl FileTypeIcon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size: 14.0,
            line_height: None,
            optical_centre: None,
            size_out: None,
            origin: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Put the icon in the same vertical box as a text line and centre its
    /// visible ink on `optical_centre` within that box. The box is the label's
    /// line height; `optical_centre` is measured down from the label's top.
    pub fn with_line_box(mut self, line_height: f32, optical_centre: f32) -> Self {
        self.line_height = Some(line_height.max(0.0));
        self.optical_centre = Some(optical_centre.max(0.0));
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
        let height = self.line_height.unwrap_or(self.size);
        self.size_out = Some(vec2f(self.size, height));
        vec2f(self.size, height)
    }

    fn paint(&mut self, origin: Vector2F, ctx: &mut PaintContext, _app: &AppContext) {
        self.origin = Some(Point::from_vec2f(origin, Default::default()));
        let Some(icon) = crate::platform::icon_atlas::colored_icon_details(self.name) else {
            return;
        };
        // `colored_icon_details` hands back a square raster whose visible ink is
        // centred and keeps a uniform inset, so the image's centre is the
        // glyph's centre. Put that on the text's optical centre; the SVG's own
        // padding no longer has a say in where the mark sits.
        let box_height = self.line_height.unwrap_or(self.size);
        let target_y = origin.y + self.optical_centre.unwrap_or(box_height / 2.0);
        let rect = rectf(origin.x, target_y - self.size / 2.0, self.size, self.size);
        if let Some(renderer) = ctx.renderer.as_mut() {
            renderer.draw_image(
                rect,
                format!("file-type:{}", self.name),
                icon.width,
                icon.height,
                1,
                icon.data,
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
        assert_eq!(file_icon_name("notes.md"), "file-markdown");
        assert_eq!(file_icon_name("notes.txt"), "file-text");
        assert_eq!(file_icon_name("report.pdf"), "file-pdf");
        assert_eq!(file_icon_name("archive.tar.gz"), "file-archive");
    }

    #[test]
    fn an_unknown_or_absent_extension_is_a_plain_document() {
        for name in [
            "Makefile",
            "LICENSE",
            ".gitignore",
            "notes.unknownext",
        ] {
            assert_eq!(file_icon_name(name), "file", "{name}");
        }
    }

    /// Every file icon is normalised around the glyph it actually draws: the
    /// transparent padding some SVGs carry must not move the mark off the
    /// centre of the box the row lays out. The visible long side keeps the
    /// 16 px set's 14/16 inset, so a 32 px asset reads at the same size.
    #[test]
    fn every_file_icon_centres_its_ink_in_a_normalised_square() {
        use crate::platform::icon_atlas::colored_icon_details;
        for name in [
            "a.rs",
            "a.py",
            "a.ts",
            "a.js",
            "a.cpp",
            "a.c",
            "a.h",
            "a.go",
            "a.md",
            "a.toml",
            "a.yaml",
            "a.sh",
            "a.html",
            "a.css",
            "a.json",
            "a.pdf",
            "a.txt",
            "a.zip",
            "a.unknown",
        ] {
            let icon_name = file_icon_name(name);
            let icon = colored_icon_details(icon_name)
                .unwrap_or_else(|| panic!("{icon_name} is not in the icon atlas"));
            assert_eq!(
                icon.width, icon.height,
                "{icon_name} should be a square raster so a square row box centres it"
            );
            let (cx, cy) = icon.ink.centre();
            assert!(
                (cx - icon.width as f32 / 2.0).abs() <= 0.5,
                "{icon_name}'s ink centre x is {cx}, not the box centre"
            );
            assert!(
                (cy - icon.height as f32 / 2.0).abs() <= 0.5,
                "{icon_name}'s ink centre y is {cy}, not the box centre"
            );
            let visible = (icon.ink.right - icon.ink.left).max(icon.ink.bottom - icon.ink.top)
                / icon.width as f32;
            assert!(
                (visible - 0.875).abs() < 0.03,
                "{icon_name}'s visible long side is {visible} of its box, not the 14/16 inset"
            );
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
            "a.md",
            "a.txt",
            "a.pdf",
            "a.zip",
            "a.unknown",
        ] {
            let icon = file_icon_name(name);
            assert!(is_registered(icon), "{icon} is not in the icon atlas");
        }
    }
}
