//! A fenced code block in the chat transcript.
//!
//! The block is one framed card: a header row that names the fence's language
//! and carries the two block controls, a 1 px seam under that row, and the code
//! body. The body is the same [`Code`] element the diff and file views paint,
//! coloured through [`crate::syntax::highlight`], so a fence and the file it
//! quotes read alike. A long line keeps its indentation and its columns: the
//! body is one horizontal viewport, never a wrapped paragraph.

use std::cell::RefCell;
use std::rc::Rc;

use super::super::chat_content::ChatAction;
use crate::elements::chat_typography;
use crate::elements::{
    AppContext, Axis, Border, Code, ConstrainedBox, Container, CrossAxisAlignment, Divider,
    EdgeInsets, Element, Expanded, Flex, Icon, MainAxisAlignment, MainAxisSize, Padding,
    ScrollState, Scrollable, SelectableText, Text, Tooltip, TopbarButton,
};
use crate::theme::{ColorToken, FontFamily};

/// The header row's fixed height: a 22 px control inside 4 px top/bottom.
const HEADER_HEIGHT: f32 = 30.0;
/// The header's leading inset, matching the body's own left padding.
const HEADER_PAD_LEFT: f32 = 12.0;
/// The header's trailing inset: the buttons own the rest of the row's edge.
const HEADER_PAD_RIGHT: f32 = 6.0;
/// The header control's hit box.
const BUTTON_SIZE: f32 = 22.0;
/// The glyph inside a header control.
const BUTTON_ICON: f32 = 14.0;
/// The code body's inset: the text starts on the header label's left edge.
const BODY_PAD_LEFT: f32 = 12.0;
const BODY_PAD_TOP: f32 = 8.0;
const BODY_PAD_RIGHT: f32 = 12.0;
const BODY_PAD_BOTTOM: f32 = 10.0;
/// The card's own frame: heavier than a tool row's hairline seam, so a fence
/// reads as a standalone card instead of another row in the run.
const CARD_BORDER: f32 = 1.0;

/// The label a fence's info string draws in the header. A bare fence is
/// "text", and an info string with renderer extras (`rust,ignore`) shows only
/// its first token.
pub(crate) fn fence_label(language: Option<&str>) -> String {
    language
        .map(str::trim)
        .and_then(|info| info.split(|c: char| c.is_whitespace() || c == ',').next())
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "text".to_string())
}

/// Build one fenced block's card.
///
/// `on_action` is the transcript's one action seam: the copy control sends the
/// body verbatim, and the `@` control asks the app to put the same fence in the
/// composer. `selection` is the transcript's text recording, so the body joins
/// the same drag-select/copy as prose.
pub(crate) fn build_code_card(
    app: &AppContext,
    lang: Option<&str>,
    code: &str,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
    selection: Option<&Rc<RefCell<SelectableText>>>,
) -> Box<dyn Element> {
    let label = fence_label(lang);
    let header = build_header(app, &label, lang, code, on_action);
    let body = build_body(app, lang, code, selection);

    Container::new(
        Flex::column()
            .with_cross_axis_alignment(CrossAxisAlignment::Stretch)
            .with_child(header)
            .with_child(Divider::horizontal().with_thickness(1.0).finish())
            .with_child(body)
            .finish(),
    )
    .with_background(chat_typography::card_surface(app))
    .with_border(Border::all(CARD_BORDER).with_border_color(app.theme.color(ColorToken::Border)))
    .with_corner_radius(chat_typography::card_radius(app))
    .finish()
}

fn build_header(
    app: &AppContext,
    label: &str,
    lang: Option<&str>,
    code: &str,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
) -> Box<dyn Element> {
    let label = Text::new(label.to_string())
        .with_color(chat_typography::chat_ink_quiet(app))
        .with_font_family(FontFamily::Mono)
        .with_font_size(chat_typography::CODE_LANGUAGE_SIZE)
        .with_line_height(chat_typography::CODE_LANGUAGE_LH)
        .with_max_lines(1)
        .finish();

    // The controls sit at the trailing edge of the same frame as the label:
    // no pill, no second surface, just the two standard topbar buttons.
    let controls = Flex::row()
        .with_cross_axis_alignment(CrossAxisAlignment::Center)
        .with_spacing(0.0)
        .with_child(header_button(
            app,
            "at-sign",
            "Insert code block into the composer",
            ChatAction::InsertCodeBlock {
                language: lang.map(str::to_string),
                code: code.to_string(),
            },
            on_action,
        ))
        .with_child(header_button(
            app,
            "copy",
            "Copy code",
            ChatAction::CopyText(code.to_string()),
            on_action,
        ))
        .finish();

    let row = Padding::new(
        Flex::row()
            .with_main_axis_size(MainAxisSize::Max)
            .with_main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .with_cross_axis_alignment(CrossAxisAlignment::Center)
            .with_child(Expanded::new(label).finish())
            .with_child(controls)
            .finish(),
        EdgeInsets::new(
            HEADER_PAD_LEFT,
            (HEADER_HEIGHT - BUTTON_SIZE) / 2.0,
            HEADER_PAD_RIGHT,
            (HEADER_HEIGHT - BUTTON_SIZE) / 2.0,
        ),
    )
    .finish();
    ConstrainedBox::new(row).with_height(HEADER_HEIGHT).finish()
}

