use crate::model::common;
use crate::support::attrs;

use std::collections::BTreeMap;

use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrRef, AttrSpec, AttrValue, Block, BlockSpec, ContainerId, Document, ModelError,
    ObjectValue, Schema, SchemaError, Splice, builtin,
};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("card")
                .instanced()
                .attr(
                    AttrSpec::new("label", AttrKind::Text)
                        .single_line()
                        .max_len(40),
                )
                .attr(AttrSpec::new("note", AttrKind::Text).with_default("none"))
                .attr(
                    AttrSpec::new("tone", AttrKind::Enum(vec!["info".into(), "warn".into()]))
                        .with_default("info"),
                ),
        )
        .unwrap();
    schema
}

fn card_doc() -> (Document, ContainerId, AttrRef, AttrRef) {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "one").unwrap();
    doc.split_block(4, Block::new(builtin::PARAGRAPH)).unwrap();
    doc.insert(5, "two").unwrap();
    doc.split_block(8, Block::new(builtin::PARAGRAPH)).unwrap();
    doc.insert(9, "three").unwrap();
    let card = ContainerId::new("card");
    doc.wrap_in_container(1..2, 0, &card, &attrs(&[("label", "caption")]))
        .unwrap();
    doc.close_history();
    doc.take_changes();
    let label = AttrRef::container(&card, "label");
    let note = AttrRef::container(&card, "note");
    (doc, card, label, note)
}

fn type_into(doc: &mut Document, field: &AttrRef, at: usize, text: &str, t: u64, step: u64) {
    for (k, c) in text.chars().enumerate() {
        doc.set_time_ms(t + step * k as u64);
        doc.edit_text_attr(field, &[Splice::insert(at + k, c.to_string())])
            .unwrap();
    }
}

#[test]
fn a_text_attribute_is_kept_only_by_an_instanced_container() {
    let mut schema = Schema::builtin();
    let text = || AttrSpec::new("t", AttrKind::Text);
    for spec in [
        BlockSpec::text("p2").attr(text()),
        BlockSpec::atom("figure2").attr(text()),
    ] {
        assert!(matches!(
            schema.add_block(spec),
            Err(SchemaError::InvalidSpec { .. })
        ));
    }
    assert!(matches!(
        schema.add_mark(proseframe::model::MarkSpec::with_attr("m", text())),
        Err(SchemaError::InvalidSpec { .. })
    ));
    assert!(!schema.has_text_attrs());
    schema
        .add_block(BlockSpec::container("box").instanced().attr(text()))
        .unwrap();
    assert!(schema.has_text_attrs());
}

#[test]
fn single_line_and_max_len_bound_a_string() {
    let spec = AttrSpec::new("label", AttrKind::Text)
        .single_line()
        .max_len(5);
    assert!(spec.check(&AttrValue::from("hello")).is_ok());
    assert!(spec.check(&AttrValue::from("héllo")).is_ok(), "code points");
    assert!(spec.check(&AttrValue::from("hello!")).is_err());
    assert!(spec.check(&AttrValue::from("a\nb")).is_err());
    assert!(spec.check(&AttrValue::Int(1)).is_err());
    let free = AttrSpec::new("note", AttrKind::Text);
    assert!(free.check(&AttrValue::from("a\nlong\nnote")).is_ok());
    let name = AttrSpec::new("name", AttrKind::Str).max_len(2);
    assert!(name.check(&AttrValue::from("abc")).is_err());
}

#[test]
fn a_store_without_field_texts_refuses_a_schema_with_text_attributes() {
    let (store, switch) = common::failing::FailingStore::new(testing::fresh_store());
    switch.hide_field_texts();
    match Document::with_store(Box::new(store), schema()) {
        Err(ModelError::Unsupported(what)) => assert!(what.contains("field_texts"), "{what}"),
        other => panic!("refused: {other:?}"),
    }
    let (store, switch) = common::failing::FailingStore::new(testing::fresh_store());
    switch.hide_field_texts();
    Document::with_store(Box::new(store), Schema::builtin()).unwrap();
}

