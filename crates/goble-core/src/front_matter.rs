//! The leading YAML front matter of a Markdown document (a `SKILL.md` in
//! particular): the `name` and `description` fields the document metadata
//! block shows, and the Markdown body with the block removed.
//!
//! The parser is deliberately small and tolerant. It only needs the two
//! top-level fields a skill document declares to the catalog, and it must keep
//! rendering a file whose front matter is missing, partial or malformed. The
//! rest of the block — `metadata.icon`, `metadata.summary`,
//! `disable-slash-command`, nested mappings, lists, other keys — is never
//! surfaced as document metadata and is simply stripped from the body.
//!
//! Supported scalar forms for `name` and `description`:
//! - plain scalars, including folded multiline continuation lines;
//! - single-quoted and double-quoted scalars (including YAML quoting and the
//!   common backslash escapes);
//! - literal (`|`) and folded (`>`) block scalars with optional chomping and
//!   indentation indicators.

/// The document metadata block: the `name` and `description` fields from a
/// leading YAML front matter block. A missing or malformed field is `None`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentMetadata {
    pub name: Option<String>,
    pub description: Option<String>,
}

impl DocumentMetadata {
    /// Whether there is nothing to draw in the metadata block.
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.description.is_none()
    }
}

/// A Markdown document split into its leading front matter metadata and its
/// body. A document without a closed leading block keeps its text as the body
/// and has empty metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedDocument<'a> {
    pub metadata: DocumentMetadata,
    pub body: &'a str,
}

/// Split a leading front matter block and parse its `name`/`description`.
pub fn parse_document(text: &str) -> ParsedDocument<'_> {
    let Some((source, body)) = split_front_matter(text) else {
        return ParsedDocument {
            metadata: DocumentMetadata::default(),
            body: text,
        };
    };
    ParsedDocument {
        metadata: parse_metadata(source),
        body,
    }
}

/// Split a leading YAML front matter block from Markdown text.
///
/// Only an opening `---` on the first line (after an optional BOM) counts; the
/// block ends at the first closing `---` or `...` line. An unterminated block
/// is not front matter, so the caller renders the text as ordinary Markdown.
/// The returned source excludes the delimiter lines; the body starts right
/// after the closing delimiter line.
pub fn split_front_matter(text: &str) -> Option<(&str, &str)> {
    let (bom_len, rest) = match text.strip_prefix('\u{feff}') {
        Some(rest) => (text.len() - rest.len(), rest),
        None => (0, text),
    };
    let mut lines = rest.split_inclusive('\n');
    let first = lines.next()?;
    if !is_delimiter(first, "---") {
        return None;
    }
    let source_start = bom_len + first.len();
    let mut cursor = source_start;
    for line in lines {
        if is_closing_delimiter(line) {
            let source_end = cursor;
            let body_start = cursor + line.len();
            let source = &text[source_start..source_end];
            let source = source
                .strip_suffix('\n')
                .unwrap_or(source)
                .strip_suffix('\r')
                .unwrap_or(source);
            return Some((source, &text[body_start..]));
        }
        cursor += line.len();
    }
    None
}

/// A line (with its line ending) whose content is exactly `delimiter`, with
/// optional trailing spaces/tabs.
fn is_delimiter(line: &str, delimiter: &str) -> bool {
    let line = line_content(line);
    let Some(rest) = line.strip_prefix(delimiter) else {
        return false;
    };
    rest.chars().all(|ch| ch == ' ' || ch == '\t')
}

fn is_closing_delimiter(line: &str) -> bool {
    is_delimiter(line, "---") || is_delimiter(line, "...")
}

