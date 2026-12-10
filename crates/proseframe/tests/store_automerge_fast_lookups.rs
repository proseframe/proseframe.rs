//! The Automerge store with `set_built_without_debug_assertions` on.
//!
//! The setting is process-wide, so it lives in a test binary of its own:
//! every test here turns it on, and no other binary sees it. CI also runs
//! these under `--profile debug-automerge`, where Automerge has its debug
//! assertions and the setting is wrong; [`automerge_checks_itself`] tells
//! which build this is, and each test holds the behavior that build must
//! have.

use std::panic::{AssertUnwindSafe, catch_unwind};

use automerge::transaction::Transactable;
use automerge::{AutoCommit, ObjType, ROOT, ReadDoc};
use proseframe::adapter::store::{Side, Store};
use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::{Command, Editor, Platform, SurfaceConfig};
use proseframe::model::{Block, Document, builtin};
use proseframe::store::Cursor;
use proseframe::store::automerge::{
    AutomergeStore, set_built_without_debug_assertions, take_lookup_passes,
};
use proseframe::store::testing::{layout, paragraph};

fn automerge_checks_itself() -> bool {
    let mut doc = AutoCommit::new();
    let text = doc.put_object(ROOT, "text", ObjType::Text).unwrap();
    doc.splice_text(&text, 0, 0, "ab").unwrap();
    let cursor = doc.get_cursor(&text, 1, None).unwrap();
    doc.splice_text(&text, 1, 1, "").unwrap();
    doc.commit();
    catch_unwind(AssertUnwindSafe(|| {
        doc.get_cursor_position(&text, &cursor, None)
    }))
    .is_err()
}

fn paragraphs(n: usize) -> Editor {
    let mut doc = Document::new();
    doc.insert(1, "a paragraph").unwrap();
    for _ in 1..n {
        doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
            .unwrap();
        doc.insert(doc.len(), "a paragraph").unwrap();
    }
    let doc = doc.fork().unwrap();
    Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac))
}

#[test]
fn undoing_a_paste_makes_no_slow_reads() {
    set_built_without_debug_assertions(true);
    let lines: Vec<String> = (0..20).map(|i| format!("pasted line {i}")).collect();
    let mut ed = paragraphs(40);
    let middle = ed.document().len() / 2;
    ed.execute(Command::MoveTo {
        pos: middle,
        extend: false,
    })
    .unwrap();
    let before = ed.document().len();
    ed.execute(Command::Paste(ClipboardPayload::plain(lines.join("\n"))))
        .unwrap();
    take_lookup_passes();
    ed.execute(Command::Undo).unwrap();
    let passes = take_lookup_passes();
    assert_eq!(ed.document().len(), before, "the undo took the paste back");
    assert_eq!(
        (passes.slow_reads, passes.walks),
        (0, 0),
        "undo of a paste: {passes:?}"
    );
}

#[test]
fn a_cursor_on_a_deleted_tail() {
    set_built_without_debug_assertions(true);
    let mut store = AutomergeStore::new();
    layout(&mut store);
    store.insert_text(1, "ab").unwrap();
    let cursor = store.cursor_at(2, Side::After).unwrap();
    assert!(matches!(cursor, Cursor::At(..)));
    store.delete(2, 1).unwrap();
    store.commit();
    let resolved = catch_unwind(AssertUnwindSafe(|| store.position(&cursor)));
    if automerge_checks_itself() {
        assert!(resolved.is_err(), "set wrongly: {resolved:?}");
    } else {
        assert_eq!(resolved.unwrap().unwrap(), 2);
    }
}

#[test]
fn every_conformance_case_passes() {
    set_built_without_debug_assertions(true);
    if automerge_checks_itself() {
        eprintln!(
            "skipped every_conformance_case_passes: this Automerge has debug assertions, \
             so the setting is wrong here"
        );
        return;
    }
    for (name, case) in proseframe::store::testing::all() {
        let mut store = AutomergeStore::new();
        let store: &mut dyn Store = &mut store;
        let ran = catch_unwind(AssertUnwindSafe(|| case(store)));
        assert!(ran.is_ok(), "{name} failed with the setting on");
    }
}

#[test]
fn the_path_of_a_deleted_last_marker() {
    set_built_without_debug_assertions(true);
    let mut store = AutomergeStore::new();
    layout(&mut store);
    store.insert_text(1, "ab").unwrap();
    let (last, _) = store.insert_block(3, &paragraph()).unwrap();
    store.delete(3, 1).unwrap();
    store.commit();
    let path = catch_unwind(AssertUnwindSafe(|| store.path_of(&last)));
    if automerge_checks_itself() {
        assert!(path.is_err(), "set wrongly: {path:?}");
    } else {
        assert_eq!(path.unwrap(), None);
    }
}

#[test]
fn a_field_text_refuses_foreign_cursors_on_the_fast_path() {
    set_built_without_debug_assertions(true);
    let mut store = AutomergeStore::new();
    proseframe::store::testing::a_field_text_refuses_what_is_not_its_own(&mut store);

    let mut store = AutomergeStore::new();
    let l = layout(&mut store);
    store.insert_text(1, "body").unwrap();
    let side = store
        .put_object(&l.objects, "card:1", proseframe::adapter::store::Kind::Map)
        .unwrap();
    let field = store.text_object_create(&side, "label").unwrap();
    store.text_object_splice(&field, 0, 0, "caption").unwrap();
    let own = store.text_object_ids(&field, 3..4);
    assert_eq!(
        store.text_object_position(&field, &Cursor::after(&own[0])),
        Ok(3)
    );
    let body = store.element_ids(2..3);
    assert!(
        store
            .text_object_position(&field, &Cursor::At(body[0].clone(), Side::Before))
            .is_err()
    );
    store.commit();
    assert_eq!(
        store.text_object_position(&field, &Cursor::after(&own[0])),
        Ok(3)
    );
}
