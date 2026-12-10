use crate::model::common;

use common::check_cache;
use common::failing::{FailingStore, Switch};
use proseframe::model::{
    AttrValue, BlockType, Document, Mark, ModelError, Schema, Span, builtin, testing,
};

fn three_paragraphs() -> (Document, Switch) {
    let (store, switch) = FailingStore::new(testing::fresh_store());
    let mut d = Document::with_store(Box::new(store), Schema::builtin()).unwrap();
    d.insert(1, "one").unwrap();
    d.split_block(4, BlockType::Paragraph).unwrap();
    d.insert(5, "two").unwrap();
    d.split_block(8, BlockType::Paragraph).unwrap();
    d.insert(9, "three").unwrap();
    d.close_history();
    (d, switch)
}

fn reads_as_the_store(d: &mut Document) {
    check_cache(d);
    let fresh = testing::without_history(d);
    assert_eq!(
        fresh.blocks().collect::<Vec<_>>(),
        d.blocks().collect::<Vec<_>>()
    );
    assert_eq!(fresh.spans(), d.spans());
}

fn bold_then_split(d: &mut Document) {
    d.begin_undo_group();
    d.set_mark(2..3, &Mark::flag(builtin::BOLD), true).unwrap();
    d.split_block(6, BlockType::Paragraph).unwrap();
    assert!(d.end_undo_group());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}t\u{fffc}wo\u{fffc}three");
}

#[test]
fn a_failed_undo_that_deleted_a_marker_leaves_the_caches_as_the_store_reads() {
    let (mut d, switch) = three_paragraphs();
    bold_then_split(&mut d);
    let depth = d.undo_depth();
    d.take_changes();

    switch.fail_mark_after(0);
    assert!(d.undo().is_err());
    assert_eq!(d.undo_depth(), depth, "a failed undo keeps its entry");
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}t\u{fffc}wo\u{fffc}three");
    assert_eq!(d.block_count(), 4);
    assert!(d.take_changes().is_empty(), "nothing changed");
    reads_as_the_store(&mut d);

    d.undo().unwrap();
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}two\u{fffc}three");
    assert!(
        d.spans().iter().all(|s| match s {
            Span::Text(run) => run.formatting.is_empty(),
            Span::Block(_) => true,
        }),
        "the bold is off"
    );
    reads_as_the_store(&mut d);
}

fn bold_then_typing(d: &mut Document) {
    d.begin_undo_group();
    d.set_mark(2..3, &Mark::flag(builtin::BOLD), true).unwrap();
    d.insert(6, "XY").unwrap();
    assert!(d.end_undo_group());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}tXYwo\u{fffc}three");
}

#[test]
fn retrying_a_failed_undo_that_deleted_text_deletes_it() {
    let (mut d, switch) = three_paragraphs();
    bold_then_typing(&mut d);
    switch.fail_mark_after(0);
    assert!(d.undo().is_err());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}tXYwo\u{fffc}three");
    reads_as_the_store(&mut d);

    d.undo().unwrap();
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}two\u{fffc}three");
    assert!(
        d.spans().iter().all(|s| match s {
            Span::Text(run) => run.formatting.is_empty(),
            Span::Block(_) => true,
        }),
        "the bold is off"
    );
    reads_as_the_store(&mut d);
    d.redo().unwrap();
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}tXYwo\u{fffc}three");
    reads_as_the_store(&mut d);
}

#[test]
fn retrying_a_failed_undo_that_deleted_a_list_element_deletes_it() {
    let (mut d, switch) = three_paragraphs();
    d.create_object("tally").unwrap();
    d.object_put_list(&["tally", "rows"]).unwrap();
    d.list_push(&["tally", "rows"], "kept").unwrap();
    d.close_history();
    d.begin_undo_group();
    d.set_mark(2..3, &Mark::flag(builtin::BOLD), true).unwrap();
    d.list_push(&["tally", "rows"], "pushed").unwrap();
    assert!(d.end_undo_group());

    switch.fail_mark_after(0);
    assert!(d.undo().is_err());
    assert_eq!(d.list_len(&["tally", "rows"]), Some(2));
    d.undo().unwrap();
    assert_eq!(
        d.list(&["tally", "rows"]).unwrap(),
        vec![AttrValue::from("kept")],
        "the element the failed undo put back is found and taken out"
    );
    reads_as_the_store(&mut d);
}