fn line_content(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

fn starts_indented(line: &str) -> bool {
    line.starts_with(' ') || line.starts_with('\t')
}

/// Parse the two displayed fields from the YAML mapping source.
fn parse_metadata(source: &str) -> DocumentMetadata {
    let lines: Vec<&str> = source
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    let mut metadata = DocumentMetadata::default();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || starts_indented(line) {
            index += 1;
            continue;
        }
        let Some((field, rest)) = line.split_once(':') else {
            index += 1;
            continue;
        };
        let key = field.trim();
        // Continuation lines of this top-level entry: indented lines and blank
        // lines. The next unindented line starts the next key.
        let start = index + 1;
        let mut end = start;
        while end < lines.len() {
            let next = lines[end];
            if next.trim().is_empty() || starts_indented(next) {
                end += 1;
            } else {
                break;
            }
        }
        if key == "name" || key == "description" {
            let value = parse_scalar(rest, &lines[start..end]);
            let value = value.trim().to_string();
            if !value.is_empty() {
                match key {
                    "name" if metadata.name.is_none() => metadata.name = Some(value),
                    "description" if metadata.description.is_none() => {
                        metadata.description = Some(value)
                    }
                    _ => {}
                }
            }
        }
        index = end;
    }
    metadata
}

/// Parse one scalar value from the text after its `key:` and its indented
/// continuation lines.
fn parse_scalar(first: &str, continuation: &[&str]) -> String {
    let first = first.trim();
    if let Some((style, chomp, indent)) = block_scalar_header(first) {
        return parse_block_scalar(style, chomp, indent, continuation);
    }
    if let Some(quote) = first.chars().next().filter(|ch| *ch == '\'' || *ch == '"') {
        return parse_quoted_scalar(quote, first, continuation);
    }
    parse_plain_scalar(first, continuation)
}

/// A block scalar header (`|`, `>`, optionally with chomping `+`/`-` and an
/// indentation digit, in either order, followed by whitespace or a comment).
fn block_scalar_header(first: &str) -> Option<(char, char, Option<usize>)> {
    let mut chars = first.chars();
    let style = chars.next()?;
    if style != '|' && style != '>' {
        return None;
    }
    let mut chomp = ' ';
    let mut indent = None;
    for ch in chars {
        match ch {
            '+' | '-' if chomp == ' ' => chomp = ch,
            '1'..='9' if indent.is_none() => indent = ch.to_digit(10).map(|n| n as usize),
            ' ' | '\t' => break,
            '#' => break,
            _ => return None,
        }
    }
    Some((style, chomp, indent))
}

fn parse_block_scalar(
    style: char,
    chomp: char,
    indent: Option<usize>,
    continuation: &[&str],
) -> String {
    let mut lines: Vec<String> = continuation
        .iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    let Some(first_non_empty) = lines.iter().position(|line| !line.trim().is_empty()) else {
        return String::new();
    };
    let indent = indent.unwrap_or_else(|| {
        lines[first_non_empty]
            .chars()
            .take_while(|ch| *ch == ' ')
            .count()
    });
    let content: Vec<String> = lines
        .into_iter()
        .map(|line| {
            let mut stripped = line.as_str();
            let mut removed = 0;
            while removed < indent && stripped.starts_with(' ') {
                stripped = &stripped[1..];
                removed += 1;
            }
            stripped.to_string()
        })
        .collect();
    let mut out = if style == '|' {
        content.join("\n")
    } else {
        fold_block_lines(&content)
    };
    match chomp {
        '-' => {
            while out.ends_with('\n') {
                out.pop();
            }
        }
        '+' => {}
        _ => {
            while out.ends_with('\n') {
                out.pop();
            }
        }
    }
    out.trim_end().to_string()
}

/// YAML folded block scalar: single line breaks between prose lines become
/// spaces; blank lines separate paragraphs; more-indented lines keep their
/// line breaks.
fn fold_block_lines(lines: &[String]) -> String {
    let mut out = String::new();
    let mut pending_blanks = 0usize;
    let mut previous: Option<&str> = None;
    for line in lines {
        if line.trim().is_empty() {
            pending_blanks += 1;
            continue;
        }
        let more_indented = line.starts_with(' ') || line.starts_with('\t');
        let previous_indented =
            previous.is_some_and(|prev| prev.starts_with(' ') || prev.starts_with('\t'));
        if previous.is_some() {
            if pending_blanks > 0 {
                for _ in 0..pending_blanks {
                    out.push('\n');
                }
            } else if more_indented || previous_indented {
                out.push('\n');
            } else {
                out.push(' ');
            }
        }
        out.push_str(line);
        previous = Some(line);
        pending_blanks = 0;
    }
    if pending_blanks > 0 {
        for _ in 0..pending_blanks {
            out.push('\n');
        }
    }
    out
}

