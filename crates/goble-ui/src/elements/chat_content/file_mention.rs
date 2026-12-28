//! Recognise the file an inline code run names.
//!
//! A model writes a workspace file the way its tools spell it — `src/main.rs`,
//! `crates/goble-ui/src/lib.rs:42` — and the chat draws that run as a file
//! mention: a compact tag with the file's type icon that opens the file. A bare
//! word in code (`main.rs`, `package.json`) stays a code chip, because a file
//! name with no directory and no line number is as likely to be prose.
//!
//! `goble_core::harness::RICH_TEXT_GUIDE` tells the model this same convention
//! (`path/to/file.rs`, optional `:line`), so keep the two in sync.

/// The position a file mention carries after its `path:`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FilePosition {
    /// The one-based line number named by the mention.
    pub line: u32,
    /// The optional one-based column after `:line:`.
    pub column: Option<u32>,
}

/// A workspace file mention parsed out of an inline code run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileMention<'a> {
    /// The inline code run as written, trimmed; includes any position suffix.
    pub raw: &'a str,
    /// The workspace path with any `:line` / `:line:col` suffix removed.
    pub path: &'a str,
    /// The line/column the mention points at, when it carries a suffix.
    pub position: Option<FilePosition>,
}

impl FileMention<'_> {
    /// The mention target the app opens: the path plus its `:line` / `:line:col`
    /// suffix when there was one. The app splits the position off the path
    /// before opening the file so a click can land on the mentioned line.
    pub fn open_target(&self) -> String {
        match self.position {
            Some(FilePosition {
                line,
                column: Some(column),
            }) => format!("{}:{line}:{column}", self.path),
            Some(FilePosition { line, column: None }) => format!("{}:{line}", self.path),
            None => self.path.to_string(),
        }
    }
}

/// Parse an inline code run as a workspace file mention.
///
/// Returns the path with any `:line` / `:line:col` suffix split off, the parsed
/// position, and the raw trimmed text. Run text that is not a path, a URL, a
/// flag or anything with whitespace returns `None`.
pub fn inline_code_file_mention(code: &str) -> Option<FileMention<'_>> {
    let raw = code.trim();
    if raw.is_empty() || raw.len() > 200 {
        return None;
    }
    if raw.chars().any(char::is_whitespace) {
        return None;
    }
    if raw.contains("://")
        || raw.starts_with('-')
        || raw.starts_with('#')
        || raw.starts_with('{')
    {
        return None;
    }
    let (path, position) = split_file_position(raw);
    // A mention names its place: a directory or a line. A lone file name is a
    // code run, the way a lone word is prose.
    let has_separator = path.contains(crate::path_util::is_separator);
    if position.is_none() && !has_separator {
        return None;
    }
    if path.is_empty()
        || path.ends_with(crate::path_util::is_separator)
        || path.starts_with("../")
        || path.starts_with("..\\")
    {
        return None;
    }
    // A leading `./` (or `.\`) is how a model spells "the workspace root";
    // every other `.`/`..` segment would name a place outside it. Leading
    // empty segments from an absolute or UNC prefix are allowed; empty
    // segments inside the path are not.
    let unc = crate::path_util::is_unc_path(path);
    let absolute_sep = path.starts_with(crate::path_util::is_separator) && !unc;
    let mut segments = path.split(crate::path_util::is_separator);
    if unc {
        segments.next();
        segments.next();
    } else if absolute_sep {
        segments.next();
    }
    if path.starts_with("./") || path.starts_with(".\\") {
        segments.next();
    }
    if segments.any(|segment| {
        segment.is_empty() || segment == "." || segment == ".." || segment.contains('…')
    }) {
        return None;
    }
    let name = crate::path_util::basename(path);
    let (stem, extension) = name.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() || extension.len() > 8 {
        return None;
    }
    if !extension.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    // `v1.2` and `0.13` are versions, not file types.
    if extension.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(FileMention {
        raw,
        path,
        position,
    })
}

/// The workspace path an inline code run names, when it names one.
///
/// Returns the path with any `:line` / `:line:col` suffix removed, ready to
/// hand to the app's file opener. Run text that is not a path, a URL, a flag or
/// anything with whitespace returns `None`.
pub fn inline_code_file_path(code: &str) -> Option<&str> {
    inline_code_file_mention(code).map(|mention| mention.path)
}

