use crate::model::common;

use common::{check_cache, doc_with, meta, r, show};
#[cfg(feature = "automerge")]
use proseframe::model::Document;
use proseframe::model::testing;
use proseframe::model::{BlockType, Mark, ModelError, builtin};

#[test]
fn save_load_edit_merge_round_trip() {
    if !testing::skip_unless_persist() || !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("hello world");
    a.split_block(7, BlockType::Heading { level: 2 }).unwrap();
    a.set_mark(1..4, &Mark::flag(builtin::BOLD), true).unwrap();
    let id = a.annotate(8..13, &meta("theme-1", "alice")).unwrap();
    a.set_meta("title", "Drystone Walls").unwrap();
    let id_a = a.id();

    let bytes = a.save().unwrap();
    let mut b = testing::reload(&bytes, common::schema()).unwrap();
    assert_eq!(b.id(), id_a, "document id is stable across save/load");
    assert_ne!(b.actor_id(), a.actor_id(), "a loaded copy is a new replica");
    assert_eq!(b.spans(), a.spans());
    assert_eq!(b.annotations(), a.annotations());
    assert_eq!(b.meta("title").as_deref(), Some("Drystone Walls"));
    assert!(!b.can_undo(), "undo history is not persisted");
    check_cache(&b);

    b.insert(1, ">").unwrap();
    b.set_annotation_payload(&id, "note", "note").unwrap();
    a.insert(a.len(), "!").unwrap();
    a.merge(&mut b).unwrap();
    b.merge(&mut a).unwrap();
    assert_eq!(show(&a), "|>hello |world!");
    assert_eq!(a.spans(), b.spans());
    assert_eq!(a.annotations(), b.annotations());
    assert_eq!(a.annotation(&id).unwrap().range, Some(r(9, 14)));
    check_cache(&a);
    check_cache(&b);

    assert!(b.undo().unwrap());
    assert_eq!(b.annotation(&id).unwrap().payload().str("note"), None);
    assert!(b.undo().unwrap());
    assert_eq!(show(&b), "|hello |world!");
}

#[cfg(feature = "automerge")]
#[test]
fn a_map_nested_under_meta_opens_edits_and_merges() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    use automerge::transaction::Transactable;
    use automerge::{AutoCommit, LoadOptions, ObjType, ROOT, ReadDoc, TextEncoding};

    let mut a = doc_with("hello");
    a.set_meta("title", "Drystone Walls").unwrap();
    let start = a.cursor_at(1).unwrap().to_string();
    let end = a.cursor_at(6).unwrap().to_string();
    let id = a.id();
    let with_nested_meta = |bytes: &[u8]| {
        let mut raw = AutoCommit::load_with_options(
            bytes,
            LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint),
        )
        .unwrap();
        let (_, meta) = raw.get(ROOT, "meta").unwrap().unwrap();
        let nested = raw.put_object(&meta, "x", ObjType::Map).unwrap();
        raw.put(&nested, "source", id.as_str()).unwrap();
        raw.put(&nested, "start", start.as_str()).unwrap();
        raw.put(&nested, "end", end.as_str()).unwrap();
        raw.save()
    };

    let mut b = Document::load(&with_nested_meta(&a.save().unwrap())).unwrap();
    assert_eq!(b.id(), a.id());
    assert_eq!(b.meta("x"), None);
    assert_eq!(b.meta("title").as_deref(), Some("Drystone Walls"));
    assert_eq!(b.spans(), a.spans());
    check_cache(&b);

    b.insert(6, "!").unwrap();
    let mut b = Document::load(&b.save().unwrap()).unwrap();
    assert_eq!(show(&b), "|hello!");
    assert_eq!(b.meta("x"), None);
    check_cache(&b);

    a.insert(1, ">").unwrap();
    a.merge(&mut b).unwrap();
    b.merge(&mut a).unwrap();
    assert_eq!(show(&a), "|>hello!");
    assert_eq!(a.spans(), b.spans());
    assert_eq!(a.meta("x"), None);
    check_cache(&a);
    check_cache(&b);
}

#[cfg(feature = "automerge")]
#[test]
fn loading_garbage_or_a_foreign_document_fails_cleanly() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    assert!(matches!(
        Document::load(b"not an automerge document"),
        Err(ModelError::Store(_))
    ));
    let mut plain = automerge::AutoCommit::new();
    let bytes = plain.save();
    assert!(matches!(
        Document::load(&bytes),
        Err(ModelError::Invariant(_))
    ));
}

#[test]
fn merging_different_documents_is_refused() {
    let mut a = doc_with("a");
    let mut b = doc_with("b");
    assert!(matches!(
        a.merge(&mut b),
        Err(ModelError::DocumentMismatch { .. })
    ));
}