fn parse_quoted_scalar(quote: char, first: &str, continuation: &[&str]) -> String {
    let mut raw = String::new();
    raw.push_str(first);
    for line in continuation {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let line = line.trim();
        if line.is_empty() {
            raw.push_str("\n\n");
        } else {
            raw.push('\n');
            raw.push_str(line);
        }
    }
    let raw = fold_flow_breaks(&raw);
    let mut chars = raw.chars();
    // Skip the opening quote.
    chars.next();
    let mut out = String::new();
    if quote == '\'' {
        let mut closed = false;
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if let Some('\'') = chars.clone().next() {
                    chars.next();
                    out.push('\'');
                } else {
                    closed = true;
                    break;
                }
            } else {
                out.push(ch);
            }
        }
        let _ = closed;
    } else {
        while let Some(ch) = chars.next() {
            match ch {
                '"' => break,
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('0') => out.push('\0'),
                    Some('b') => out.push('\u{0008}'),
                    Some('f') => out.push('\u{000c}'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some(' ') => out.push(' '),
                    Some('\n') => {}
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if let Some(ch) =
                            u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                        {
                            out.push(ch);
                        }
                    }
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                },
                other => out.push(other),
            }
        }
    }
    out.trim_end().to_string()
}

fn parse_plain_scalar(first: &str, continuation: &[&str]) -> String {
    let first = strip_plain_comment(first).trim();
    let mut raw = String::new();
    raw.push_str(first);
    for line in continuation {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let line = strip_plain_comment(line).trim();
        if line.is_empty() {
            raw.push_str("\n\n");
        } else {
            raw.push('\n');
            raw.push_str(line);
        }
    }
    fold_flow_breaks(&raw).trim().to_string()
}

/// Remove a YAML comment from a plain (unquoted) scalar. A `#` only starts a
/// comment at the start of the value or after whitespace.
fn strip_plain_comment(value: &str) -> &str {
    let mut previous_whitespace = true;
    for (index, ch) in value.char_indices() {
        if ch == '#' && previous_whitespace {
            return &value[..index];
        }
        previous_whitespace = ch == ' ' || ch == '\t';
    }
    value
}

