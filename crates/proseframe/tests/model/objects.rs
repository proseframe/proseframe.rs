use crate::model::common;

use common::{check_cache, doc_with, meta, sync};
use proseframe::model::testing;
use proseframe::model::{AttrValue, Document, ObjectValue};

fn table(doc: &mut Document) {
    doc.create_object("table-1").unwrap();
    doc.object_put(&["table-1", "caption"], "Findings").unwrap();
    doc.object_put_list(&["table-1", "rows"]).unwrap();
    doc.list_push(&["table-1", "rows"], "row-a").unwrap();
    doc.list_push(&["table-1", "rows"], "row-b").unwrap();
}

fn rows(doc: &Document) -> Vec<String> {
    doc.list(&["table-1", "rows"])
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_document_starts_with_no_side_objects() {
    let doc = testing::fresh();
    assert!(doc.object_names().is_empty());
    assert!(!doc.has_object("table-1"));
    assert_eq!(doc.object_get(&["table-1", "caption"]), None);
    assert_eq!(doc.list(&["table-1", "rows"]), None);
}

#[test]
fn scalars_nested_maps_and_lists_read_back() {
    let mut doc = doc_with("hello");
    table(&mut doc);
    doc.object_put_map(&["table-1", "style"]).unwrap();
    doc.object_put(&["table-1", "style", "striped"], true)
        .unwrap();
    doc.object_put(&["table-1", "style", "width"], 640_i64)
        .unwrap();

    assert_eq!(doc.object_names(), vec!["table-1".to_owned()]);
    assert!(doc.has_object("table-1"));
    assert_eq!(
        doc.object_get(&["table-1", "caption"]).unwrap().as_str(),
        Some("Findings")
    );
    assert_eq!(
        doc.object_get(&["table-1", "style", "striped"])
            .unwrap()
            .as_bool(),
        Some(true)
    );
    assert_eq!(
        doc.object_get(&["table-1", "style", "width"])
            .unwrap()
            .as_int(),
        Some(640)
    );
    assert_eq!(rows(&doc), vec!["row-a", "row-b"]);
    assert_eq!(doc.list_len(&["table-1", "rows"]), Some(2));

    let whole = doc.object_get(&["table-1"]).expect("the object");
    let map = whole.as_map().expect("a map");
    assert_eq!(map["caption"].as_str(), Some("Findings"));
    assert_eq!(
        map["rows"].as_list(),
        Some(&[AttrValue::from("row-a"), AttrValue::from("row-b")][..])
    );
    assert_eq!(
        map["style"].as_map().unwrap()["striped"].as_bool(),
        Some(true)
    );

    assert_eq!(doc.list(&["table-1", "caption"]), None);
    assert_eq!(doc.list_len(&["table-1", "style"]), None);
    assert_eq!(doc.object_get(&["table-1", "missing"]), None);
    assert_eq!(doc.object_get(&["missing", "key"]), None);
    check_cache(&doc);
}

#[test]
fn a_name_is_only_claimed_once_and_removal_takes_the_whole_tree() {
    let mut doc = testing::fresh();
    table(&mut doc);
    assert!(doc.create_object("table-1").is_err(), "the name is taken");

    assert!(doc.remove_object("table-1").unwrap());
    assert!(doc.object_names().is_empty());
    assert_eq!(doc.object_get(&["table-1", "caption"]), None);
    assert!(!doc.remove_object("table-1").unwrap(), "already gone");
}

#[test]
fn keys_are_replaced_and_deleted() {
    let mut doc = testing::fresh();
    table(&mut doc);
    doc.object_put(&["table-1", "caption"], "Revised").unwrap();
    assert_eq!(
        doc.object_get(&["table-1", "caption"]).unwrap().as_str(),
        Some("Revised")
    );
    assert!(doc.object_delete(&["table-1", "caption"]).unwrap());
    assert_eq!(doc.object_get(&["table-1", "caption"]), None);
    assert!(!doc.object_delete(&["table-1", "caption"]).unwrap());

    assert!(doc.object_put(&["nowhere", "key"], 1_i64).is_err());
    assert!(doc.object_put(&["table-1"], 1_i64).is_err());
    assert!(doc.list_push(&["table-1", "caption"], "x").is_err());
}

#[test]
fn list_inserts_and_deletes_land_where_they_are_asked_to() {
    let mut doc = testing::fresh();
    table(&mut doc);
    doc.list_insert(&["table-1", "rows"], 1, "row-mid").unwrap();
    assert_eq!(rows(&doc), vec!["row-a", "row-mid", "row-b"]);
    doc.list_insert(&["table-1", "rows"], 99, "row-z").unwrap();
    assert_eq!(rows(&doc), vec!["row-a", "row-mid", "row-b", "row-z"]);

    assert!(doc.list_delete(&["table-1", "rows"], 1).unwrap());
    assert_eq!(rows(&doc), vec!["row-a", "row-b", "row-z"]);
    assert!(!doc.list_delete(&["table-1", "rows"], 99).unwrap());
}

#[test]
fn every_operation_is_one_undo_entry() {
    let mut doc = testing::fresh();
    doc.create_object("table-1").unwrap();
    doc.object_put_list(&["table-1", "rows"]).unwrap();
    doc.list_push(&["table-1", "rows"], "row-a").unwrap();
    doc.list_push(&["table-1", "rows"], "row-b").unwrap();
    doc.list_delete(&["table-1", "rows"], 0).unwrap();
    assert_eq!(rows(&doc), vec!["row-b"]);
    assert_eq!(doc.undo_depth(), 5);

    doc.undo().unwrap();
    assert_eq!(rows(&doc), vec!["row-a", "row-b"], "the delete came back");
    doc.undo().unwrap();
    assert_eq!(rows(&doc), vec!["row-a"]);
    doc.undo().unwrap();
    assert_eq!(rows(&doc), Vec::<String>::new());
    doc.undo().unwrap();
    assert_eq!(doc.list(&["table-1", "rows"]), None, "the list went");
    doc.undo().unwrap();
    assert!(!doc.has_object("table-1"));

    while doc.redo().unwrap() {}
    assert_eq!(rows(&doc), vec!["row-b"]);
}

#[test]
fn putting_the_value_already_there_is_not_an_undo_step() {
    let k = &["o", "k"];
    let int = |v: i64| Some(ObjectValue::Scalar(AttrValue::Int(v)));
    let mut doc = testing::fresh();
    doc.create_object("o").unwrap();
    doc.object_put(k, 1_i64).unwrap();
    doc.object_put(k, 1_i64).unwrap();
    assert_eq!(doc.undo_depth(), 2, "the repeat made no entry");
    doc.undo().unwrap();
    assert_eq!(doc.object_get(k), None, "one undo takes the put back");

    let mut doc = testing::fresh();
    doc.create_object("o").unwrap();
    doc.object_put(k, 1_i64).unwrap();
    doc.object_put(k, 2_i64).unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.object_get(k), int(1));
    doc.object_put(k, 1_i64).unwrap();
    assert!(doc.can_redo(), "a put of what is there keeps redo");
    doc.redo().unwrap();
    assert_eq!(doc.object_get(k), int(2));
}

