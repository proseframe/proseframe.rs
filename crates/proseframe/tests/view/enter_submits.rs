use std::cell::RefCell;
use std::rc::Rc;

use proseframe::document::Feature;
use proseframe::engine::{Command, Granularity, Keystroke};
use proseframe::extension::{Extension, Handled, Host};
use proseframe::model::{Document, testing};
use proseframe::view::fit::Sizing;
use proseframe::view::test_host::TestHost;

struct SubmitOnEnter {
    sent: Rc<RefCell<Vec<String>>>,
}

impl Extension for SubmitOnEnter {
    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if *key != Keystroke::parse("enter").unwrap() || host.read().is_composing() {
            return Handled::Pass;
        }
        self.sent.borrow_mut().push(plain_text(host.document()));
        host.execute(Command::SelectAll).unwrap();
        host.execute(Command::DeleteBackward(Granularity::Grapheme))
            .unwrap();
        Handled::Consumed
    }
}

fn plain_text(doc: &Document) -> String {
    (0..doc.block_count())
        .map(|i| doc.block_text(i).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

fn chat_input() -> (TestHost, Rc<RefCell<Vec<String>>>) {
    let mut doc = testing::fresh();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    let sent = Rc::new(RefCell::new(Vec::new()));
    let outbox = sent.clone();
    host.add_feature(
        Feature::new("submit-on-enter").extension(move || SubmitOnEnter {
            sent: outbox.clone(),
        }),
    )
    .unwrap();
    host.set_sizing(Sizing::fit_content());
    host.layout.set_empty_hint(Some("Message".to_owned()));
    host.prepare();
    (host, sent)
}

#[test]
fn enter_sends_and_empties_the_field_and_shift_enter_starts_a_new_line() {
    let (mut host, sent) = chat_input();
    let padding = host.layout.typography().padding;
    let line = host.layout.typography().body_line_height;
    assert_eq!(host.take_height_change(), Some(padding + line + padding));

    assert!(host.type_text("hello"));
    host.key("shift-enter");
    assert!(host.type_text("world"));
    assert_eq!(host.editor.document().block_count(), 1);
    assert_eq!(plain_text(host.editor.document()), "hello\nworld");
    host.prepare();
    assert_eq!(
        host.take_height_change(),
        Some(padding + 2.0 * line + padding)
    );
    assert!(sent.borrow().is_empty());

    let delivered = host.key("enter");
    assert!(delivered.response.consumed);
    assert_eq!(*sent.borrow(), vec!["hello\nworld".to_owned()]);
    assert_eq!(plain_text(host.editor.document()), "");
    assert_eq!(host.editor.document().block_count(), 1);
    host.prepare();
    assert!(host.layout.shows_empty_hint());
    assert_eq!(host.take_height_change(), Some(padding + line + padding));
}

#[test]
fn without_the_extension_enter_splits_the_paragraph_as_always() {
    let mut doc = testing::fresh();
    doc.take_changes();
    let mut host = TestHost::new(doc);
    assert!(host.type_text("hello"));
    host.key("enter");
    assert_eq!(host.editor.document().block_count(), 2);
}