#[test]
fn a_wrap_makes_every_text_attribute_with_the_side_object() {
    let (doc, card, label, note) = card_doc();
    assert_eq!(doc.text_attr(&label), "caption");
    assert!(doc.has_text_attr(&label));
    assert_eq!(doc.text_attr(&note), "none", "its default");
    assert_eq!(
        doc.container_attrs(&card),
        attrs(&[("label", "caption"), ("note", "none"), ("tone", "info")])
    );
    assert_eq!(
        doc.object_get(&[&card.entry(), "label"]),
        Some(ObjectValue::Text("caption".into()))
    );
    let whole = doc.object_get(&[&card.entry()]).unwrap();
    assert_eq!(
        whole.as_map().unwrap().get("note"),
        Some(&ObjectValue::Text("none".into()))
    );
    let missing = AttrRef::container(&card, "nothing");
    assert_eq!(doc.text_attr(&missing), "");
    assert!(!doc.has_text_attr(&missing));
}

#[test]
fn splices_edit_a_field_in_its_own_positions() {
    let (mut doc, card, label, _) = card_doc();
    let base = doc.undo_depth();
    let text_before = doc.text();
    doc.edit_text_attr(
        &label,
        &[
            Splice::insert(0, "A "),
            Splice::replace(2, 1, "C"),
            Splice::insert(9, "!"),
        ],
    )
    .unwrap();
    assert_eq!(doc.text_attr(&label), "A Caption!");
    assert_eq!(doc.text(), text_before, "the flow is untouched");
    let changes = doc.take_changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].objects.named(), [card.entry()]);
    assert!(!changes[0].objects.is_empty());
    assert!(changes[0].blocks.is_empty());
    assert!(!changes[0].structure_changed);
    assert_eq!(doc.undo_depth(), base + 1, "one edit, one entry");
    doc.edit_text_attr(&label, &[]).unwrap();
    doc.edit_text_attr(&label, &[Splice::insert(3, "")])
        .unwrap();
    assert!(doc.take_changes().is_empty());
    assert_eq!(doc.undo_depth(), base + 1);
}

#[test]
fn a_field_refuses_splices_past_its_end_and_values_its_spec_refuses() {
    let (mut doc, card, label, note) = card_doc();
    assert!(matches!(
        doc.edit_text_attr(&label, &[Splice::delete(5, 9)]),
        Err(ModelError::InvalidRange(_))
    ));
    assert!(matches!(
        doc.edit_text_attr(&label, &[Splice::insert(3, "\n")]),
        Err(ModelError::Schema(SchemaError::InvalidAttr { .. }))
    ));
    let long = "x".repeat(34);
    assert!(matches!(
        doc.edit_text_attr(&label, &[Splice::insert(0, long.as_str())]),
        Err(ModelError::Schema(SchemaError::InvalidAttr { .. }))
    ));
    doc.edit_text_attr(&note, &[Splice::insert(4, "\nmore")])
        .unwrap();
    assert_eq!(doc.text_attr(&label), "caption", "nothing was written");
    assert!(matches!(
        doc.edit_text_attr(
            &AttrRef::container(&card, "nothing"),
            &[Splice::insert(0, "x")]
        ),
        Err(ModelError::UnknownField(_))
    ));
    assert!(matches!(
        doc.edit_text_attr(&AttrRef::object("nobody", "x"), &[Splice::insert(0, "x")]),
        Err(ModelError::UnknownField(_))
    ));
}

#[test]
fn a_whole_value_write_becomes_the_smallest_splice() {
    let (mut doc, card, label, _) = card_doc();
    let base = doc.undo_depth();
    doc.set_container_attrs(&card, &attrs(&[("label", "a caption!"), ("tone", "warn")]))
        .unwrap();
    assert_eq!(doc.text_attr(&label), "a caption!");
    assert_eq!(doc.container_attrs(&card)["tone"], AttrValue::from("warn"));
    assert_eq!(doc.undo_depth(), base + 1);
    doc.take_changes();
    doc.set_container_attrs(&card, &attrs(&[("label", "a caption!")]))
        .unwrap();
    assert!(doc.take_changes().is_empty());
    assert!(
        doc.set_container_attrs(&card, &attrs(&[("label", "two\nlines")]))
            .is_err()
    );
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption");
    assert_eq!(doc.container_attrs(&card)["tone"], AttrValue::from("info"));
}