#[test]
fn an_undone_list_delete_returns_in_front_of_the_same_neighbor() {
    let mut doc = testing::fresh();
    table(&mut doc);
    doc.list_push(&["table-1", "rows"], "row-c").unwrap();
    doc.list_delete(&["table-1", "rows"], 1).unwrap();
    assert_eq!(rows(&doc), vec!["row-a", "row-c"]);
    doc.list_insert(&["table-1", "rows"], 1, "row-new").unwrap();
    assert_eq!(rows(&doc), vec!["row-a", "row-new", "row-c"]);

    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(rows(&doc), vec!["row-a", "row-b", "row-c"]);
}

#[test]
fn an_undone_list_delete_goes_by_its_predecessor_when_its_successor_is_gone() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.create_object("table-1").unwrap();
    a.object_put_list(&["table-1", "rows"]).unwrap();
    for row in ["r1", "r2", "r3", "r4"] {
        a.list_push(&["table-1", "rows"], row).unwrap();
    }
    let mut b = a.fork().unwrap();

    a.list_delete(&["table-1", "rows"], 1).unwrap();
    b.list_delete(&["table-1", "rows"], 2).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(rows(&a), vec!["r1", "r4"]);

    a.undo().unwrap();
    assert_eq!(rows(&a), vec!["r1", "r2", "r4"]);
    sync(&mut a, &mut b);
    assert_eq!(rows(&b), vec!["r1", "r2", "r4"]);
    check_cache(&a);
    check_cache(&b);
}