/// Split a `path:line` or `path:line:col` suffix off, reporting the position
/// that was there.
///
/// The suffix only counts when the head still looks like a file path (it has a
/// dot) and the trailing fields are decimal numbers, so a colon inside an
/// ordinary token, URL or flag never becomes a line number. Shared with the app,
/// which uses it to open a mention at its line and to parse a path an action
/// carries.
pub fn split_file_position(text: &str) -> (&str, Option<FilePosition>) {
    let (path, position) = crate::path_util::split_position_suffix(text);
    let position = position.map(|(line, column)| FilePosition { line, column });
    (path, position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_with_a_directory_is_a_mention() {
        assert_eq!(
            inline_code_file_path("crates/goble-ui/src/lib.rs"),
            Some("crates/goble-ui/src/lib.rs")
        );
        assert_eq!(
            inline_code_file_path("app/src/ui/chat/mod.rs"),
            Some("app/src/ui/chat/mod.rs")
        );
        assert_eq!(
            inline_code_file_path("./package.json"),
            Some("./package.json")
        );
    }

    #[test]
    fn a_line_suffix_is_dropped_and_kept_as_the_position() {
        assert_eq!(
            inline_code_file_mention("src/main.rs:42"),
            Some(FileMention {
                raw: "src/main.rs:42",
                path: "src/main.rs",
                position: Some(FilePosition {
                    line: 42,
                    column: None
                }),
            })
        );
        assert_eq!(
            inline_code_file_mention("crates/goble-ui/src/lib.rs:42:7"),
            Some(FileMention {
                raw: "crates/goble-ui/src/lib.rs:42:7",
                path: "crates/goble-ui/src/lib.rs",
                position: Some(FilePosition {
                    line: 42,
                    column: Some(7)
                }),
            })
        );
        assert_eq!(
            inline_code_file_mention("src/main.rs:42")
                .unwrap()
                .open_target(),
            "src/main.rs:42"
        );
        assert_eq!(
            inline_code_file_mention("crates/goble-ui/src/lib.rs:42:7")
                .unwrap()
                .open_target(),
            "crates/goble-ui/src/lib.rs:42:7"
        );
        // A bare filename with an explicit line marker is a file reference too.
        assert_eq!(
            inline_code_file_mention("main.rs:42"),
            Some(FileMention {
                raw: "main.rs:42",
                path: "main.rs",
                position: Some(FilePosition {
                    line: 42,
                    column: None
                }),
            })
        );
    }

    #[test]
    fn a_lone_file_name_stays_code() {
        assert_eq!(inline_code_file_path("main.rs"), None);
        assert_eq!(inline_code_file_path("package.json"), None);
        assert_eq!(inline_code_file_path("README.md"), None);
    }

    #[test]
    fn prose_urls_and_flags_are_not_paths() {
        for text in [
            "example.com",
            "https://github.com/goble/goble",
            "npm install",
            "--force",
            "#12",
            "{color:red}",
            "crates/",
            "../outside.rs",
            "app/../outside.rs",
            "crates/…/lib.rs",
            "app/v1.2",
            "",
        ] {
            assert_eq!(inline_code_file_path(text), None, "{text:?}");
        }
    }

    /// The convention the prompt asks the model to use (`path/to/file.rs`,
    /// optionally `:line`) is exactly what the renderer recognises.
    #[test]
    fn the_prompt_convention_path_with_optional_line_is_recognised() {
        for text in [
            "path/to/file.rs",
            "path/to/file.rs:42",
            "path/to/file.rs:42:7",
        ] {
            let mention = inline_code_file_mention(text)
                .unwrap_or_else(|| panic!("{text:?} is the documented mention form"));
            assert_eq!(mention.path, "path/to/file.rs");
        }
        assert_eq!(
            inline_code_file_mention("path/to/file.rs:42")
                .unwrap()
                .position,
            Some(FilePosition {
                line: 42,
                column: None
            })
        );
        assert_eq!(inline_code_file_mention("file.rs"), None);
    }

    #[test]
    fn the_position_splitter_ignores_non_position_colons() {
        assert_eq!(
            split_file_position("/tmp/workspace/src/lib.rs:12"),
            (
                "/tmp/workspace/src/lib.rs",
                Some(FilePosition {
                    line: 12,
                    column: None
                })
            )
        );
        assert_eq!(
            split_file_position("/tmp/workspace/src/lib.rs:12:3"),
            (
                "/tmp/workspace/src/lib.rs",
                Some(FilePosition {
                    line: 12,
                    column: Some(3)
                })
            )
        );
        for text in ["https://x.ai/docs", "a:b.rs", "src/lib.rs:abc"] {
            assert_eq!(split_file_position(text), (text, None), "{text:?}");
        }
    }

    #[test]
    fn windows_backslash_and_absolute_mentions_are_recognised() {
        assert_eq!(
            inline_code_file_path(r"src\ui\main.rs"),
            Some(r"src\ui\main.rs")
        );
        assert_eq!(
            inline_code_file_path(r".\package.json"),
            Some(r".\package.json")
        );
        assert_eq!(
            inline_code_file_path(r"C:\work\project\src\lib.rs"),
            Some(r"C:\work\project\src\lib.rs")
        );
        assert_eq!(
            inline_code_file_path(r"\\server\share\project\src\lib.rs"),
            Some(r"\\server\share\project\src\lib.rs")
        );
        assert_eq!(
            inline_code_file_mention(r"src\ui\main.rs:42:7"),
            Some(FileMention {
                raw: r"src\ui\main.rs:42:7",
                path: r"src\ui\main.rs",
                position: Some(FilePosition {
                    line: 42,
                    column: Some(7),
                }),
            })
        );
        assert_eq!(
            inline_code_file_mention(r"src\ui\main.rs:42")
                .unwrap()
                .open_target(),
            r"src\ui\main.rs:42"
        );
        for text in [
            r"src\",
            r"..\outside.rs",
            r"src\..\outside.rs",
            r"src\\main.rs",
        ] {
            assert_eq!(inline_code_file_path(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_position_splitter_handles_drive_letters_and_unc_paths() {
        assert_eq!(
            split_file_position(r"C:\Users\me\proj\src\lib.rs:12"),
            (
                r"C:\Users\me\proj\src\lib.rs",
                Some(FilePosition {
                    line: 12,
                    column: None
                })
            )
        );
        assert_eq!(
            split_file_position(r"C:\Users\me\proj\src\lib.rs:12:3"),
            (
                r"C:\Users\me\proj\src\lib.rs",
                Some(FilePosition {
                    line: 12,
                    column: Some(3)
                })
            )
        );
        assert_eq!(
            split_file_position(r"\\server\share\proj\src\lib.rs:7"),
            (
                r"\\server\share\proj\src\lib.rs",
                Some(FilePosition {
                    line: 7,
                    column: None
                })
            )
        );
        for text in [
            r"C:\Users\me\proj\src\lib.rs",
            r"\\server\share\proj\src\lib.rs",
            "C:/work/proj/src/lib.rs",
        ] {
            assert_eq!(split_file_position(text), (text, None), "{text:?}");
        }
    }
}
