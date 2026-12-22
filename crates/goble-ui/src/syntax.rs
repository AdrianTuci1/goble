//! Syntax highlighting for code the transcript shows.
//!
//! One entry point, [`highlight`], turns `(text, language)` into the styled runs
//! the renderer already paints ([`TextSpan`]) — there is no second text model.
//! `language` is a markdown fence info string, a language token, a file
//! extension or a file path, so a fenced block, a file read and a command all
//! resolve through the same call.
//!
//! The grammars are bat's, through `two-face`, and the regex engine is syntect's
//! Oniguruma backend — about 2.6x faster than the pure-Rust one on a large file,
//! which is what keeps a review's colouring off the frame. The theme is
//! grok-build's own Grok Night, extracted from the harness and loaded from
//! `assets/themes`, so the same file reads alike in both. Only syntect's
//! foreground survives — its background is dropped, the way grok-build's
//! `syntect_to_ratatui_fg` keeps the colour and the modifiers and nothing else.

use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::OnceLock;

use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, FontStyle, Theme, ThemeItem, ThemeSet};
use syntect::parsing::{Scope, SyntaxSet};
use syntect::util::LinesWithEndings;

use crate::color::ColorU;
use crate::elements::TextSpan;
use crate::platform::text_atlas::FontWeight;
use crate::theme::FontFamily;

/// GrokBuild's own night theme, byte for byte, so a file coloured here and the
/// same file coloured in the harness read alike. The grammars are bat's and the
/// engine is syntect, which is what the harness uses too.
const THEME_FILE: &[u8] = include_bytes!("../assets/themes/grok-night.tmTheme");

/// The vendored theme a missing function scope is filled from. It is the same
/// Grok Night data the highlighter already ships; this is the fallback source,
/// not a second highlighter.
const FUNCTION_FALLBACK_THEME_FILE: &[u8] = include_bytes!("../assets/themes/grok-night.tmTheme");

struct Syntaxes {
    syntax_set: SyntaxSet,
    theme: Theme,
}

fn load_theme(bytes: &[u8]) -> Theme {
    ThemeSet::load_from_reader(&mut Cursor::new(bytes)).expect("a bundled syntax theme must parse")
}

/// Whether a selector names a function's own scope rather than a broad
/// container (`source.rust`) that merely encloses one.
fn scope_is_function(scope: Scope) -> bool {
    let name = scope.to_string();
    [
        "entity.name.function",
        "support.function",
        "variable.function",
    ]
    .iter()
    .any(|function| name == *function || name.starts_with(&format!("{function}.")))
}

fn selector_is_function(selector: &syntect::highlighting::ScopeSelector) -> bool {
    selector
        .path
        .scopes
        .iter()
        .any(|scope| scope_is_function(*scope))
}

fn item_styles_function(item: &ThemeItem) -> bool {
    item.style.foreground.is_some() && item.scope.selectors.iter().any(selector_is_function)
}

/// The theme's Function Definition rule, looked up by scope rather than by the
/// display name so a renamed item still resolves.
fn function_theme_item(theme: &Theme) -> Option<&ThemeItem> {
    theme.scopes.iter().find(|item| item_styles_function(item))
}

/// The foreground of the theme's Function Definition rule: the item whose
/// selector is exactly `entity.name.function`, not a language-specific rule
/// that merely mentions a function scope in a longer selector.
fn function_definition_foreground(theme: &Theme) -> Option<Color> {
    theme.scopes.iter().find_map(|item| {
        let declaration = item.scope.selectors.iter().any(|selector| {
            selector.path.scopes.len() == 1
                && selector.path.scopes[0].to_string() == "entity.name.function"
        });
        declaration.then_some(item.style.foreground).flatten()
    })
}

/// Give every function scope the Function Definition foreground.
///
/// The vendored Grok Night theme has a single Function Definition colour for
/// declarations, but its separate Support Function rule paints a Rust or
/// Python call cyan. The review and chat code surfaces read function
/// declarations and calls as the same kind of token, so every selector that
/// names a function scope is moved — unchanged otherwise — onto the declaration
/// colour. No colour is invented here: the foreground is the one the vendored
/// theme already uses for a function.
fn with_single_function_colour(mut theme: Theme) -> Theme {
    let Some(colour) = function_definition_foreground(&theme) else {
        return theme;
    };
    let mut function_rules = Vec::new();
    for item in &mut theme.scopes {
        let selectors = std::mem::take(&mut item.scope.selectors);
        let (function, other): (Vec<_>, Vec<_>) = selectors
            .into_iter()
            .partition(|selector| selector_is_function(selector));
        item.scope.selectors = other;
        for selector in function {
            let mut rule = item.clone();
            rule.scope.selectors = vec![selector];
            rule.style.foreground = Some(colour);
            function_rules.push(rule);
        }
    }
    theme.scopes.retain(|item| !item.scope.selectors.is_empty());
    theme.scopes.extend(function_rules);
    theme
}