#[test]
fn a_named_side_object_holds_a_field_of_its_own() {
    let mut doc = testing::fresh();
    doc.create_object("doc-title").unwrap();
    doc.object_put_text(&["doc-title", "text"], "Untitled")
        .unwrap();
    let title = AttrRef::object("doc-title", "text");
    assert_eq!(doc.text_attr(&title), "Untitled");
    doc.edit_text_attr(&title, &[Splice::replace(0, 8, "Minutes")])
        .unwrap();
    assert_eq!(
        doc.object_get(&["doc-title", "text"]),
        Some(ObjectValue::Text("Minutes".into()))
    );
    let mut map = BTreeMap::new();
    map.insert("text".to_owned(), ObjectValue::Text("Notes".into()));
    map.insert("pinned".to_owned(), ObjectValue::from(true));
    doc.create_object("caption-1").unwrap();
    doc.object_set(&["caption-1", "body"], &ObjectValue::Map(map))
        .unwrap();
    assert_eq!(
        doc.object_get(&["caption-1", "body", "text"]),
        Some(ObjectValue::Text("Notes".into()))
    );
    assert!(doc.undo().unwrap());
    assert_eq!(doc.object_get(&["caption-1", "body"]), None);
}

#[test]
fn typing_a_word_into_a_field_in_one_burst_is_one_entry() {
    let (mut doc, _, label, _) = card_doc();
    let depth = doc.undo_depth();
    type_into(&mut doc, &label, 7, " text", 1000, 100);
    assert_eq!(doc.text_attr(&label), "caption text");
    assert_eq!(doc.undo_depth(), depth + 1, "adjacent, inside the delay");
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption");
    assert!(doc.redo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption text");
}

#[test]
fn field_typing_groups_by_time_and_adjacency_as_body_typing_does() {
    let (mut doc, _, label, _) = card_doc();
    let base = doc.undo_depth();
    doc.set_time_ms(1000);
    doc.edit_text_attr(&label, &[Splice::insert(7, "abc")])
        .unwrap();
    doc.edit_text_attr(&label, &[Splice::delete(9, 1)]).unwrap();
    doc.edit_text_attr(&label, &[Splice::insert(9, "x")])
        .unwrap();
    assert_eq!(doc.undo_depth(), base + 1, "typing, deleting, typing");
    doc.edit_text_attr(&label, &[Splice::insert(0, "y")])
        .unwrap();
    assert_eq!(doc.undo_depth(), base + 2);
    doc.set_time_ms(1501);
    doc.edit_text_attr(&label, &[Splice::insert(1, "z")])
        .unwrap();
    assert_eq!(doc.undo_depth(), base + 3);
    doc.set_time_ms(2001);
    doc.edit_text_attr(&label, &[Splice::insert(2, "w")])
        .unwrap();
    assert_eq!(doc.undo_depth(), base + 3);
    doc.close_history();
    doc.edit_text_attr(&label, &[Splice::insert(3, "v")])
        .unwrap();
    assert_eq!(doc.undo_depth(), base + 4);
    assert!(doc.undo().unwrap());
    doc.edit_text_attr(&label, &[Splice::insert(3, "u")])
        .unwrap();
    assert_eq!(doc.undo_depth(), base + 4);
}

#[test]
fn edits_in_separate_places_are_separate_entries() {
    type Edits = fn(&mut Document, &ContainerId, &AttrRef, &AttrRef);
    type Case = (
        &'static str,
        Edits,
        usize,
        Option<(&'static str, &'static str)>,
    );
    let cases: [Case; 4] = [
        (
            "the field, then the body",
            |doc, _, label, _| {
                doc.set_time_ms(1000);
                doc.edit_text_attr(label, &[Splice::insert(7, "s")])
                    .unwrap();
                doc.set_time_ms(1100);
                doc.insert(8, "!").unwrap();
            },
            2,
            Some(("captions", "two")),
        ),
        (
            "the body, then the field",
            |doc, _, label, _| {
                doc.set_time_ms(1000);
                doc.insert(8, "!").unwrap();
                doc.set_time_ms(1100);
                doc.edit_text_attr(label, &[Splice::insert(7, "s")])
                    .unwrap();
                doc.edit_text_attr(label, &[Splice::insert(8, "!")])
                    .unwrap();
            },
            2,
            Some(("caption", "two!")),
        ),
        (
            "two fields at the same positions",
            |doc, _, label, note| {
                doc.set_time_ms(1000);
                doc.edit_text_attr(note, &[Splice::insert(4, "!")]).unwrap();
                doc.edit_text_attr(label, &[Splice::insert(5, "!")])
                    .unwrap();
            },
            2,
            None,
        ),
        (
            "a field between two writes of its container's attributes",
            |doc, card, label, _| {
                doc.set_time_ms(1000);
                doc.set_container_attrs(card, &attrs(&[("tone", "warn")]))
                    .unwrap();
                doc.set_time_ms(1050);
                doc.edit_text_attr(label, &[Splice::insert(0, ">")])
                    .unwrap();
                doc.set_time_ms(1100);
                doc.set_container_attrs(card, &attrs(&[("tone", "info")]))
                    .unwrap();
            },
            3,
            None,
        ),
    ];
    let mut wrong = Vec::new();
    for (what, edits, entries, undone) in cases {
        let (mut doc, card, label, note) = card_doc();
        let base = doc.undo_depth();
        edits(&mut doc, &card, &label, &note);
        if doc.undo_depth() != base + entries {
            wrong.push(format!(
                "{what}: {} entries, not {entries}",
                doc.undo_depth() - base
            ));
        }
        if let Some((field, body)) = undone {
            assert!(doc.undo().unwrap());
            if doc.text_attr(&label) != field || !doc.text().contains(body) {
                wrong.push(format!(
                    "{what}: one undo left the field {:?} and the body {:?}",
                    doc.text_attr(&label),
                    doc.text()
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_group_of_field_edits_is_one_entry_whatever_the_time() {
    let (mut doc, _, label, _) = card_doc();
    let base = doc.undo_depth();
    doc.begin_undo_group();
    type_into(&mut doc, &label, 0, "かな", 1000, 2000);
    doc.edit_text_attr(&label, &[Splice::replace(0, 2, "仮名")])
        .unwrap();
    doc.end_undo_group();
    assert_eq!(doc.undo_depth(), base + 1);
    assert_eq!(doc.text_attr(&label), "仮名caption");
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption");
}

#[test]
fn undo_restores_a_field_by_identity() {
    let (mut doc, _, label, _) = card_doc();
    doc.edit_text_attr(&label, &[Splice::delete(1, 3)]).unwrap();
    assert_eq!(doc.text_attr(&label), "cion");
    doc.close_history();
    doc.edit_text_attr(&label, &[Splice::insert(0, ">> ")])
        .unwrap();
    doc.close_history();
    doc.edit_text_attr(&label, &[Splice::insert(7, "!")])
        .unwrap();
    assert!(doc.undo().unwrap());
    assert!(doc.undo().unwrap());
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption");
    assert!(doc.redo().unwrap());
    assert_eq!(doc.text_attr(&label), "cion");
    assert!(doc.redo().unwrap());
    assert!(doc.redo().unwrap());
    assert_eq!(doc.text_attr(&label), ">> cion!");
}

#[test]
fn undo_takes_field_edits_back_newest_first() {
    let (mut doc, _, label, _) = card_doc();
    doc.edit_text_attr(&label, &[Splice::delete(0, 3)]).unwrap();
    doc.close_history();
    doc.edit_text_attr(&label, &[Splice::insert(0, "X")])
        .unwrap();
    doc.close_history();
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "tion");
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption");
}

#[test]
fn a_peers_concurrent_field_edit_survives_your_undo() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, _, label, _) = card_doc();
    let mut b = a.fork().unwrap();
    a.edit_text_attr(&label, &[Splice::insert(7, "!")]).unwrap();
    b.edit_text_attr(&label, &[Splice::insert(0, ">")]).unwrap();
    b.edit_text_attr(&label, &[Splice::delete(3, 1)]).unwrap();
    a.merge(&mut b).unwrap();
    assert_eq!(a.text_attr(&label), ">caption!".replacen('p', "", 1));
    assert!(a.undo().unwrap());
    assert_eq!(
        a.text_attr(&label),
        ">caption".replacen('p', "", 1),
        "only my edit went"
    );
    b.merge(&mut a).unwrap();
    assert_eq!(b.text_attr(&label), a.text_attr(&label));
    assert!(a.redo().unwrap());
    assert_eq!(a.text_attr(&label), ">caption!".replacen('p', "", 1));
}

#[test]
fn undoing_a_peers_deleted_text_does_not_touch_it_again() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, _, label, _) = card_doc();
    a.edit_text_attr(&label, &[Splice::insert(7, " one")])
        .unwrap();
    let mut b = a.fork().unwrap();
    b.edit_text_attr(&label, &[Splice::delete(7, 4)]).unwrap();
    b.edit_text_attr(&label, &[Splice::insert(7, " two")])
        .unwrap();
    a.merge(&mut b).unwrap();
    assert!(a.undo().unwrap());
    assert_eq!(a.text_attr(&label), "caption two");
}

#[test]
fn removing_a_side_object_with_its_fields_undoes_with_their_identity() {
    let (mut doc, card, label, _) = card_doc();
    doc.edit_text_attr(&label, &[Splice::insert(7, "!")])
        .unwrap();
    doc.close_history();
    assert!(doc.remove_object(&card.entry()).unwrap());
    assert!(!doc.has_text_attr(&label));
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption!");
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text_attr(&label), "caption");
    assert!(doc.redo().unwrap());
    assert!(doc.redo().unwrap());
    assert!(!doc.has_text_attr(&label));
}

#[test]
fn with_the_history_off_nothing_is_undoable() {
    let mut doc = testing::fresh();
    doc.set_history_enabled(false);
    assert!(!doc.history_enabled());
    doc.insert(1, "abc").unwrap();
    doc.close_history();
    doc.insert(4, "def").unwrap();
    assert_eq!(doc.undo_depth(), 0);
    assert!(!doc.can_undo());
    assert!(!doc.undo().unwrap());
    assert_eq!(doc.text(), "\u{fffc}abcdef");
    doc.begin_undo_group();
    doc.insert(1, "x").unwrap();
    assert!(doc.cancel_undo_group().unwrap());
    assert_eq!(doc.text(), "\u{fffc}abcdef");
    doc.insert(7, "g").unwrap();
    assert!(doc.invert_last_transaction().unwrap());
    assert_eq!(doc.text(), "\u{fffc}abcdef");
    assert_eq!(doc.undo_depth(), 0);
    let mut kept = testing::fresh();
    kept.set_history_depth(0);
    for i in 0..5 {
        kept.close_history();
        kept.insert(1 + i, "a").unwrap();
    }
    assert_eq!(kept.undo_depth(), 5);
    kept.set_history_enabled(false);
    assert_eq!(kept.undo_depth(), 0, "turning it off forgets");
}

#[test]
fn turned_back_on_the_history_starts_empty() {
    let mut doc = testing::fresh();
    doc.set_history_enabled(false);
    doc.insert(1, "abc").unwrap();
    doc.close_history();
    doc.insert(4, "def").unwrap();
    doc.set_history_enabled(true);
    assert_eq!(doc.undo_depth(), 0);
    assert!(!doc.undo().unwrap());
    assert_eq!(doc.text(), "\u{fffc}abcdef");
    doc.insert(7, "g").unwrap();
    assert_eq!(doc.undo_depth(), 1);
    assert!(doc.undo().unwrap());
    assert_eq!(doc.text(), "\u{fffc}abcdef");
}

#[test]
fn recorded_splices_count_after_the_root_marker_and_roll_back_with_a_failed_edit() {
    let mut doc = testing::fresh();
    doc.record_splices(true);
    doc.insert(1, "hello").unwrap();
    doc.insert(6, " world").unwrap();
    doc.delete(1..2).unwrap();
    doc.replace(1..2, "Ye").unwrap();
    doc.split_block(4, Block::new(builtin::PARAGRAPH)).unwrap();
    let splices = doc.take_recorded_splices();
    assert_eq!(
        splices,
        vec![
            Splice::insert(0, "hello"),
            Splice::insert(5, " world"),
            Splice::delete(0, 1),
            Splice::delete(0, 1),
            Splice::insert(0, "Ye"),
            Splice::insert(3, "\n"),
        ]
    );
    let mut field = String::new();
    for s in &splices {
        field = s.apply(&field).unwrap();
    }
    assert_eq!(field, "Yel\nlo world");
    assert!(doc.take_recorded_splices().is_empty());
    doc.begin_undo_group();
    doc.insert(1, "x").unwrap();
    doc.cancel_undo_group().unwrap();
    let net = doc.take_recorded_splices();
    let mut again = field.clone();
    for s in &net {
        again = s.apply(&again).unwrap();
    }
    assert_eq!(again, field);
    assert!(doc.insert(0, "x").is_err());
    assert!(doc.take_recorded_splices().is_empty());
    doc.record_splices(false);
    doc.insert(1, "y").unwrap();
    assert!(doc.take_recorded_splices().is_empty());
}

#[test]
fn concurrent_whole_value_writes_merge_by_character() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, card, label, _) = card_doc();
    let mut b = a.fork().unwrap();
    a.set_container_attrs(&card, &attrs(&[("label", "A caption")]))
        .unwrap();
    b.set_container_attrs(&card, &attrs(&[("label", "caption!")]))
        .unwrap();
    a.merge(&mut b).unwrap();
    b.merge(&mut a).unwrap();
    assert_eq!(a.text_attr(&label), "A caption!");
    assert_eq!(b.text_attr(&label), "A caption!");
}

