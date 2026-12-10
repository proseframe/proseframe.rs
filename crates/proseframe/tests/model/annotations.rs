use crate::model::common;

use common::{check_cache, doc_with, meta, para, r, show, sync, tagged, tags};
use proseframe::model::testing;
use proseframe::model::{
    Annotation, BlockType, Document, Expansion, InstanceId, Mark, MarkSpec, ModelError, Schema,
    Span, builtin,
};

#[test]
fn split_inside_tagged_span_while_other_types_inside() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("hello world");
    let id = a.annotate(1..12, &meta("theme-1", "alice")).unwrap();
    let mut b = a.fork().unwrap();

    a.split_block(6, BlockType::Paragraph).unwrap();
    b.insert(8, "XX").unwrap();

    sync(&mut a, &mut b);

    assert_eq!(show(&a), "|hello| wXXorld");
    assert_eq!(
        a.spans(),
        vec![
            para(),
            tagged("hello", &[&id]),
            para(),
            tagged(" wXXorld", &[&id]),
        ]
    );
    let app = a.annotation(&id).unwrap();
    assert_eq!(app.range, Some(r(1, 15)));
    assert_eq!(app.payload().str("label"), Some("theme-1"));
    assert_eq!(app.payload().str("author"), Some("alice"));
    check_cache(&a);
    check_cache(&b);
}

#[test]
fn delete_tagged_span_while_other_types_inside() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("abc XYZ def");
    let id = a.annotate(5..8, &meta("theme-1", "alice")).unwrap();
    let mut b = a.fork().unwrap();

    a.delete(5..8).unwrap();
    b.insert(7, "q").unwrap();

    sync(&mut a, &mut b);

    assert_eq!(show(&a), "|abc q def");
    assert_eq!(
        a.spans(),
        vec![
            para(),
            Span::text("abc "),
            tagged("q", &[&id]),
            Span::text(" def"),
        ]
    );
    assert_eq!(a.annotation(&id).unwrap().range, Some(r(5, 6)));
    assert_eq!(a.annotations_at(5), vec![id.clone()]);
    assert!(a.annotations_at(4).is_empty());
}

#[test]
fn delete_tagged_span_while_other_types_at_boundary() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("abc XYZ def");
    let id = a.annotate(5..8, &meta("theme-1", "alice")).unwrap();
    let mut b = a.fork().unwrap();

    a.delete(5..8).unwrap();
    b.insert(8, "!").unwrap();

    sync(&mut a, &mut b);

    assert_eq!(show(&a), "|abc ! def");
    assert_eq!(a.spans(), vec![para(), Span::text("abc ! def")]);
    let app = a.annotation(&id).unwrap();
    assert_eq!(app.range, None, "the annotation should be dangling");
    assert!(app.is_dangling());
    assert_eq!(app.payload().str("label"), Some("theme-1"));
    assert_eq!(tags(&a).len(), 1, "the payload survives the dangle");
    check_cache(&a);

    a.remove_annotation(&id).unwrap();
    assert!(tags(&a).is_empty());
    assert!(matches!(
        a.remove_annotation(&id),
        Err(ModelError::UnknownAnnotation(_))
    ));
}

#[test]
fn concurrent_overlapping_tags_both_survive() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("abcdefgh");
    let mut b = a.fork().unwrap();

    let id_a = a.annotate(1..6, &meta("theme-a", "alice")).unwrap();
    let id_b = b.annotate(3..9, &meta("theme-b", "bob")).unwrap();

    sync(&mut a, &mut b);

    assert_eq!(
        a.spans(),
        vec![
            para(),
            tagged("ab", &[&id_a]),
            tagged("cde", &[&id_a, &id_b]),
            tagged("fgh", &[&id_b]),
        ]
    );
    let by_id = |id: &InstanceId| a.annotation(id).unwrap();
    assert_eq!(by_id(&id_a).range, Some(r(1, 6)));
    assert_eq!(by_id(&id_a).payload().str("label"), Some("theme-a"));
    assert_eq!(by_id(&id_b).range, Some(r(3, 9)));
    assert_eq!(by_id(&id_b).payload().str("author"), Some("bob"));
    let at = a.annotations_at(4);
    assert_eq!(at.len(), 2);
    assert!(at.contains(&id_a) && at.contains(&id_b));
    check_cache(&a);
    check_cache(&b);
}

