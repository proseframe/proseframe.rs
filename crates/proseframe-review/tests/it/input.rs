use proseframe::extension::{CursorIcon, PointerInput};
use proseframe::view::test_host::TestHost;
use proseframe_review::sample::{self, reviewed_document};
use proseframe_review::{COMMENT_KIND, ReviewExtension};

fn host() -> TestHost {
    let mut host = TestHost::new(reviewed_document().document);
    host.add_feature(proseframe_review::feature(sample::colors()))
        .expect("the sample's schema has review's names");
    host
}

fn review(host: &TestHost) -> &ReviewExtension {
    host.extension::<ReviewExtension>().expect("installed")
}

fn first_marker(host: &mut TestHost) -> (f32, f32) {
    host.draw();
    let marker = review(host).markers().first().expect("a marker").clone();
    (
        marker.rect.x + marker.rect.width / 2.0,
        marker.rect.y + marker.rect.height / 2.0,
    )
}

fn comment_count(host: &TestHost) -> usize {
    host.editor
        .document()
        .annotations()
        .iter()
        .filter(|a| a.kind() == COMMENT_KIND)
        .count()
}

#[test]
fn hovering_a_marker_changes_the_pointer_and_leaving_it_changes_it_back() {
    let mut host = host();
    let at = first_marker(&mut host);
    assert_eq!(host.cursor(), CursorIcon::IBeam);

    let moved = host.pointer(PointerInput::moved(at, false));
    assert!(moved.response.redraw, "a hover the extension noticed");
    assert_eq!(host.cursor(), CursorIcon::PointingHand);

    let moved = host.pointer(PointerInput::moved((50.0, at.1), false));
    assert!(moved.response.redraw);
    assert_eq!(host.cursor(), CursorIcon::IBeam);
}

#[test]
fn clicking_a_marker_selects_the_comment_and_does_not_also_move_the_caret() {
    let mut host = host();
    let at = first_marker(&mut host);
    let before = host.selection();

    let pressed = host.pointer(PointerInput::down(at));
    assert!(pressed.response.consumed, "the press is the extension's");
    assert_eq!(pressed.clipboard, None, "one click copies nothing");

    let marker = review(&host).markers()[0].clone();
    assert_ne!(host.selection(), before);
    assert_eq!(host.selection(), (marker.range.start, marker.range.end));
    assert_eq!(review(&host).selected(), Some(&marker.id));
}

#[test]
fn a_second_click_on_a_marker_puts_the_comments_text_on_the_clipboard() {
    let mut host = host();
    let at = first_marker(&mut host);
    let range = review(&host).markers()[0].range;
    let expected = host.editor.document().text_range(range);

    let mut input = PointerInput::down(at);
    input.click_count = 2;
    let pressed = host.pointer(input);
    assert!(pressed.response.consumed);
    assert_eq!(pressed.clipboard.as_deref(), Some(expected.as_str()));
    assert!(!expected.is_empty());
}

#[test]
fn a_press_that_is_not_on_a_marker_is_the_editors_as_it_always_was() {
    let mut host = host();
    host.draw();
    let pressed = host.pointer(PointerInput::down((60.0, 30.0)));
    assert!(pressed.response.consumed, "the view placed a caret");
    assert_eq!(review(&host).selected(), None);
    let (anchor, head) = host.selection();
    assert_eq!(anchor, head);
    assert!(anchor > 0);
}

#[test]
fn the_key_binding_comments_the_selection_and_undoes_in_one_step() {
    let mut host = host();
    let before = comment_count(&host);
    let start = host.block_start(5).expect("the last paragraph");
    host.select(start, start + 12);

    let key = host.key("cmd-alt-m");
    assert!(key.response.consumed, "the extension claimed the key");
    assert_eq!(comment_count(&host), before + 1);

    host.editor
        .execute(proseframe::engine::Command::Undo)
        .expect("the annotation is one undo entry");
    assert_eq!(comment_count(&host), before);
}

#[test]
fn the_key_binding_does_nothing_without_a_selection_and_passes_the_key_on() {
    let mut host = host();
    let before = comment_count(&host);
    let start = host.block_start(5).expect("the last paragraph");
    host.select(start, start);
    let text = host.editor.document().text();
    host.key("cmd-alt-m");
    assert_eq!(comment_count(&host), before);
    assert_eq!(host.editor.document().text(), text);
}

#[test]
fn escape_is_consumed_only_while_something_is_hovered() {
    let mut host = host();
    let at = first_marker(&mut host);

    assert!(!host.key("escape").response.consumed, "nothing hovered");
    host.pointer(PointerInput::moved(at, false));
    assert!(review(&host).hovered().is_some());
    assert!(host.key("escape").response.consumed, "a hover to clear");
    assert!(review(&host).hovered().is_none());
    assert!(!host.key("escape").response.consumed, "nobody's again");
}