#[test]
fn after_a_failed_undo_the_restored_block_takes_edits() {
    let (mut d, switch) = three_paragraphs();
    bold_then_split(&mut d);
    switch.fail_mark_after(0);
    assert!(d.undo().is_err());

    d.set_block_type(2, BlockType::Heading { level: 2 })
        .unwrap();
    d.insert(7, "!").unwrap();
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}t\u{fffc}!wo\u{fffc}three");
    reads_as_the_store(&mut d);
}

#[test]
fn a_failed_replace_leaves_the_document_as_it_was() {
    let (mut d, switch) = three_paragraphs();
    let depth = d.undo_depth();
    d.take_changes();
    switch.fail_insert_after(0);
    assert!(d.replace(3..6, "X").is_err());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}two\u{fffc}three");
    assert_eq!(d.undo_depth(), depth, "nothing to undo");
    assert!(d.take_changes().is_empty(), "nothing changed");
    reads_as_the_store(&mut d);
    d.insert(2, "Y").unwrap();
    reads_as_the_store(&mut d);
}

fn bold_then_deleting(d: &mut Document) {
    d.begin_undo_group();
    d.set_mark(2..3, &Mark::flag(builtin::BOLD), true).unwrap();
    d.delete(5..7).unwrap();
    assert!(d.end_undo_group());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}o\u{fffc}three");
}

#[test]
fn a_failed_undo_that_put_deleted_text_back_changes_nothing_and_its_retry_puts_it_back_once() {
    let (mut d, switch) = three_paragraphs();
    bold_then_deleting(&mut d);
    let depth = d.undo_depth();
    d.take_changes();
    switch.fail_mark_after(0);
    assert!(d.undo().is_err());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}o\u{fffc}three");
    assert_eq!(d.undo_depth(), depth, "a failed undo keeps its entry");
    assert!(d.take_changes().is_empty(), "nothing changed");
    reads_as_the_store(&mut d);
    d.undo().unwrap();
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}two\u{fffc}three");
    reads_as_the_store(&mut d);
}

#[test]
fn a_failed_edit_that_wrote_nothing_keeps_the_caches() {
    let (mut d, switch) = three_paragraphs();
    switch.fail_insert_after(0);
    assert!(d.insert(2, "X").is_err());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}two\u{fffc}three");
    check_cache(&d);
    d.insert(2, "X").unwrap();
    assert_eq!(d.text(), "\u{fffc}oXne\u{fffc}two\u{fffc}three");
    check_cache(&d);
}

#[test]
fn a_grouped_edit_whose_rollback_fails_closes_its_group_and_stays_undoable() {
    let (mut d, switch) = three_paragraphs();
    let depth = d.undo_depth();
    let out = d.grouped(|d| {
        d.set_mark(2..3, &Mark::flag(builtin::BOLD), true)?;
        switch.fail_mark_after(0);
        d.insert(usize::MAX, "x")
    });
    assert!(
        matches!(out, Err(ModelError::Store(_))),
        "the rollback's error, not the edit's: {out:?}"
    );
    assert!(!d.in_undo_group(), "no group is left open");
    assert_eq!(d.undo_depth(), depth + 1, "the edit is an entry of its own");
    reads_as_the_store(&mut d);

    assert!(d.undo().unwrap());
    assert!(
        d.spans().iter().all(|s| match s {
            Span::Text(run) => run.formatting.is_empty(),
            Span::Block(_) => true,
        }),
        "the bold is off"
    );
    assert_eq!(d.undo_depth(), depth);
    reads_as_the_store(&mut d);
}

#[test]
fn nested_groups_whose_rollbacks_keep_failing_all_close() {
    let (mut d, switch) = three_paragraphs();
    let out = d.grouped(|d| {
        d.insert(1, "X")?;
        d.grouped(|d| {
            d.set_mark(2..3, &Mark::flag(builtin::BOLD), true)?;
            switch.refuse_marks(true);
            d.insert(usize::MAX, "x")
        })
    });
    assert!(matches!(out, Err(ModelError::Store(_))), "{out:?}");
    assert_eq!(d.undo_group_depth(), 0);
    switch.refuse_marks(false);
    assert!(d.undo().unwrap());
    assert_eq!(d.text(), "\u{fffc}one\u{fffc}two\u{fffc}three");
    reads_as_the_store(&mut d);
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "gave it other marks than the store reads")]
fn a_patch_that_gives_typed_letters_other_marks_than_the_store_stops_a_testing_build() {
    let (mut d, switch) = three_paragraphs();
    d.set_mark(5..8, &Mark::flag(builtin::BOLD), true).unwrap();
    switch.leave_marks_out_of_typing_patches();
    let _ = d.insert(6, "x");
}