fn theme_styles_function_scope(theme: &Theme) -> bool {
    function_theme_item(theme).is_some()
}

/// Fill a theme that has no Function Definition scope from the vendored theme
/// data. Every rule that names a function scope — `entity.name.function` and
/// `support.function` included — is copied as a real `ThemeItem`, so syntect
/// applies it through the same selector engine as every other scope; no parser
/// or scope list is invented here.
fn with_function_scope_fallback(mut theme: Theme, fallback: &Theme) -> Theme {
    if !theme_styles_function_scope(&theme) {
        theme.scopes.extend(
            fallback
                .scopes
                .iter()
                .filter(|item| item_styles_function(item))
                .cloned(),
        );
    }
    theme
}

/// The grammar set and theme, built once per process. Loading bat's grammar
/// dump is the expensive part, so it is shared rather than rebuilt per frame.
fn syntaxes() -> &'static Syntaxes {
    static SYNTAXES: OnceLock<Syntaxes> = OnceLock::new();
    SYNTAXES.get_or_init(|| {
        let theme = load_theme(THEME_FILE);
        let fallback = load_theme(FUNCTION_FALLBACK_THEME_FILE);
        let theme = with_function_scope_fallback(theme, &fallback);
        Syntaxes {
            syntax_set: two_face::syntax::extra_newlines(),
            theme: with_single_function_colour(theme),
        }
    })
}

/// One highlighted line: the styled runs that compose it. It is the same
/// `Vec<TextSpan>` a paragraph is painted from, so code and prose share one
/// text model.
pub type HighlightedLine = Vec<TextSpan>;

/// One highlighted run without the render-only callback a [`TextSpan`] carries.
/// A [`TextSpan`] is not `Send`, so a background highlighter produces these and
/// the UI thread turns them into spans with [`spans_to_lines`]. Everything here
/// is plain data, which is what lets a large file be coloured off the frame
/// that reads it.
#[derive(Clone, Debug)]
pub struct HighlightSpan {
    pub text: String,
    pub color: ColorU,
    pub bold: bool,
    pub italic: bool,
}

/// A whole file's runs, line by line, in the form a worker can send back.
pub type HighlightedSpans = Vec<Vec<HighlightSpan>>;

/// Turn `text` into styled runs for `language` — the one entry point for code
/// colouring.
///
/// `language` may be a markdown fence info string (`"rust"`, `"rust,ignore"`), a
/// language token (`"bash"`), a file extension (`"rs"`, `"sh"`) or a file path
/// (`"src/main.rs"`, which resolves by its extension).
///
/// Returns `None`, rather than a partial or panicking result, when the language
/// cannot be resolved or the highlighter fails, so the caller keeps drawing the
/// text plain. Every run is mono and carries a foreground colour plus
/// bold/italic; syntect's background is dropped.
pub fn highlight(text: &str, language: &str) -> Option<Vec<HighlightedLine>> {
    highlight_spans(text, language).map(|lines| spans_to_lines(&lines))
}

/// The bounds of the per-thread highlight memo: a small number of drawn
/// blocks, each no larger than a code card/excerpt, with a total byte ceiling
/// so a long conversation cannot grow the memo without limit. A block past
/// [`HIGHLIGHT_MEMO_MAX_BYTES`] is coloured without being kept.
const HIGHLIGHT_MEMO_ENTRIES: usize = 64;
const HIGHLIGHT_MEMO_MAX_BYTES: usize = 64 * 1024;
const HIGHLIGHT_MEMO_MAX_TOTAL_BYTES: usize = 512 * 1024;

struct HighlightMemoEntry {
    language: String,
    text: String,
    runs: Rc<Vec<HighlightedLine>>,
}

impl HighlightMemoEntry {
    fn bytes(&self) -> usize {
        self.text.len()
    }
}

struct HighlightMemo {
    entries: Vec<HighlightMemoEntry>,
    bytes: usize,
    hits: u64,
    misses: u64,
}