#[test]
fn typing_at_tag_boundaries_stays_outside() {
    let mut a = doc_with("abc XYZ def");
    let id = a.annotate(5..8, &meta("theme-1", "alice")).unwrap();

    a.insert(5, "<").unwrap();
    a.insert(9, ">").unwrap();

    assert_eq!(show(&a), "|abc <XYZ> def");
    assert_eq!(
        a.spans(),
        vec![
            para(),
            Span::text("abc <"),
            tagged("XYZ", &[&id]),
            Span::text("> def"),
        ]
    );
    assert_eq!(a.annotation(&id).unwrap().range, Some(r(6, 9)));
    check_cache(&a);
}

#[test]
fn a_payload_key_is_editable_and_undoable() {
    let mut a = doc_with("abc");
    let id = a.annotate(1..3, &meta("theme-1", "alice")).unwrap();
    let note = |a: &Document| {
        a.annotation(&id)
            .unwrap()
            .payload()
            .str("note")
            .map(str::to_owned)
    };
    assert_eq!(note(&a), None);
    a.set_annotation_payload(&id, "note", "interesting")
        .unwrap();
    assert_eq!(note(&a).as_deref(), Some("interesting"));
    assert!(a.remove_annotation_payload(&id, "note").unwrap());
    assert_eq!(note(&a), None);
    assert!(a.undo().unwrap());
    assert_eq!(note(&a).as_deref(), Some("interesting"));
    check_cache(&a);
}

#[test]
fn bold_expands_after_but_not_before() {
    let mut a = doc_with("hello world");
    a.configure_expansion("bold", Expansion::After);
    a.set_mark(1..6, &Mark::flag(builtin::BOLD), true).unwrap();

    a.insert(6, "!").unwrap();
    a.insert(1, ">").unwrap();

    assert_eq!(show(&a), "|>hello! world");
    assert_eq!(
        a.spans(),
        vec![
            para(),
            Span::text(">"),
            Span::formatted("hello!", &[Mark::flag(builtin::BOLD)]),
            Span::text(" world"),
        ]
    );
    assert!(a.marks_at(3).contains(&Mark::flag(builtin::BOLD)));
    assert!(a.marks_at(1).is_empty());
    check_cache(&a);
}

#[test]
fn expansion_is_configurable_per_key() {
    let mut a = doc_with("hello world");
    a.configure_expansion("bold", Expansion::None);
    a.set_mark(1..6, &Mark::flag(builtin::BOLD), true).unwrap();
    a.insert(6, "!").unwrap();
    assert_eq!(
        a.spans(),
        vec![
            para(),
            Span::formatted("hello", &[Mark::flag(builtin::BOLD)]),
            Span::text("! world"),
        ]
    );
    a.set_mark(
        8..13,
        &Mark::with_attr(builtin::LINK, "href", "https://example.com"),
        true,
    )
    .unwrap();
    assert_eq!(
        a.marks_at(9),
        [Mark::with_attr(
            builtin::LINK,
            "href",
            "https://example.com"
        )]
        .into_iter()
        .collect()
    );
    a.set_mark(1..6, &Mark::flag(builtin::BOLD), false).unwrap();
    assert_eq!(a.spans()[1], Span::text("hello! "));
    check_cache(&a);
}

fn commenting() -> Document {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("comment").annotated())
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "hello world").unwrap();
    doc
}