/// Fold the physical line breaks of a multiline flow scalar: one break between
/// prose lines becomes a space, a blank line becomes a newline.
fn fold_flow_breaks(raw: &str) -> String {
    let chars: Vec<char> = raw.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\n' {
            let mut breaks = 0usize;
            while index < chars.len()
                && (chars[index] == '\n' || chars[index] == ' ' || chars[index] == '\t')
            {
                if chars[index] == '\n' {
                    breaks += 1;
                }
                index += 1;
            }
            if breaks <= 1 {
                out.push(' ');
            } else {
                for _ in 0..(breaks - 1) {
                    out.push('\n');
                }
            }
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MCP_APP: &str = include_str!("../assets/bundled/skills/mcp-app-development/SKILL.md");

    #[test]
    fn parses_the_bundled_mcp_app_skill_and_hides_ui_metadata() {
        let parsed = parse_document(MCP_APP);
        assert_eq!(parsed.metadata.name.as_deref(), Some("mcp-app-development"));
        let description = parsed.metadata.description.as_deref().unwrap_or_default();
        assert!(description.starts_with("Build, package and debug MCP Apps for Octomus:"));
        assert!(description.contains("debugging an app that does not render."));
        assert!(
            parsed
                .body
                .trim_start()
                .starts_with("# Developing MCP Apps"),
            "body starts after the block: {:?}",
            &parsed.body[..parsed.body.len().min(40)]
        );
        assert!(!parsed.body.contains("metadata:"));
        assert!(!parsed.body.contains("icon: plug"));
        assert!(!parsed.body.contains("disable-slash-command"));
        assert!(!description.contains("metadata"));
    }

    #[test]
    fn parses_single_and_double_quoted_scalars() {
        let single =
            "---\nname: 'quoted'\ndescription: 'It''s folded: with # marks'\n---\n\nBody\n";
        let parsed = parse_document(single);
        assert_eq!(parsed.metadata.name.as_deref(), Some("quoted"));
        assert_eq!(
            parsed.metadata.description.as_deref(),
            Some("It's folded: with # marks")
        );
        assert_eq!(parsed.body.trim(), "Body");

        let double = "---\nname: \"quoted\"\ndescription: \"Line one\\nLine \\\"two\\\" \\u2713\"\n---\nBody";
        let parsed = parse_document(double);
        assert_eq!(parsed.metadata.name.as_deref(), Some("quoted"));
        assert_eq!(
            parsed.metadata.description.as_deref(),
            Some("Line one\nLine \"two\" \u{2713}")
        );
        assert_eq!(parsed.body, "Body");
    }

    #[test]
    fn parses_folded_literal_and_multiline_plain_descriptions() {
        let folded = "---\nname: folded\ndescription: >-\n  First line of the\n  folded description.\n\n  Second paragraph.\nmetadata:\n  icon: plug\n  summary: Not shown\ndisable-slash-command: true\n---\n# Body\n";
        let parsed = parse_document(folded);
        assert_eq!(
            parsed.metadata.description.as_deref(),
            Some("First line of the folded description.\nSecond paragraph.")
        );
        assert_eq!(parsed.body.trim_start(), "# Body\n");

        let literal = "---\nname: literal\ndescription: |\n  line one\n  line two\n---\nBody";
        let parsed = parse_document(literal);
        assert_eq!(
            parsed.metadata.description.as_deref(),
            Some("line one\nline two")
        );

        let plain = "---\nname: plain\ndescription: first line\n  continues here\n---\nBody";
        let parsed = parse_document(plain);
        assert_eq!(
            parsed.metadata.description.as_deref(),
            Some("first line continues here")
        );
    }

    #[test]
    fn missing_or_malformed_front_matter_falls_back_gracefully() {
        let no_block = "# Just markdown\n\nNo front matter.\n";
        let parsed = parse_document(no_block);
        assert!(parsed.metadata.is_empty());
        assert_eq!(parsed.body, no_block);

        let unterminated = "---\nname: unclosed\n# still markdown\n";
        let parsed = parse_document(unterminated);
        assert!(parsed.metadata.is_empty());
        assert_eq!(parsed.body, unterminated);

        let partial = "---\nname: only-name\nmetadata:\n  icon: plug\n---\n# Body";
        let parsed = parse_document(partial);
        assert_eq!(parsed.metadata.name.as_deref(), Some("only-name"));
        assert_eq!(parsed.metadata.description, None);
        assert_eq!(parsed.body, "# Body");

        let malformed_quote = "---\nname: \"broken\ndescription: 'also broken\n---\nBody";
        let parsed = parse_document(malformed_quote);
        assert_eq!(parsed.metadata.name.as_deref(), Some("broken"));
        assert_eq!(parsed.metadata.description.as_deref(), Some("also broken"));
        assert_eq!(parsed.body, "Body");

        let empty = "---\n---\n# Body";
        let parsed = parse_document(empty);
        assert!(parsed.metadata.is_empty());
        assert_eq!(parsed.body, "# Body");
    }

    #[test]
    fn a_delimiter_pair_after_leading_content_is_markdown_not_front_matter() {
        for text in [
            "\n---\nname: x\n---\nBody",
            "Intro\n\n---\nname: x\n---\nBody",
            " ---\nname: x\n---\nBody",
            "---\nname: x\n----\nBody",
        ] {
            let parsed = parse_document(text);
            assert!(parsed.metadata.is_empty(), "{text:?}");
            assert_eq!(parsed.body, text, "{text:?}");
        }
        let with_dots =
            "\u{feff}---\r\nname: x\r\ndescription: >-\r\n  hello\r\n  world\r\n...\r\nBody";
        let parsed = parse_document(with_dots);
        assert_eq!(parsed.metadata.name.as_deref(), Some("x"));
        assert_eq!(parsed.metadata.description.as_deref(), Some("hello world"));
        assert_eq!(parsed.body, "Body");
    }
}