impl Default for HighlightMemo {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            bytes: 0,
            hits: 0,
            misses: 0,
        }
    }
}

thread_local! {
    /// The drawn blocks highlighted on this thread, keyed by language and
    /// text. The tree is rebuilt every frame, so a code card, a tool diff or a
    /// terminal command would otherwise be tokenised again on each frame; the
    /// runs are shared (`Rc`) so a hit costs no allocation. No lock, no worker.
    static HIGHLIGHT_MEMO: RefCell<HighlightMemo> = RefCell::new(HighlightMemo::default());
}

/// A snapshot of the per-thread highlight memo, for tests and benchmarks.
/// Counters are per thread; `hits` are reused colourings and `misses` are
/// actual syntax parses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HighlightCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub entries: usize,
    pub bytes: usize,
}

/// The current thread's highlight memo counters and size.
pub fn highlight_cache_stats() -> HighlightCacheStats {
    HIGHLIGHT_MEMO.with(|memo| {
        let memo = memo.borrow();
        HighlightCacheStats {
            hits: memo.hits,
            misses: memo.misses,
            entries: memo.entries.len(),
            bytes: memo.bytes,
        }
    })
}

/// Clear the current thread's highlight memo and its counters. Used by tests
/// to measure one render in isolation; the app keeps the memo for the thread's
/// lifetime.
pub fn clear_highlight_cache() {
    HIGHLIGHT_MEMO.with(|memo| *memo.borrow_mut() = HighlightMemo::default());
}

/// [`highlight`] with a bounded per-thread memo, returning the shared runs so
/// an unchanged card, diff side or terminal command reuses its colouring
/// instead of parsing the text again. Output is identical to [`highlight`];
/// the cache is keyed by the exact language string and text, so two different
/// documents never alias.
pub fn highlight_shared(text: &str, language: &str) -> Option<Rc<Vec<HighlightedLine>>> {
    if text.len() <= HIGHLIGHT_MEMO_MAX_BYTES {
        let hit = HIGHLIGHT_MEMO.with(|memo| {
            let mut memo = memo.borrow_mut();
            if let Some(index) = memo
                .entries
                .iter()
                .position(|entry| entry.language == language && entry.text == text)
            {
                memo.hits += 1;
                Some(Rc::clone(&memo.entries[index].runs))
            } else {
                memo.misses += 1;
                None
            }
        });
        if let Some(runs) = hit {
            return Some(runs);
        }
    } else {
        HIGHLIGHT_MEMO.with(|memo| memo.borrow_mut().misses += 1);
    }

    let runs = Rc::new(highlight(text, language)?);
    if text.len() <= HIGHLIGHT_MEMO_MAX_BYTES {
        HIGHLIGHT_MEMO.with(|memo| {
            let mut memo = memo.borrow_mut();
            while memo.entries.len() >= HIGHLIGHT_MEMO_ENTRIES
                || memo.bytes + text.len() > HIGHLIGHT_MEMO_MAX_TOTAL_BYTES
            {
                if memo.entries.is_empty() {
                    break;
                }
                let removed = memo.entries.remove(0);
                memo.bytes = memo.bytes.saturating_sub(removed.bytes());
            }
            memo.entries.push(HighlightMemoEntry {
                language: language.to_string(),
                text: text.to_string(),
                runs: Rc::clone(&runs),
            });
            memo.bytes += text.len();
        });
    }
    Some(runs)
}

/// The same colouring as [`highlight`], in a form a worker thread can build and
/// send: no callbacks, no `Rc`. A host that reads a large file off the frame
/// uses this and converts the answer with [`spans_to_lines`].
pub fn highlight_spans(text: &str, language: &str) -> Option<HighlightedSpans> {
    let syntaxes = syntaxes();
    let token = language_token(language)?;
    let syntax = syntaxes.syntax_set.find_syntax_by_token(token)?;
    let mut highlighter = HighlightLines::new(syntax, &syntaxes.theme);
    let mut lines = Vec::new();
    for line in LinesWithEndings::from(text) {
        let styled = highlighter
            .highlight_line(line, &syntaxes.syntax_set)
            .ok()?;
        let mut spans = Vec::new();
        for (style, text) in styled {
            let text = text.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                continue;
            }
            spans.push(HighlightSpan {
                text: text.to_string(),
                color: ColorU::new(
                    style.foreground.r,
                    style.foreground.g,
                    style.foreground.b,
                    style.foreground.a,
                ),
                bold: style.font_style.contains(FontStyle::BOLD),
                italic: style.font_style.contains(FontStyle::ITALIC),
            });
        }
        lines.push(spans);
    }
    Some(lines)
}