#[test]
fn an_annotation_is_a_kind_a_payload_and_a_range() {
    let mut d = commenting();
    let id = d
        .annotate(
            7..12,
            &Annotation::of_kind("comment").with("body", "whose world?"),
        )
        .unwrap();

    assert_eq!(id.family(), "comment", "the family is the kind");
    let a = d.annotation(&id).unwrap();
    assert_eq!(a.kind(), "comment");
    assert_eq!(a.payload().str("body"), Some("whose world?"));
    assert_eq!(a.range, Some(r(7, 12)));
    assert_eq!(d.annotations_at(8), vec![id.clone()]);
    assert!(d.annotations_at(2).is_empty());
    assert_eq!(d.annotations(), vec![a]);
    assert_eq!(d.annotations(), d.annotations_uncached().unwrap());
    check_cache(&d);

    d.set_annotation_payload(&id, "resolved", true).unwrap();
    assert_eq!(
        d.annotation(&id).unwrap().payload().bool("resolved"),
        Some(true)
    );
    d.undo().unwrap();
    assert_eq!(d.annotation(&id).unwrap().payload().get("resolved"), None);

    d.delete(7..12).unwrap();
    let a = d.annotation(&id).unwrap();
    assert!(a.is_dangling());
    assert_eq!(a.payload().str("body"), Some("whose world?"));

    d.remove_annotation(&id).unwrap();
    assert!(d.annotations().is_empty());
    assert!(matches!(
        d.remove_annotation(&id),
        Err(ModelError::UnknownAnnotation(_))
    ));
}

#[test]
fn moving_an_annotation_keeps_its_payload_and_gives_a_dangling_one_its_mark_back() {
    let mut d = commenting();
    let body = Annotation::of_kind("comment").with("body", "hm");
    let id = d.annotate(7..12, &body).unwrap();
    let version = d.version();
    for refused in [
        d.move_annotation(&InstanceId::from_parts("comment", "nobody"), r(1, 6)),
        d.move_annotation(&id, r(3, 3)),
        d.move_annotation(&id, r(1, 99)),
    ] {
        assert!(refused.is_err());
    }
    assert_eq!(d.version(), version, "nothing written");
    d.move_annotation(&id, r(1, 6)).unwrap();
    assert_eq!(d.annotation(&id).unwrap().range, Some(r(1, 6)));
    assert_eq!(d.annotation(&id).unwrap().annotation, body);
    assert_eq!(d.annotations_at(8), Vec::<InstanceId>::new());
    d.delete(1..6).unwrap();
    assert!(d.annotation(&id).unwrap().is_dangling());
    d.move_annotation(&id, r(2, 5)).unwrap();
    assert_eq!(d.annotation(&id).unwrap().range, Some(r(2, 5)));
    assert_eq!(d.annotations(), d.annotations_uncached().unwrap());
    check_cache(&d);
}

#[test]
fn an_undeclared_kind_is_refused() {
    let mut d = commenting();
    assert!(matches!(
        d.annotate(1..4, &Annotation::of_kind("highlight")),
        Err(ModelError::NotAnAnnotationFamily(_))
    ));
    assert!(matches!(
        d.annotate(1..4, &Annotation::of_kind(builtin::BOLD)),
        Err(ModelError::NotAnAnnotationFamily(_))
    ));
    assert!(d.annotations().is_empty());
}

#[test]
fn annotating_while_a_peer_types_inside_covers_what_they_typed() {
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

    assert_eq!(a.text_range(1..14), "hello woXXrld");
    let annotated = a.annotation(&id).unwrap();
    assert_eq!(
        annotated.range,
        Some(r(7, 14)),
        "one mark, and the peer's text is inside it"
    );
    assert_eq!(a.annotations().len(), 1, "one mark, not two");
    assert_eq!(b.annotations(), a.annotations());
    check_cache(&a);
    check_cache(&b);
}

#[test]
fn a_peers_insert_at_an_annotations_boundary_keeps_one_mark_and_converges() {
    if !testing::skip_unless_merge() {
        return;
    }
    for at in [7_usize, 12] {
        let mut a = commenting();
        let mut b = a.fork().unwrap();

        let id = a
            .annotate(7..12, &Annotation::of_kind("comment").with("body", "hm"))
            .unwrap();
        b.insert(at, "XX").unwrap();

        sync(&mut a, &mut b);

        assert_eq!(a.annotations().len(), 1, "one mark at {at}");
        assert_eq!(b.annotations(), a.annotations(), "converged at {at}");
        let annotated = a.annotation(&id).unwrap();
        assert_eq!(annotated.payload().str("body"), Some("hm"));
        let range = annotated.range.unwrap();
        assert!(
            range.len() == 5 || range.len() == 7,
            "either the peer's text is inside or it is not, nothing else: {range:?}"
        );
        assert_eq!(
            a.text_range(range).replace("XX", ""),
            "world",
            "whatever the tie, the annotation still covers its own text"
        );
        check_cache(&a);
        check_cache(&b);
    }
}