fn header_button(
    app: &AppContext,
    icon: &'static str,
    tooltip: &str,
    action: ChatAction,
    on_action: &Option<Rc<RefCell<dyn FnMut(ChatAction) + 'static>>>,
) -> Box<dyn Element> {
    let callback = on_action.clone();
    let button = TopbarButton::new(
        Icon::new(icon)
            .with_size(BUTTON_ICON)
            .with_theme_color(ColorToken::Muted, app)
            .finish(),
    )
    .with_size(BUTTON_SIZE)
    .with_on_click(move || {
        if let Some(callback) = callback.as_ref() {
            (callback.borrow_mut())(action.clone());
        }
    })
    .finish();
    Tooltip::new(button, tooltip.to_string()).finish()
}

fn build_body(
    app: &AppContext,
    lang: Option<&str>,
    code: &str,
    selection: Option<&Rc<RefCell<SelectableText>>>,
) -> Box<dyn Element> {
    let mut code_element = Code::new(code.to_string())
        // DSH's fenced body: 11 / 19 in the code stack, never wrapped.
        .with_font_size(chat_typography::CODE_SIZE)
        .with_line_height(chat_typography::CODE_LH)
        .with_theme_color(ColorToken::Text, app);
    if let Some(selection) = selection {
        code_element = code_element.with_text_selection(Rc::clone(selection));
    }
    // The body takes its colour from the label: the same vendored syntect +
    // two-face path the review cards use. A language that does not resolve
    // leaves the body plain, as the shared highlighter's own contract says.
    if let Some(lang) = lang.map(str::trim).filter(|lang| !lang.is_empty()) {
        code_element = code_element.with_highlight(lang);
    }

    let viewport = Scrollable::new(code_element.finish(), Axis::Horizontal)
        .with_state(code_scroll_state(lang, code))
        .with_scrollbar(true)
        .with_edge_fades(true)
        .finish();

    Padding::new(
        viewport,
        EdgeInsets::new(BODY_PAD_LEFT, BODY_PAD_TOP, BODY_PAD_RIGHT, BODY_PAD_BOTTOM),
    )
    .finish()
}

/// One scroll offset per rendered block, keyed by the block's own content. The
/// transcript rebuilds its element tree every frame; the offset has to outlive
/// that rebuild for a sideways scroll to stay where the user left it.
fn code_scroll_state(lang: Option<&str>, code: &str) -> Rc<RefCell<ScrollState>> {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    lang.hash(&mut hasher);
    code.hash(&mut hasher);
    let key = hasher.finish();

    thread_local! {
        static CODE_SCROLL: RefCell<Vec<(u64, Rc<RefCell<ScrollState>>)>> =
            RefCell::new(Vec::new());
    }
    CODE_SCROLL.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, state)) = cache.iter().find(|(cached, _)| *cached == key) {
            return Rc::clone(state);
        }
        let state = Rc::new(RefCell::new(ScrollState::default()));
        if cache.len() >= 64 {
            cache.remove(0);
        }
        cache.push((key, Rc::clone(&state)));
        state
    })
}

/// The header's fixed height, exposed so the catalog can measure it without
/// re-deriving the constant.
#[cfg(test)]
pub(crate) fn header_height() -> f32 {
    HEADER_HEIGHT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_fence_is_labelled_text() {
        assert_eq!(fence_label(None), "text");
        assert_eq!(fence_label(Some("")), "text");
        assert_eq!(fence_label(Some("  ")), "text");
    }

    #[test]
    fn an_info_string_shows_its_first_token() {
        assert_eq!(fence_label(Some("Rust")), "rust");
        assert_eq!(fence_label(Some("rust,ignore")), "rust");
        assert_eq!(fence_label(Some("ts extra")), "ts");
    }

    #[test]
    fn the_header_is_a_fixed_control_row() {
        assert_eq!(header_height(), HEADER_HEIGHT);
        assert!(BUTTON_SIZE >= BUTTON_ICON);
    }
}