#[test]
fn a_peers_field_edit_arrives_as_a_change_to_its_side_object() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut a, card, label, _) = card_doc();
    let mut b = a.fork().unwrap();
    b.edit_text_attr(&label, &[Splice::insert(0, "A ")])
        .unwrap();
    let len = a.len();
    a.take_changes();
    a.merge(&mut b).unwrap();
    let changes = a.take_changes();
    assert_eq!(a.len(), len);
    assert_eq!(a.text_attr(&label), "A caption");
    assert!(!changes.is_empty());
    assert!(
        changes
            .iter()
            .all(|c| !c.structure_changed && c.blocks.is_empty()),
        "{changes:?}"
    );
    assert!(
        changes.iter().any(|c| c.objects.named() == [card.entry()]),
        "the side object is named: {changes:?}"
    );
}

#[test]
fn fields_survive_a_save_and_a_load() {
    if !testing::skip_unless_persist() {
        return;
    }
    let (mut doc, card, label, note) = card_doc();
    doc.edit_text_attr(&label, &[Splice::insert(7, " 🌍")])
        .unwrap();
    let mut loaded = testing::reload_with_schema(&mut doc, schema());
    assert_eq!(loaded.text_attr(&label), "caption 🌍");
    assert_eq!(loaded.text_attr(&note), "none");
    assert_eq!(loaded.container_attrs(&card), doc.container_attrs(&card));
    loaded
        .edit_text_attr(&label, &[Splice::delete(7, 2)])
        .unwrap();
    assert_eq!(loaded.text_attr(&label), "caption");
}

#[test]
fn a_fork_keeps_the_history_off() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = testing::fresh();
    doc.set_history_enabled(false);
    let mut fork = doc.fork().unwrap();
    fork.insert(1, "a").unwrap();
    assert_eq!(fork.undo_depth(), 0);
}