#[test]
fn an_undone_delete_of_the_first_element_goes_back_to_the_head() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.create_object("table-1").unwrap();
    a.object_put_list(&["table-1", "rows"]).unwrap();
    for row in ["r1", "r2", "r3"] {
        a.list_push(&["table-1", "rows"], row).unwrap();
    }
    let mut b = a.fork().unwrap();

    a.list_delete(&["table-1", "rows"], 0).unwrap();
    b.list_delete(&["table-1", "rows"], 1).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(rows(&a), vec!["r3"]);

    a.undo().unwrap();
    assert_eq!(rows(&a), vec!["r1", "r3"]);
    check_cache(&a);
}

#[test]
fn a_group_folds_several_operations_into_one_entry() {
    let mut doc = testing::fresh();
    doc.begin_undo_group();
    table(&mut doc);
    doc.end_undo_group();
    assert_eq!(doc.undo_depth(), 1);
    assert_eq!(rows(&doc), vec!["row-a", "row-b"]);
    doc.undo().unwrap();
    assert!(!doc.has_object("table-1"), "the whole table went at once");
}

#[test]
fn concurrent_list_inserts_merge_as_automerge_lists_do() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.create_object("table-1").unwrap();
    a.object_put_list(&["table-1", "rows"]).unwrap();
    a.list_push(&["table-1", "rows"], "row-a").unwrap();
    let mut b = a.fork().unwrap();

    a.list_push(&["table-1", "rows"], "from-a").unwrap();
    b.list_push(&["table-1", "rows"], "from-b").unwrap();
    sync(&mut a, &mut b);

    let merged = rows(&a);
    assert_eq!(merged.len(), 3, "{merged:?}");
    assert_eq!(merged[0], "row-a");
    assert!(merged.contains(&"from-a".to_owned()));
    assert!(merged.contains(&"from-b".to_owned()));
    assert_eq!(rows(&b), merged, "both replicas agree on the order");
    check_cache(&a);
    check_cache(&b);
}

#[test]
fn an_undo_skips_an_element_another_replica_removed() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    a.create_object("table-1").unwrap();
    a.object_put_list(&["table-1", "rows"]).unwrap();
    a.list_push(&["table-1", "rows"], "row-a").unwrap();
    let mut b = a.fork().unwrap();

    a.list_push(&["table-1", "rows"], "row-b").unwrap();
    b.list_delete(&["table-1", "rows"], 0).unwrap();
    sync(&mut a, &mut b);
    assert_eq!(rows(&a), vec!["row-b"]);

    a.undo().unwrap();
    assert_eq!(rows(&a), Vec::<String>::new());
    sync(&mut a, &mut b);
    assert_eq!(rows(&b), Vec::<String>::new());
}

#[cfg(feature = "automerge")]
#[test]
fn a_counter_another_replica_incremented_in_a_list_names_its_object() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    use automerge::transaction::Transactable;
    use automerge::{AutoCommit, LoadOptions, ROOT, ReadDoc, ScalarValue, TextEncoding};

    let mut d = testing::fresh();
    d.create_object("tally").unwrap();
    d.object_put_list(&["tally", "counts"]).unwrap();
    d.list_push(&["tally", "counts"], "first").unwrap();
    let mut raw = AutoCommit::load_with_options(
        &d.save().unwrap(),
        LoadOptions::new().text_encoding(TextEncoding::UnicodeCodePoint),
    )
    .unwrap();
    let (_, objects) = raw.get(ROOT, "objects").unwrap().unwrap();
    let (_, tally) = raw.get(&objects, "tally").unwrap().unwrap();
    let (_, counts) = raw.get(&tally, "counts").unwrap().unwrap();
    raw.insert(&counts, 1, ScalarValue::counter(1)).unwrap();
    raw.commit();
    let mut a = Document::load(&raw.save()).unwrap();
    raw.increment(&counts, 1, 4).unwrap();
    raw.commit();
    let mut b = Document::load(&raw.save()).unwrap();

    a.take_changes();
    a.merge(&mut b).unwrap();
    let changes = a.take_changes();
    assert!(
        changes
            .iter()
            .any(|c| c.objects.named() == ["tally".to_owned()]),
        "{changes:?}"
    );
    check_cache(&a);
}

#[cfg(feature = "automerge")]
fn legacy_document() -> Document {
    use automerge::transaction::Transactable;
    use automerge::{AutoCommit, ObjType, ROOT, TextEncoding};

    let mut doc = AutoCommit::new_with_encoding(TextEncoding::UnicodeCodePoint);
    doc.put(ROOT, "id", "a-document-without-side-objects")
        .unwrap();
    let content = doc.put_object(ROOT, "content", ObjType::Text).unwrap();
    doc.put_object(ROOT, "meta", ObjType::Map).unwrap();
    let marker = doc.split_block(&content, 0).unwrap();
    doc.put(&marker, "type", "paragraph").unwrap();
    doc.splice_text(&content, 1, 0, "A paragraph.").unwrap();
    doc.commit();

    let doc = Document::load(&doc.save()).unwrap();
    assert!(
        doc.object_names().is_empty(),
        "the document predates side objects"
    );
    doc
}

