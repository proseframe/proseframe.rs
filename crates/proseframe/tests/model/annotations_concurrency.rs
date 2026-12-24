use crate::model::common;

use common::{check_cache, meta, r, recased, recased_with, sync};
use proseframe::model::testing;
use std::panic::{AssertUnwindSafe, catch_unwind};

use proseframe::model::{
    Annotation, BlockType, Document, InstanceId, Mark, MarkSpec, ModelError, Schema, builtin,
};

fn commenting() -> Document {
    let mut schema = common::schema();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "hello world").unwrap();
    testing::without_history(&mut doc)
}

type PeerEdit = (fn(&mut Document), (usize, usize), usize);

#[test]
fn an_annotation_made_while_a_peer_deletes_or_splits_inside_it_covers_what_is_left() {
    if !testing::skip_unless_merge() {
        return;
    }
    let cases: [PeerEdit; 2] = [
        (|b| b.delete(6..9).unwrap(), (1, 9), 1),
        (
            |b| b.split_block(6, BlockType::Paragraph).unwrap(),
            (1, 13),
            2,
        ),
    ];
    for (peer, (start, end), blocks) in cases {
        let mut a = commenting();
        let mut b = a.fork().unwrap();
        let id = a
            .annotate(1..12, &Annotation::of_kind("comment").with("body", "hm"))
            .unwrap();
        peer(&mut b);
        sync(&mut a, &mut b);
        for d in [&a, &b] {
            let annotated = d.annotation(&id).unwrap();
            assert_eq!(annotated.payload().str("body"), Some("hm"));
            assert_eq!(annotated.range, Some(r(start, end)));
            assert_eq!(d.block_count(), blocks);
            check_cache(d);
        }
        assert_eq!(a.annotations(), b.annotations());
    }
}

#[test]
fn both_replicas_annotate_overlapping_ranges_with_different_kinds() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = commenting();
    let mut b = a.fork().unwrap();

    let comment = a
        .annotate(1..8, &Annotation::of_kind("comment").with("body", "a"))
        .unwrap();
    let tag = b
        .annotate(5..12, &Annotation::of_kind("tag").with("label", "theme-1"))
        .unwrap();

    sync(&mut a, &mut b);

    for d in [&a, &b] {
        assert_eq!(d.annotation(&comment).unwrap().range, Some(r(1, 8)));
        assert_eq!(d.annotation(&comment).unwrap().kind(), "comment");
        assert_eq!(d.annotation(&tag).unwrap().range, Some(r(5, 12)));
        assert_eq!(d.annotation(&tag).unwrap().kind(), "tag");
        let at = d.annotations_at(6);
        assert!(at.contains(&comment) && at.contains(&tag), "{at:?}");
        assert_eq!(d.annotations().len(), 2);
        check_cache(d);
    }
    assert_eq!(a.annotations(), b.annotations());
}

#[test]
fn undo_an_annotation_after_merging_a_peers_insert_inside_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = commenting();
    let mut b = a.fork().unwrap();

    let id = a
        .annotate(7..12, &Annotation::of_kind("comment").with("body", "hm"))
        .unwrap();
    b.insert(9, "XX").unwrap();

    sync(&mut a, &mut b);
    assert_eq!(a.annotation(&id).unwrap().range, Some(r(7, 14)));

    assert!(a.undo().unwrap());

    assert_eq!(a.annotation(&id), None, "mark and payload both gone");
    assert!(a.annotations().is_empty());
    check_cache(&a);

    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert!(d.annotations().is_empty(), "{:?}", d.annotations());
        check_cache(d);
    }
}

#[test]
fn a_payload_write_racing_a_removal_converges() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = commenting();
    let id = a
        .annotate(7..12, &Annotation::of_kind("comment").with("body", "hm"))
        .unwrap();
    let mut b = a.fork().unwrap();

    a.set_annotation_payload(&id, "resolved", true).unwrap();
    b.remove_annotation(&id).unwrap();

    sync(&mut a, &mut b);

    assert_eq!(
        a.annotations(),
        b.annotations(),
        "replicas disagree about what is left"
    );
    check_cache(&a);
    check_cache(&b);
    if a.annotation(&id).is_some() {
        a.remove_annotation(&id).unwrap();
        assert_eq!(a.annotation(&id), None);
        check_cache(&a);
    }
}