/// Turn a worker's plain runs into the spans the text model paints.
pub fn spans_to_lines(spans: &HighlightedSpans) -> Vec<HighlightedLine> {
    spans
        .iter()
        .map(|line| {
            line.iter()
                .map(|span| {
                    let mut out = TextSpan::plain(span.text.clone())
                        .with_family(FontFamily::Mono)
                        .with_color(span.color);
                    if span.bold {
                        out = out.with_weight(FontWeight::Bold);
                    }
                    if span.italic {
                        out = out.with_italic(true);
                    }
                    out
                })
                .collect()
        })
        .collect()
}

/// The lookup key a language string resolves through. A fence info string may
/// carry extra comma- or space-separated words (`rust,ignore`); a path is looked
/// up by its extension.
fn language_token(language: &str) -> Option<&str> {
    let language = language.trim();
    // A path can contain spaces (e.g. a project folder like `Acme Storefront`):
    // take its extension before splitting a comma/space language list.
    if language.contains('/') || language.contains('.') {
        if let Some(extension) = std::path::Path::new(language)
            .extension()
            .and_then(|e| e.to_str())
        {
            return Some(extension);
        }
    }
    let token = language
        .split(|c: char| c.is_whitespace() || c == ',')
        .next()
        .unwrap_or("");
    if token.is_empty() {
        return None;
    }
    if token.contains('/') || token.contains('.') {
        if let Some(extension) = std::path::Path::new(token)
            .extension()
            .and_then(|e| e.to_str())
        {
            return Some(extension);
        }
    }
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn colours(lines: &[HighlightedLine]) -> HashSet<ColorU> {
        lines.iter().flatten().map(|span| span.color).collect()
    }

    #[test]
    fn a_rust_snippet_comes_out_multi_coloured() {
        let lines = highlight("fn main() {\n    let x = 1;\n}", "rust").expect("rust must resolve");
        let colours = colours(&lines);
        assert!(
            colours.len() > 1,
            "a Rust snippet must be more than one colour, got {colours:?}"
        );
        assert!(
            lines
                .iter()
                .flatten()
                .all(|span| span.family == FontFamily::Mono),
            "every highlighted run must be mono"
        );
        assert!(
            lines.iter().flatten().all(|span| span.background.is_none()),
            "syntect's background must be dropped"
        );
    }

    #[test]
    fn a_shell_command_comes_out_multi_coloured() {
        let lines =
            highlight("cargo test -p goble-ui -- --nocapture", "bash").expect("bash must resolve");
        let colours = colours(&lines);
        assert!(
            colours.len() > 1,
            "a shell command must be more than one colour, got {colours:?}"
        );
    }

    #[test]
    fn a_file_path_with_spaces_resolves_by_its_extension() {
        let path = "/tmp/Acme Storefront/src/checkout/order-totals.ts";
        let lines = highlight("export function orderTotal(items: LineItem[]) {\n  const base = subtotal(items);\n}", path)
            .expect("a project path containing spaces still resolves by extension");
        let colours = colours(&lines);
        assert!(
            colours.len() > 1,
            "the diff text is multi-coloured, got {colours:?}"
        );
    }

    #[test]
    fn an_unknown_language_falls_back_to_plain() {
        assert!(highlight("fn main() {\n    let x = 1;\n}", "not-a-language").is_none());
        assert!(highlight("fn main() {}", "").is_none());
    }

    #[test]
    fn a_file_path_resolves_by_its_extension() {
        assert!(highlight("fn main() {}", "src/main.rs").is_some());
        assert!(highlight("set -e", "deploy/run.sh").is_some());
        // The app's own configuration file is opened in a pane and drawn from
        // this call, so its path has to resolve like any other.
        let config = highlight("model = \"gpt-4o\"\n", "~/.goble/config.toml")
            .expect("config.toml resolves as TOML");
        let colours: HashSet<ColorU> = colours(&config);
        assert!(
            colours.len() > 1,
            "a TOML key and its string are not one colour, got {colours:?}"
        );
    }

    #[test]
    fn a_fence_info_string_resolves_its_first_token() {
        assert!(highlight("fn main() {}", "rust,ignore").is_some());
    }

    /// The harness's theme, not a lookalike: a doc comment, a keyword and a
    /// string come out in Grok Night's own colours, so a file read here and the
    /// same file read in grok-build agree.
    #[test]
    fn the_theme_is_grok_builds_own_night_theme() {
        let lines = highlight("/// note\nfn main() { let s = \"hi\"; }", "rust")
            .expect("rust must resolve");
        let spans: Vec<&TextSpan> = lines.iter().flatten().collect();
        let colour_of = |text: &str| {
            spans
                .iter()
                .find(|span| span.text == text)
                .map(|span| span.color)
        };
        // The doc comment is split into `///` and ` note`; both are its colour.
        let comment: Vec<&TextSpan> = spans
            .iter()
            .copied()
            .filter(|span| span.text.starts_with("///") || span.text == " note")
            .collect();
        assert!(!comment.is_empty(), "the doc comment is drawn");
        assert!(
            comment
                .iter()
                .all(|span| span.color == ColorU::new(0x51, 0x59, 0x7d, 0xff)),
            "the doc comment wears Grok Night's comment colour"
        );
        assert_eq!(
            colour_of("fn"),
            Some(ColorU::new(0xbb, 0x9a, 0xf7, 0xff)),
            "the function keyword wears its keyword colour"
        );
        assert_eq!(
            colour_of("hi"),
            Some(ColorU::new(0x9e, 0xce, 0x6a, 0xff)),
            "the string's text wears its string colour"
        );
    }

    fn runs_signature(lines: &[HighlightedLine]) -> Vec<(String, ColorU, bool, bool)> {
        lines
            .iter()
            .flatten()
            .map(|span| {
                (
                    span.text.clone(),
                    span.color,
                    span.weight == FontWeight::Bold,
                    span.italic,
                )
            })
            .collect()
    }

    #[test]
    fn shared_highlights_reuse_the_same_runs_and_keep_the_uncached_output() {
        clear_highlight_cache();
        let source = "fn cached_highlight() -> u32 {\n    let value = 42;\n    value\n}";
        let first = highlight_shared(source, "rust").expect("rust resolves");
        let stats = highlight_cache_stats();
        assert_eq!((stats.hits, stats.misses, stats.entries), (0, 1, 1));
        let second = highlight_shared(source, "rust").expect("rust resolves");
        assert!(
            Rc::ptr_eq(&first, &second),
            "the second call hands back the same shared runs, not a re-parse"
        );
        let stats = highlight_cache_stats();
        assert_eq!((stats.hits, stats.misses), (1, 1));

        let expected = highlight(source, "rust").expect("rust resolves");
        assert_eq!(
            runs_signature(&first),
            runs_signature(&expected),
            "the cached colouring is identical to the uncached highlighter"
        );

        // A different language is a different key: it misses and parses.
        let _ = highlight_shared(source, "python");
        assert_eq!(highlight_cache_stats().misses, 2);

        // A block past the per-entry cap is coloured without being retained.
        let before = highlight_cache_stats();
        let oversized = format!(
            "fn big() {{\n{}\n}}",
            "let x = 1;\n".repeat(6000)
        );
        assert!(oversized.len() > HIGHLIGHT_MEMO_MAX_BYTES);
        let _ = highlight_shared(&oversized, "rust").expect("rust resolves");
        let after = highlight_cache_stats();
        assert_eq!(after.entries, before.entries, "oversized block is not kept");
        assert_eq!(after.misses, before.misses + 1);

        // The entry and byte caps bound repeated unique blocks.
        for index in 0..HIGHLIGHT_MEMO_ENTRIES + 4 {
            let unique = format!("fn bounded_{index}() -> u32 {{ {index} }}");
            let _ = highlight_shared(&unique, "rust");
        }
        let stats = highlight_cache_stats();
        assert!(
            stats.entries <= HIGHLIGHT_MEMO_ENTRIES,
            "the memo holds at most {} entries, got {}",
            HIGHLIGHT_MEMO_ENTRIES,
            stats.entries
        );
        assert!(
            stats.bytes <= HIGHLIGHT_MEMO_MAX_TOTAL_BYTES,
            "the memo holds at most {} bytes, got {}",
            HIGHLIGHT_MEMO_MAX_TOTAL_BYTES,
            stats.bytes
        );
    }
}