#[test]
fn two_replicas_first_objects_both_survive_a_merge() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = testing::fresh();
    let mut b = a.fork().unwrap();
    a.create_object("table:a").unwrap();
    a.object_put(&["table:a", "caption"], "from A").unwrap();
    b.create_object("table:b").unwrap();
    b.object_put(&["table:b", "caption"], "from B").unwrap();
    sync(&mut a, &mut b);

    for doc in [&a, &b] {
        assert_eq!(
            doc.object_names(),
            vec!["table:a".to_owned(), "table:b".to_owned()]
        );
        assert!(doc.has_object("table:a") && doc.has_object("table:b"));
        assert_eq!(
            doc.object_get(&["table:a", "caption"]).unwrap().as_str(),
            Some("from A")
        );
        assert_eq!(
            doc.object_get(&["table:b", "caption"]).unwrap().as_str(),
            Some("from B")
        );
    }
    check_cache(&a);
    check_cache(&b);
}

#[cfg(feature = "automerge")]
#[test]
fn conflicting_objects_roots_are_unioned_for_reads() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let mut a = legacy_document();
    let mut b = a.fork().unwrap();
    a.create_object("table:a").unwrap();
    a.object_put(&["table:a", "caption"], "from A").unwrap();
    b.create_object("table:b").unwrap();
    b.object_put(&["table:b", "caption"], "from B").unwrap();
    sync(&mut a, &mut b);

    for doc in [&a, &b] {
        assert_eq!(
            doc.object_names(),
            vec!["table:a".to_owned(), "table:b".to_owned()],
            "neither root is invisible"
        );
        assert!(doc.has_object("table:a") && doc.has_object("table:b"));
        assert_eq!(
            doc.object_get(&["table:a", "caption"]).unwrap().as_str(),
            Some("from A")
        );
        assert_eq!(
            doc.object_get(&["table:b", "caption"]).unwrap().as_str(),
            Some("from B")
        );
    }

    a.object_put(&["table:b", "caption"], "edited").unwrap();
    sync(&mut a, &mut b);
    assert_eq!(
        b.object_get(&["table:b", "caption"]).unwrap().as_str(),
        Some("edited")
    );
    check_cache(&a);
    check_cache(&b);
}

#[cfg(feature = "automerge")]
#[test]
fn two_replicas_creating_one_name_keep_both_sides_entries() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let mut a = legacy_document();
    let mut b = a.fork().unwrap();
    a.create_object("citations").unwrap();
    a.object_put(&["citations", "from-a"], "Ochs").unwrap();
    b.create_object("citations").unwrap();
    b.object_put(&["citations", "from-b"], "Capps").unwrap();
    sync(&mut a, &mut b);

    for doc in [&a, &b] {
        assert_eq!(doc.object_names(), vec!["citations".to_owned()]);
        assert_eq!(
            doc.object_get(&["citations", "from-a"]).unwrap().as_str(),
            Some("Ochs")
        );
        assert_eq!(
            doc.object_get(&["citations", "from-b"]).unwrap().as_str(),
            Some("Capps"),
            "the losing root's entry is still readable"
        );
    }
    check_cache(&a);
    check_cache(&b);
}

#[cfg(feature = "automerge")]
#[test]
fn a_document_written_before_side_objects_can_still_be_given_them() {
    if !testing::skip_unless_store("automerge") {
        return;
    }
    let mut doc = legacy_document();
    assert!(!doc.has_object("table:1"));
    assert_eq!(doc.object_get(&["table:1", "caption"]), None);

    doc.create_object("table:1").unwrap();
    doc.object_put_list(&["table:1", "rows"]).unwrap();
    doc.list_push(&["table:1", "rows"], "row-a").unwrap();
    assert_eq!(doc.object_names(), vec!["table:1".to_owned()]);
    assert_eq!(doc.list_len(&["table:1", "rows"]), Some(1));

    let reloaded = Document::load(&doc.save().unwrap()).unwrap();
    assert_eq!(reloaded.object_names(), vec!["table:1".to_owned()]);
    assert_eq!(
        reloaded.list(&["table:1", "rows"]).unwrap().len(),
        1,
        "the rows survived"
    );

    doc.remove_object("table:1").unwrap();
    assert!(doc.object_names().is_empty());
    check_cache(&doc);
}