#[test]
fn undoing_your_own_annotation_after_a_merge_leaves_the_peers_alone() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = commenting();
    let mut b = a.fork().unwrap();

    let mine = a
        .annotate(7..12, &Annotation::of_kind("comment").with("body", "mine"))
        .unwrap();
    let theirs = b
        .annotate(
            7..12,
            &Annotation::of_kind("comment").with("body", "theirs"),
        )
        .unwrap();

    sync(&mut a, &mut b);
    assert_eq!(a.annotations().len(), 2);

    assert!(a.undo().unwrap());
    let left: Vec<_> = a.annotations();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].id, theirs);
    assert_eq!(left[0].payload().str("body"), Some("theirs"));
    assert_eq!(
        left[0].range,
        Some(r(7, 12)),
        "the peer's mark is untouched"
    );
    assert!(a.annotation(&mine).is_none());
    check_cache(&a);

    sync(&mut a, &mut b);
    assert_eq!(b.annotations(), a.annotations());
    check_cache(&b);
}

#[test]
fn one_annotation_by_id_reads_what_every_annotation_reads() {
    let mut d = doc_with("hello world and more");
    let a = d.annotate(1..6, &meta("a", "ann")).unwrap();
    d.annotate(7..12, &meta("b", "bob")).unwrap();
    let agree = |d: &Document| {
        let all = d.annotations();
        assert!(!all.is_empty());
        for one in all {
            assert_eq!(d.annotation(&one.id), Some(one));
        }
    };
    agree(&d);
    d.insert(3, "XX").unwrap();
    agree(&d);
    assert_eq!(d.annotation(&a).and_then(|x| x.range), Some(r(1, 8)));
    d.delete(1..4).unwrap();
    agree(&d);
    d.remove_annotation(&a).unwrap();
    assert_eq!(d.annotation(&a), None);
    agree(&d);
    assert!(d.undo().unwrap());
    agree(&d);
    assert!(d.annotation(&a).is_some());
    check_cache(&d);
}

#[test]
fn restoring_an_annotation_keeps_its_identity_payload_and_dangling_state() {
    let mut doc = doc_with("hello world");
    let annotation = meta("theme-1", "alice")
        .with("note", "a note")
        .with("time", 42i64);
    let id = doc.annotate(1..6, &annotation).unwrap();
    let before = doc.annotation(&id).unwrap();
    doc.remove_annotation(&id).unwrap();
    doc.restore_annotation(&id, before.range, &before.annotation)
        .unwrap();
    assert_eq!(doc.annotation(&id), Some(before));
    assert!(
        doc.restore_annotation(&id, Some(r(1, 6)), &annotation)
            .is_err()
    );
    doc.remove_annotation(&id).unwrap();
    doc.restore_annotation(&id, None, &annotation).unwrap();
    assert_eq!(doc.annotation(&id).unwrap().range, None);
    assert_eq!(doc.annotation(&id).unwrap().annotation, annotation);
    check_cache(&doc);
}

#[test]
fn restoring_refuses_a_mismatched_family_or_invalid_range_without_writing() {
    let mut doc = doc_with("hello");
    let annotation = meta("theme-1", "alice");
    let id = InstanceId::from_parts("other", "restored");
    assert!(
        doc.restore_annotation(&id, Some(r(1, 3)), &annotation)
            .is_err()
    );
    let id = InstanceId::from_parts(&annotation.kind, "restored");
    assert!(
        doc.restore_annotation(&id, Some(r(1, 99)), &annotation)
            .is_err()
    );
    assert!(doc.annotations().is_empty());
}
