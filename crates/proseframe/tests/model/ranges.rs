use crate::model::common;

use common::failing::FailingStore;
use proseframe::model::{BlockType, Document, Range, Schema, testing};

const LINE: &str = "It started slowly, then the bell rang over the water.";
const WORDS: &str = "the bell rang";
const DELETIONS: [&str; 3] = [WORDS, "then the bell rang", "the bell rang over the water"];

fn find(d: &Document, needle: &str) -> Range {
    let text = d.text();
    let byte = text.find(needle).expect("in the text");
    let start = text[..byte].chars().count();
    Range::new(start, start + needle.chars().count())
}

fn saved_words(d: &Document, name: &str) -> Option<String> {
    d.saved_range(name).map(|r| d.text_range(r))
}

fn noted() -> Document {
    let mut d = testing::fresh();
    d.insert(1, LINE).unwrap();
    d.split_block(d.len(), BlockType::Paragraph).unwrap();
    d.insert(d.len(), "We walked to the harbor.").unwrap();
    let mut d = testing::without_history(&mut d);
    let words = find(&d, WORDS);
    d.save_range("note", words).unwrap();
    d.close_history();
    d
}

#[test]
fn a_saved_range_covers_its_words_after_a_delete_and_undo_on_every_replica_and_after_a_reload() {
    for deleted in DELETIONS {
        let mut mine = noted();
        let theirs = mine.fork();
        let gone = find(&mine, deleted);
        mine.delete(gone).unwrap();
        assert!(mine.undo().unwrap());
        assert_eq!(
            saved_words(&mine, "note").as_deref(),
            Some(WORDS),
            "{deleted:?}"
        );
        if let Ok(mut theirs) = theirs {
            theirs.merge(&mut mine).unwrap();
            assert_eq!(
                saved_words(&theirs, "note").as_deref(),
                Some(WORDS),
                "{deleted:?}"
            );
        }
        if testing::capabilities().persist {
            let reloaded = testing::reload(&mine.save().unwrap(), Schema::builtin()).unwrap();
            assert_eq!(
                saved_words(&reloaded, "note").as_deref(),
                Some(WORDS),
                "{deleted:?}"
            );
        }
    }
}

#[test]
fn a_saved_range_covers_its_words_after_a_redo_and_a_second_undo() {
    let mut d = noted();
    d.delete(find(&d, DELETIONS[1])).unwrap();
    assert!(d.undo().unwrap());
    assert!(d.redo().unwrap());
    assert!(d.undo().unwrap());
    assert_eq!(saved_words(&d, "note").as_deref(), Some(WORDS));
    if testing::capabilities().persist {
        let reloaded = testing::reload(&d.save().unwrap(), Schema::builtin()).unwrap();
        assert_eq!(saved_words(&reloaded, "note").as_deref(), Some(WORDS));
    }
}

#[test]
fn undo_takes_back_saving_a_range_again_after_its_words_were_deleted_and_undone() {
    let mut d = noted();
    d.save_range("note", find(&d, "then the bell rang"))
        .unwrap();
    d.close_history();
    d.delete(find(&d, "It started slowly, then the bell rang"))
        .unwrap();
    assert!(d.undo().unwrap());
    assert_eq!(
        saved_words(&d, "note").as_deref(),
        Some("then the bell rang")
    );
    assert!(d.undo().unwrap());
    assert_eq!(saved_words(&d, "note").as_deref(), Some(WORDS));
    if testing::capabilities().persist {
        let reloaded = testing::reload(&d.save().unwrap(), Schema::builtin()).unwrap();
        assert_eq!(saved_words(&reloaded, "note").as_deref(), Some(WORDS));
    }
}

#[test]
fn two_replicas_that_save_one_range_at_once_read_the_same_range() {
    let mut a = noted();
    let Ok(mut b) = a.fork() else {
        return;
    };
    a.save_range("note", find(&a, "then the bell rang"))
        .unwrap();
    b.save_range("note", find(&b, "the bell rang over"))
        .unwrap();
    a.merge(&mut b).unwrap();
    b.merge(&mut a).unwrap();
    assert_eq!(a.saved_range("note"), b.saved_range("note"));
    let (start, end) = (a.cursor_at(1).unwrap(), a.cursor_at(3).unwrap());
    a.save_cursor_range("same", &start, &end).unwrap();
    b.save_cursor_range("same", &start, &end).unwrap();
    a.merge(&mut b).unwrap();
    b.merge(&mut a).unwrap();
    assert_eq!(a.saved_range("same"), Some(Range::new(1, 3)));
    assert_eq!(b.saved_range("same"), Some(Range::new(1, 3)));
}

#[test]
fn a_saved_range_is_listed_until_it_is_forgotten_and_undo_brings_it_back() {
    let mut d = noted();
    let words = find(&d, WORDS);
    assert_eq!(d.saved_ranges(), [("note".to_owned(), words)]);
    d.forget_range("note").unwrap();
    assert_eq!(d.saved_range("note"), None);
    assert!(d.saved_ranges().is_empty());
    assert!(d.undo().unwrap());
    assert_eq!(d.saved_range("note"), Some(words));
}

#[test]
fn a_saved_range_puts_no_mark_on_its_words() {
    let mut plain = testing::fresh();
    plain.insert(1, LINE).unwrap();
    let mut noted = testing::without_history(&mut plain);
    noted.save_range("note", find(&noted, WORDS)).unwrap();
    assert_eq!(noted.spans(), plain.spans());
    assert!(noted.annotations().is_empty());
}

#[test]
fn typing_beside_saved_ranges_reads_and_writes_no_more_of_the_store_than_without_them() {
    let typed = |saved: usize| {
        let (store, switch) = FailingStore::new(testing::fresh_store());
        let mut d = Document::with_store(Box::new(store), Schema::builtin()).unwrap();
        d.insert(1, LINE).unwrap();
        for k in 0..saved {
            d.save_range(&format!("note-{k}"), find(&d, WORDS)).unwrap();
        }
        d.close_history();
        let before = switch.map_calls();
        for (at, letter) in (find(&d, WORDS).end..).zip("and rang".chars()) {
            d.insert(at, &letter.to_string()).unwrap();
        }
        switch.map_calls() - before
    };
    assert_eq!(typed(50), typed(0));
}