#[test]
fn a_side_object_survives_a_save_and_load() {
    if !testing::skip_unless_persist() {
        return;
    }
    let mut doc = doc_with("hello");
    table(&mut doc);
    let bytes = doc.save().unwrap();
    let loaded = testing::reload(&bytes, proseframe::model::Schema::builtin()).unwrap();
    assert_eq!(loaded.object_names(), vec!["table-1".to_owned()]);
    assert_eq!(rows(&loaded), vec!["row-a", "row-b"]);
    assert_eq!(
        loaded.object_get(&["table-1", "caption"]).unwrap().as_str(),
        Some("Findings")
    );
    check_cache(&loaded);
}

#[test]
fn a_side_object_edit_is_reported_as_an_object_change() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = doc_with("hello");
    doc.take_changes();
    table(&mut doc);
    let changes = doc.take_changes();
    assert!(!changes.is_empty());
    assert!(changes.iter().all(|c| !c.objects.is_empty()), "{changes:?}");
    assert!(
        changes.iter().all(|c| !c.structure_changed),
        "no block moved: {changes:?}"
    );

    let mut other = doc.fork().unwrap();
    other.list_push(&["table-1", "rows"], "row-c").unwrap();
    doc.take_changes();
    doc.merge(&mut other).unwrap();
    let merged = doc.take_changes();
    assert!(merged.iter().any(|c| !c.objects.is_empty()), "{merged:?}");
    assert_eq!(rows(&doc).len(), 3);
}

#[test]
fn a_change_names_the_objects_that_moved() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = doc_with("hello");
    doc.create_object("table:1").unwrap();
    doc.create_object("table:2").unwrap();
    doc.object_put_list(&["table:1", "rows"]).unwrap();
    doc.take_changes();

    doc.list_push(&["table:1", "rows"], "row-a").unwrap();
    let changes = doc.take_changes();
    assert_eq!(changes.len(), 1);
    assert!(!changes[0].objects.is_empty());
    assert_eq!(changes[0].objects.named(), ["table:1".to_owned()]);

    doc.begin_undo_group();
    doc.object_put(&["table:2", "caption"], "Findings").unwrap();
    doc.list_push(&["table:1", "rows"], "row-b").unwrap();
    doc.end_undo_group();
    let folded = doc.take_changes();
    let named: Vec<String> = folded
        .iter()
        .flat_map(|c| c.objects.named().to_vec())
        .collect();
    assert!(named.contains(&"table:1".to_owned()));
    assert!(named.contains(&"table:2".to_owned()));

    let mut other = doc.fork().unwrap();
    other.list_push(&["table:1", "rows"], "row-c").unwrap();
    doc.take_changes();
    doc.merge(&mut other).unwrap();
    let merged = doc.take_changes();
    assert!(
        merged
            .iter()
            .any(|c| c.objects.named() == ["table:1".to_owned()]),
        "{merged:?}"
    );

    doc.take_changes();
    let id = doc.annotate(1..3, &meta("label", "me")).unwrap();
    let applied = doc.take_changes();
    assert!(applied.iter().any(|c| !c.objects.is_empty()));
    assert!(
        applied
            .iter()
            .any(|c| c.objects.named() == [id.stored_name()]),
        "{applied:?}"
    );
}

#[test]
fn objects_are_ordinary_values_of_the_three_scalar_kinds() {
    let mut doc = testing::fresh();
    doc.create_object("atom-1").unwrap();
    doc.object_put(&["atom-1", "source"], "doi:10.1000/182")
        .unwrap();
    doc.object_put(&["atom-1", "page"], 41_i64).unwrap();
    doc.object_put(&["atom-1", "primary"], true).unwrap();
    assert_eq!(
        doc.object_get(&["atom-1"]).unwrap(),
        ObjectValue::Map(
            [
                ("page".to_owned(), ObjectValue::Scalar(AttrValue::Int(41))),
                (
                    "primary".to_owned(),
                    ObjectValue::Scalar(AttrValue::Bool(true))
                ),
                (
                    "source".to_owned(),
                    ObjectValue::Scalar(AttrValue::Str("doi:10.1000/182".into()))
                ),
            ]
            .into_iter()
            .collect()
        )
    );
}