#[cfg(test)]
mod function_scope_tests {
    use super::*;

    fn foreground(item: &ThemeItem) -> ColorU {
        let color = item
            .style
            .foreground
            .expect("a function theme item carries a foreground");
        ColorU::new(color.r, color.g, color.b, color.a)
    }

    /// The function's own name is a distinct scope from the `fn`/`def`
    /// keyword and the call punctuation. Its colour is Grok Night's Function
    /// Definition rule (`#7aa2f7`), for every grammar the review opens.
    #[test]
    fn function_names_use_the_themes_function_definition_colour() {
        let rust = highlight(
            "fn build_panes(state: &State) -> Vec<Pane> {",
            "src/panes.rs",
        )
        .expect("Rust resolves through the path");
        let typescript = highlight(
            "export function buildPanes(state: State): Pane[] {",
            "src/panes.ts",
        )
        .expect("TypeScript resolves through the path");
        let python = highlight("def build_panes(state):", "src/panes.py")
            .expect("Python resolves through the path");
        for (language, lines, name) in [
            ("Rust", rust, "build_panes"),
            ("TypeScript", typescript, "buildPanes"),
            ("Python", python, "build_panes"),
        ] {
            let function = lines
                .iter()
                .flatten()
                .find(|span| span.text == name)
                .unwrap_or_else(|| panic!("{language} names the function"));
            assert_eq!(
                function.color,
                ColorU::new(0x7a, 0xa2, 0xf7, 0xff),
                "{language} function names take the theme Function Definition colour"
            );
        }
    }