#[test]
fn a_move_keeps_a_payload_edit_a_peer_made_at_the_same_time() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = commenting();
    let id = a
        .annotate(1..6, &Annotation::of_kind("comment").with("body", "hm"))
        .unwrap();
    let mut b = a.fork().unwrap();

    a.move_annotation(&id, r(7, 12)).unwrap();
    b.set_annotation_payload(&id, "body", "theirs").unwrap();

    sync(&mut a, &mut b);

    for d in [&a, &b] {
        assert_eq!(
            read(d, &id),
            Some((Some(r(7, 12)), Some("theirs".to_owned())))
        );
        check_cache(d);
    }
}

type Read = Option<(Option<proseframe::model::Range>, Option<String>)>;

fn read(d: &Document, id: &InstanceId) -> Read {
    d.annotation(id)
        .map(|a| (a.range, a.payload().str("body").map(str::to_owned)))
}

fn cache_holds(d: &Document) -> bool {
    catch_unwind(AssertUnwindSafe(|| check_cache(d))).is_ok()
}

#[test]
fn undo_and_redo_of_an_annotation_its_move_or_its_removal_keep_its_payload() {
    let hm = Some((Some(r(7, 12)), Some("hm".to_owned())));
    let moved = Some((Some(r(1, 6)), Some("hm".to_owned())));
    type Op = fn(&mut Document) -> InstanceId;
    let annotate: Op = |d| {
        d.annotate(7..12, &Annotation::of_kind("comment").with("body", "hm"))
            .unwrap()
    };
    let remove: Op = |d| {
        let id = d
            .annotate(7..12, &Annotation::of_kind("comment").with("body", "hm"))
            .unwrap();
        d.close_history();
        d.remove_annotation(&id).unwrap();
        id
    };
    let move_it: Op = |d| {
        let id = d
            .annotate(7..12, &Annotation::of_kind("comment").with("body", "hm"))
            .unwrap();
        d.close_history();
        d.move_annotation(&id, r(1, 6)).unwrap();
        id
    };
    let edits: [(&str, Op, Read, Read); 3] = [
        ("annotate", annotate, None, hm.clone()),
        ("move_annotation", move_it, hm.clone(), moved),
        ("remove_annotation", remove, hm.clone(), None),
    ];
    let mut wrong = Vec::new();
    for (what, edit, undone, redone) in edits {
        let mut d = commenting();
        let id = edit(&mut d);
        for (step, want) in [("undo", undone), ("redo", redone)] {
            if step == "undo" {
                assert!(d.undo().unwrap());
            } else {
                assert!(d.redo().unwrap());
            }
            if read(&d, &id) != want {
                wrong.push(format!("{what}, {step}: {:?}, not {want:?}", read(&d, &id)));
            }
            if !cache_holds(&d) {
                wrong.push(format!(
                    "{what}, {step}: the caches disagree with the store"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_merge_brings_a_peers_annotation_changes_into_the_cache() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mine = Annotation::of_kind("comment").with("body", "mine");
    type PeerEdit = fn(&mut Document, &InstanceId);
    let edits: [(&str, PeerEdit, Read); 3] = [
        (
            "an annotation of the peer's",
            |_, _| {},
            Some((Some(r(1, 6)), Some("mine".to_owned()))),
        ),
        (
            "the peer's removal",
            |b, id| b.remove_annotation(id).unwrap(),
            None,
        ),
        (
            "the peer's payload edit",
            |b, id| b.set_annotation_payload(id, "body", "theirs").unwrap(),
            Some((Some(r(1, 6)), Some("theirs".to_owned()))),
        ),
    ];
    let mut wrong = Vec::new();
    for (what, edit, want) in edits {
        let mut a = commenting();
        let mut b = a.fork().unwrap();
        let id = b.annotate(1..6, &mine).unwrap();
        a.merge(&mut b).unwrap();
        edit(&mut b, &id);
        a.merge(&mut b).unwrap();
        if read(&a, &id) != want {
            wrong.push(format!("{what}: {:?}, not {want:?}", read(&a, &id)));
        }
        if !cache_holds(&a) {
            wrong.push(format!("{what}: the caches disagree with the store"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_nested_payload_value_merged_from_a_peer_reads_the_same() {
    if !testing::skip_unless_merge() {
        return;
    }
    use proseframe::model::ObjectValue;
    let mut a = commenting();
    let mut b = a.fork().unwrap();

    let id = b.annotate(1..6, &Annotation::of_kind("comment")).unwrap();
    b.set_annotation_payload(
        &id,
        "author",
        ObjectValue::Map(std::collections::BTreeMap::from([(
            "name".to_owned(),
            ObjectValue::from("bob"),
        )])),
    )
    .unwrap();
    a.merge(&mut b).unwrap();

    assert_eq!(
        a.annotation(&id).unwrap().payload().map("author").unwrap()["name"],
        ObjectValue::from("bob")
    );
    check_cache(&a);
}

#[test]
fn removing_an_annotation_by_an_atoms_id_is_refused() {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "hello").unwrap();
    let atom = d
        .insert_atom(
            3,
            "citation",
            &proseframe::model::Payload::new().with("text", "[1]"),
        )
        .unwrap();

    assert!(matches!(
        d.remove_annotation(&atom),
        Err(ModelError::UnknownAnnotation(_))
    ));
    assert!(d.atom(&atom).is_some(), "the atom is untouched");
    check_cache(&d);
}

#[test]
fn a_removal_racing_a_move_leaves_no_mark_on_either_replica() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut schema = common::schema();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut a = testing::fresh_with_schema(schema);
    a.insert(1, "The ferry leaves the north pier at six, in fog.")
        .unwrap();
    let mut a = testing::without_history(&mut a);
    let id = a
        .annotate(5..10, &Annotation::of_kind("comment").with("body", "hm"))
        .unwrap();
    let mut b = a.fork().unwrap();

    a.remove_annotation(&id).unwrap();
    b.move_annotation(&id, r(40, 45)).unwrap();

    sync(&mut a, &mut b);

    for d in [&a, &b] {
        assert_eq!(d.annotation(&id), None);
        assert_eq!(d.annotation_payload(&id), None);
        assert!(d.annotations_at(42).is_empty());
        assert!(d.annotations().is_empty());
        check_cache(d);
    }
}

#[test]
fn opening_a_document_whose_mark_lost_its_payload_leaves_no_mark() {
    let mut d = commenting();
    if !d.capabilities().persist {
        return;
    }
    let id = d
        .annotate(1..6, &Annotation::of_kind("comment").with("body", "hm"))
        .unwrap();
    assert!(d.remove_object(&id.stored_name()).unwrap());
    assert!(d.annotation(&id).is_some());

    let opened = testing::reload(&d.save().unwrap(), d.schema().clone()).unwrap();

    assert_eq!(opened.annotation(&id), None);
    assert!(opened.annotations_at(3).is_empty());
    check_cache(&opened);
}

#[test]
fn undo_of_creating_an_annotation_a_teammate_built_on_leaves_it_whole() {
    if !testing::skip_unless_merge() {
        return;
    }
    type Change = fn(&mut Document, &InstanceId);
    let moved: Change = |b, id| b.move_annotation(id, r(21, 30)).unwrap();
    let edited: Change = |b, id| {
        b.set_annotation_payload(id, "label", "edited by ben")
            .unwrap()
    };
    let elsewhere: Change = |b, _| {
        b.annotate(35..39, &meta("theme-2", "ben")).unwrap();
    };
    let mine = Some((Some(r(1, 5)), Some("theme-1".to_owned())));
    let cases: [(&str, Change, Read); 3] = [
        (
            "moved",
            moved,
            Some((Some(r(21, 30)), Some("theme-1".to_owned()))),
        ),
        (
            "edited",
            edited,
            Some((Some(r(1, 5)), Some("edited by ben".to_owned()))),
        ),
        ("wrote elsewhere", elsewhere, None),
    ];
    let label = |d: &Document, id: &InstanceId| {
        d.annotation(id)
            .map(|a| (a.range, a.payload().str("label").map(str::to_owned)))
    };
    for (what, change, undone) in cases {
        let mut a = common::doc_with("the quick brown fox jumps over the lazy dog");
        let id = a.annotate(1..5, &meta("theme-1", "alice")).unwrap();
        let mut b = a.fork().unwrap();
        change(&mut b, &id);
        sync(&mut a, &mut b);
        let redone = if undone.is_none() {
            mine.clone()
        } else {
            undone.clone()
        };
        for (step, want) in [("undo", &undone), ("redo", &redone)] {
            if step == "undo" {
                assert!(a.undo().unwrap());
            } else {
                assert!(a.redo().unwrap());
            }
            sync(&mut a, &mut b);
            for d in [&a, &b] {
                assert_eq!(&label(d, &id), want, "{what}, after {step}");
                check_cache(d);
            }
        }
    }
}

#[test]
fn undo_of_creating_an_annotation_a_teammate_resized_after_restoring_its_letter_leaves_it_whole() {
    if !testing::skip_unless_merge() {
        return;
    }
    let cases = [
        ("onto my surviving letters", 3..4, Some(r(1, 3))),
        ("onto my letters and theirs", 3..4, Some(r(1, 9))),
        ("off my first letter", 1..2, Some(r(2, 4))),
        ("nowhere", 3..4, None),
    ];
    for (what, restored, resized) in cases {
        for in_one_sync in [false, true] {
            let what = format!("{what}, in one sync: {in_one_sync}");
            let mut a = common::doc_with("the quick brown fox jumps over the lazy dog");
            let id = a.annotate(1..4, &meta("theme-1", "alice")).unwrap();
            let mut b = a.fork().unwrap();
            b.delete(restored.clone()).unwrap();
            assert!(b.undo().unwrap());
            if !in_one_sync {
                sync(&mut a, &mut b);
            }
            if let Some(resized) = resized {
                b.move_annotation(&id, resized).unwrap();
            }
            sync(&mut a, &mut b);

            assert!(a.undo().unwrap());
            sync(&mut a, &mut b);
            for d in [&a, &b] {
                let kept = d.annotation(&id);
                assert_eq!(
                    kept.as_ref().map(|k| (k.range, k.payload().str("label"))),
                    resized.map(|resized| (Some(resized), Some("theme-1"))),
                    "{what}"
                );
                check_cache(d);
            }
        }
    }
}

#[test]
fn undo_of_a_recase_keeps_a_teammates_later_annotation_on_the_letters_it_puts_back() {
    if !testing::skip_unless_merge() {
        return;
    }
    for how in ["respell", "respell twice in a group", "transform case"] {
        let mut a = recased(how);
        assert_eq!(a.block_text(0).unwrap(), "the ABCDE word", "{how}");
        let mut b = a.fork().unwrap();
        let id = b
            .annotate(5..10, &Annotation::of_kind("comment").with("body", "hm"))
            .unwrap();
        sync(&mut a, &mut b);
        assert!(a.undo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the abcde word", "{how}");
        assert_eq!(a.annotation(&id).unwrap().range, Some(r(5, 10)), "{how}");
        check_cache(&a);
        sync(&mut a, &mut b);
        assert_eq!(b.annotation(&id).unwrap().range, Some(r(5, 10)), "{how}");
        assert!(a.redo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the ABCDE word", "{how}");
        assert_eq!(a.annotation(&id).unwrap().range, Some(r(5, 10)), "{how}");
        check_cache(&a);
    }
}

#[test]
fn undo_and_redo_of_a_recase_keep_a_teammates_later_formatting() {
    if !testing::skip_unless_merge() {
        return;
    }
    let formatting = |d: &Document| (5..10).map(|p| d.marks_at(p)).collect::<Vec<_>>();
    for how in ["respell", "respell twice in a group", "transform case"] {
        let mut a = recased(how);
        let mut b = a.fork().unwrap();
        b.set_mark(7..10, &Mark::flag(builtin::ITALIC), true)
            .unwrap();
        b.set_mark(5..6, &Mark::flag(builtin::BOLD), false).unwrap();
        sync(&mut a, &mut b);
        let theirs = formatting(&a);
        assert!(a.undo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the abcde word", "{how}");
        assert_eq!(formatting(&a), theirs, "{how}");
        check_cache(&a);
        sync(&mut a, &mut b);
        assert_eq!(formatting(&b), theirs, "{how}");
        assert!(a.redo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the ABCDE word", "{how}");
        assert_eq!(formatting(&a), theirs, "{how}");
        check_cache(&a);
    }
}

#[test]
fn undo_and_redo_of_a_recase_leave_a_teammates_letters_in_place_for_them_to_undo() {
    if !testing::skip_unless_merge() {
        return;
    }
    let bold = Mark::flag(builtin::BOLD);
    for how in ["respell", "respell twice in a group", "transform case"] {
        let mut a = recased(how);
        let mut b = a.fork().unwrap();
        b.insert(7, "X").unwrap();
        sync(&mut a, &mut b);
        assert_eq!(a.block_text(0).unwrap(), "the ABXCDE word", "{how}");
        assert!(a.undo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the abXcde word", "{how}");
        assert!(
            [5, 6, 8, 9, 10]
                .iter()
                .all(|&p| a.marks_at(p).contains(&bold)),
            "{how}: the letters written back keep their formatting"
        );
        check_cache(&a);
        sync(&mut a, &mut b);
        assert_eq!(b.block_text(0).unwrap(), "the abXcde word", "{how}");
        b.insert(8, "Y").unwrap();
        sync(&mut a, &mut b);
        assert!(a.redo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the ABXYCDE word", "{how}");
        check_cache(&a);
        sync(&mut a, &mut b);
        assert!(b.undo().unwrap(), "{how}");
        assert!(b.undo().unwrap(), "{how}");
        assert_eq!(b.block_text(0).unwrap(), "the ABCDE word", "{how}");
    }
}

#[test]
fn undo_and_redo_of_a_recase_leave_a_letter_a_teammate_deleted_deleted() {
    if !testing::skip_unless_merge() {
        return;
    }
    for how in ["respell", "respell twice in a group", "transform case"] {
        let mut a = recased(how);
        let mut b = a.fork().unwrap();
        b.delete(7..8).unwrap();
        sync(&mut a, &mut b);
        assert!(a.undo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the abde word", "{how}");
        check_cache(&a);
        sync(&mut a, &mut b);
        assert_eq!(b.block_text(0).unwrap(), "the abde word", "{how}");
        assert!(a.redo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the ABDE word", "{how}");
        check_cache(&a);
    }
}

#[test]
fn undo_and_redo_of_a_recase_leave_a_comment_a_teammate_moved_off_the_word() {
    if !testing::skip_unless_merge() {
        return;
    }
    for how in ["respell", "respell twice in a group", "transform case"] {
        let mut id = None;
        let mut a = recased_with(how, |d| {
            let comment = Annotation::of_kind("comment").with("body", "hm");
            id = Some(d.annotate(5..10, &comment).unwrap());
        });
        let id = id.unwrap();
        let mut b = a.fork().unwrap();
        b.move_annotation(&id, 11..15).unwrap();
        sync(&mut a, &mut b);
        assert!(a.undo().unwrap(), "{how}");
        assert_eq!(a.block_text(0).unwrap(), "the abcde word", "{how}");
        assert_eq!(a.annotation(&id).unwrap().range, Some(r(11, 15)), "{how}");
        check_cache(&a);
        sync(&mut a, &mut b);
        assert_eq!(b.annotation(&id).unwrap().range, Some(r(11, 15)), "{how}");
        assert!(a.redo().unwrap(), "{how}");
        assert_eq!(a.annotation(&id).unwrap().range, Some(r(11, 15)), "{how}");
        check_cache(&a);
    }
}
