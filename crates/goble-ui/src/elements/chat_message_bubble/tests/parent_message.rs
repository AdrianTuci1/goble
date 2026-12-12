//! The first message a sub-agent receives from its parent is a disclosure card,
//! not a plain user bubble: a `Message from Parent Agent` header with a
//! chevron, and the rich Markdown body (paragraphs, inline code chips, bold,
//! numbered list) folded under it.

use super::*;
use crate::elements::chat_content::ListItem;

fn parent_card() -> ChatMessageBubble {
    let fragments = vec![
        ChatFragment::text("Review "),
        ChatFragment::code("crates/goble-ui"),
        ChatFragment::text(" and keep the "),
        ChatFragment::bold("public API stable"),
        ChatFragment::text("."),
        ChatFragment::line_break(),
        ChatFragment::list(
            vec![
                ListItem::new(vec![ChatFragment::text("Run the targeted tests.")]),
                ListItem::new(vec![ChatFragment::text("Report the commit SHA.")]),
            ],
            Some(1),
        ),
    ];
    ChatMessageBubble::new(ChatRole::User, fragments)
        .with_parent_message_card("parent-message:row-1")
}

#[test]
fn the_first_parent_message_is_a_collapsible_rich_card() {
    let app = AppContext::default();
    let card_fold = Rc::new(RefCell::new(HashMap::new()));
    let mut bubble = parent_card().with_card_fold(card_fold.clone());
    let commands = paint_bubble_at(&mut bubble, &app, 720.0);
    let texts = drawn_texts(&commands);

    assert!(
        texts.iter().any(|text| text == "Message from Parent Agent"),
        "the disclosure header names the sender: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text == "Review "),
        "the parent's paragraph is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("crates/goble-ui")),
        "the inline code chip is drawn: {texts:?}"
    );
    assert!(
        texts.iter().any(|text| text.contains("public API stable")),
        "the bold run is drawn: {texts:?}"
    );
    assert!(
        texts
            .iter()
            .any(|text| text.contains("Run the targeted tests.")),
        "the numbered list's first item is drawn: {texts:?}"
    );
    assert!(
        !texts.iter().any(|text| text == "Started during"),
        "the card is not a Side Question origin line: {texts:?}"
    );
    // The chevron starts open: the body is on screen and the header is a fold.
    assert!(
        commands.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "chevron-down"
        )),
        "an open card wears the down chevron"
    );

    let origin = run_origin(&commands, "Message from Parent Agent");
    click_at(&mut bubble, &app, origin + vec2f(2.0, 4.0));
    assert_eq!(
        card_fold.borrow().get("parent-message:row-1"),
        Some(&false),
        "a click on the header folds the card"
    );
    let folded = paint_bubble_at(&mut bubble, &app, 720.0);
    let folded_texts = drawn_texts(&folded);
    assert!(
        folded_texts
            .iter()
            .any(|text| text == "Message from Parent Agent"),
        "a folded card keeps its header: {folded_texts:?}"
    );
    assert!(
        !folded_texts.iter().any(|text| text == "Review "),
        "a folded card hides the rich body: {folded_texts:?}"
    );
    assert!(
        folded.iter().any(|command| matches!(
            command,
            RenderCommand::DrawIcon { name, .. } if name == "chevron-right"
        )),
        "a folded card turns its chevron to the right"
    );
}