    /// Calls are the same kind of token as declarations: Rust's grammar scopes
    /// a call as `support.function` and would otherwise wear the theme's
    /// separate cyan Support Function colour. The review contract is one
    /// function colour for both, taken from the vendored theme.
    #[test]
    fn function_calls_use_the_same_function_definition_colour() {
        let cases: [(&str, &str, &str, &[&str]); 4] = [
            (
                "Rust",
                "fn run() {\n    collect_panes(state);\n    layout_panes(&panes);\n}",
                "src/panes.rs",
                &["collect_panes", "layout_panes"],
            ),
            (
                "TypeScript",
                "export function run(state: State) {\n  return buildPanes(state);\n}",
                "src/panes.ts",
                &["buildPanes"],
            ),
            (
                "TSX",
                "export function Panes({ state }: Props) {\n  return <Row render={layoutPanes(state)} />;\n}",
                "src/Panes.tsx",
                &["layoutPanes"],
            ),
            (
                "Python",
                "def run(state):\n    return collect_panes(state)\n",
                "src/panes.py",
                &["collect_panes"],
            ),
        ];
        for (language, source, path, calls) in cases {
            let lines = highlight(source, path)
                .unwrap_or_else(|| panic!("{language} resolves through {path}"));
            for call in calls {
                let span = lines
                    .iter()
                    .flatten()
                    .find(|span| span.text == *call)
                    .unwrap_or_else(|| panic!("{language} draws the call {call}"));
                assert_eq!(
                    span.color,
                    ColorU::new(0x7a, 0xa2, 0xf7, 0xff),
                    "{language} call {call} takes the Function Definition colour"
                );
            }
        }
    }

    #[test]
    fn the_active_theme_has_a_function_scope() {
        assert!(
            theme_styles_function_scope(&syntaxes().theme),
            "the vendored active theme styles function names"
        );
    }

    /// A theme that names no function scope still colours function names: the
    /// rule is copied from the vendored Grok Night data, through syntect's own
    /// selector engine, not from a new parser or a hard-coded UI colour.
    #[test]
    fn a_theme_without_a_function_scope_gets_the_vendored_function_colour() {
        let fallback = load_theme(FUNCTION_FALLBACK_THEME_FILE);
        let expected =
            foreground(function_theme_item(&fallback).expect("Grok Night styles a function scope"));
        let mut stripped = fallback.clone();
        stripped.scopes.retain(|item| !item_styles_function(item));
        assert!(
            !theme_styles_function_scope(&stripped),
            "the stripped fixture must actually lack a function scope"
        );

        let filled = with_function_scope_fallback(stripped, &fallback);
        let actual =
            foreground(function_theme_item(&filled).expect("the fallback adds the function scope"));
        assert_eq!(
            actual, expected,
            "the missing scope is filled with Grok Night's Function Definition colour"
        );
        for scope in ["entity.name.function", "support.function"] {
            assert!(
                filled.scopes.iter().any(|item| {
                    item.style.foreground.is_some()
                        && item.scope.selectors.iter().any(|selector| {
                            selector
                                .path
                                .scopes
                                .iter()
                                .any(|path| path.to_string() == scope)
                        })
                }),
                "the vendored fallback fills {scope}"
            );
        }
    }
}
