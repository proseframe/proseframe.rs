use crate::model::common;

use crate::model::common::inline as inline_common;

use common::{check_cache, sync};
use inline_common::{attrs, check_inline, doc_with, schema, show};
use proseframe::model::testing;
use proseframe::model::{
    AttrValue, BlockType, InlineChild, InlineFault, InlineRepair, InlineSpec, InstanceKind,
    MarkSpec, ModelError, Payload, Schema, SchemaError, TokenRole,
};
use proseframe::store::Scalar;

#[test]
fn an_inline_container_family_is_instanced_with_no_expansion() {
    let spec = MarkSpec::flag("note").inline_container();
    assert!(spec.inline_container && spec.instanced);
    assert!(!spec.atomic && !spec.annotated);
    assert_eq!(spec.expansion, proseframe::model::Expansion::None);
    assert!(!spec.inclusive);
    assert_eq!(
        spec.instance_kind(),
        None,
        "a token says its kind in its value"
    );

    let schema = schema();
    assert!(schema.inline("footnote").is_some());
    assert!(
        schema.inline("ref").is_none(),
        "an atom family is no inline container"
    );
    assert_eq!(
        schema.inline_instance("footnote:x"),
        Some(("footnote", "x"))
    );
    assert_eq!(schema.instance_of("footnote:x"), None);
    assert_eq!(
        schema.instance_of_mark("footnote:x", &Scalar::from("open")),
        Some(("footnote", "x", InstanceKind::Token(TokenRole::Open)))
    );
    assert_eq!(
        schema.instance_of_mark("footnote:x", &Scalar::from("close")),
        Some(("footnote", "x", InstanceKind::Token(TokenRole::Close)))
    );
    assert_eq!(
        schema.instance_of_mark("footnote:x", &Scalar::Bool(true)),
        None,
        "a value that says no role is no token"
    );
    assert_eq!(
        schema.instance_of_mark("ref:x", &Scalar::Bool(true)),
        Some(("ref", "x", InstanceKind::Atomic))
    );
}

#[test]
fn the_schema_refuses_what_an_inline_container_cannot_be() {
    let mut schema = schema();
    assert!(matches!(
        schema.add_inline(InlineSpec::container("a:b")),
        Err(SchemaError::InvalidName(_))
    ));
    assert!(matches!(
        schema.add_inline(InlineSpec::container("footnote")),
        Err(SchemaError::DuplicateMark(_))
    ));
    assert!(matches!(
        schema.add_inline(InlineSpec::container("ref")),
        Err(SchemaError::DuplicateMark(_)),
    ));
    assert!(matches!(
        schema.add_inline(InlineSpec::container("text-note").attr(
            proseframe::model::AttrSpec::new("body", proseframe::model::AttrKind::Text)
        )),
        Err(SchemaError::InvalidSpec { .. })
    ));
    assert!(matches!(
        schema.add_inline(InlineSpec::container("table")),
        Err(SchemaError::InvalidSpec { .. })
    ));
    assert!(matches!(
        schema.add_mark(MarkSpec::flag("both").atomic().inline_container()),
        Err(SchemaError::InvalidSpec { .. })
    ));
    let mut aside = Schema::builtin();
    aside
        .add_block(proseframe::model::BlockSpec::container("aside").instanced())
        .unwrap();
    assert!(matches!(
        aside.add_inline(InlineSpec::container("aside")),
        Err(SchemaError::InvalidSpec { .. })
    ));
    schema
        .add_mark(MarkSpec::flag("bare").inline_container())
        .unwrap();
    assert!(schema.inline("bare").unwrap().attrs.is_empty());
}

#[test]
fn a_node_is_two_tokens_two_role_marks_and_an_object() {
    let mut d = doc_with("See the note.");
    let id = d
        .insert_inline(5, "footnote", &attrs(&[("label", "1")]))
        .unwrap();
    assert_eq!(show(&d), "|See []the note.");
    assert_eq!(d.len(), 16);

    let node = d.inline(&id).unwrap();
    assert_eq!((node.open, node.close, node.depth), (5, 6, 0));
    assert_eq!(node.parent, None);
    assert_eq!(node.block, 0);
    assert_eq!(node.family(), "footnote");
    assert_eq!(d.inline_nodes(), vec![node.clone()]);
    assert_eq!(d.inline_attrs(&id)["label"], AttrValue::from("1"));
    assert!(d.has_object(&id.stored_name()));
    assert!(d.inline_problems().is_empty());

    let runs = d.block_runs(0).unwrap();
    let tokens: Vec<_> = runs.iter().filter_map(|run| run.token()).collect();
    assert_eq!(
        tokens,
        vec![(&id, TokenRole::Open), (&id, TokenRole::Close)]
    );
    for run in runs.iter().filter(|run| run.token().is_some()) {
        assert_eq!(run.len(), 1);
        assert_eq!(run.instances.len(), 1);
    }
    assert!(!d.is_atom_at(5) && !d.is_atom_at(6), "a token is no atom");
    let open = d.inline_token_at(5).unwrap();
    assert_eq!((open.role, open.paired), (TokenRole::Open, true));
    assert_eq!(d.inline_token_at(6).unwrap().role, TokenRole::Close);
    assert_eq!(d.inline_token_at(4), None);

    assert!(d.inline_at(5).is_empty());
    assert_eq!(d.inline_at(6), vec![node]);
    assert!(d.inline_at(7).is_empty());
    check_inline(&d);
}

#[test]
fn insert_is_one_undo_entry_and_redo_brings_the_same_instance_back() {
    let mut d = doc_with("See the note.");
    let before = d.spans();
    let id = d
        .insert_inline(5, "footnote", &attrs(&[("label", "1")]))
        .unwrap();
    assert_eq!(d.undo_depth(), 1, "tokens, marks and object are one entry");

    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), before);
    assert!(d.inline(&id).is_none());
    assert!(!d.has_object(&id.stored_name()));
    assert!(d.inline_problems().is_empty());
    check_inline(&d);

    assert!(d.redo().unwrap());
    assert_eq!(d.inline(&id).unwrap().open, 5);
    assert_eq!(d.inline_attrs(&id)["label"], AttrValue::from("1"));
    check_inline(&d);

    assert!(d.undo().unwrap());
    assert!(d.redo().unwrap());
    assert_eq!(show(&d), "|See []the note.");
    assert_eq!(d.inline(&id).unwrap().close, 6);
    check_inline(&d);
}

#[test]
fn wrap_puts_tokens_around_text_and_unwrap_takes_them_away() {
    let mut d = doc_with("See the note.");
    let id = d.wrap_inline(5..13, "footnote", &attrs(&[])).unwrap();
    assert_eq!(show(&d), "|See [the note].");
    let node = d.inline(&id).unwrap();
    assert_eq!((node.open, node.close), (5, 14));
    assert_eq!(node.content(), proseframe::model::Range::new(6, 14));
    assert_eq!(
        d.inline_children(&node),
        vec![InlineChild::Text((6..14).into())]
    );
    for run in d.block_runs(0).unwrap().iter() {
        if run.text == "the note" {
            assert!(run.instances.is_empty(), "{run:?}");
        }
    }
    assert_eq!(d.undo_depth(), 1);
    check_inline(&d);

    d.close_history();
    d.unwrap_inline(&id).unwrap();
    assert_eq!(show(&d), "|See the note.");
    assert!(d.inline(&id).is_none());
    assert!(!d.has_object(&id.stored_name()));
    assert!(d.inline_problems().is_empty());
    check_inline(&d);

    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|See [the note].");
    assert_eq!(d.inline(&id).unwrap().close, 14);
    check_inline(&d);
}

#[test]
fn remove_takes_the_node_its_content_and_what_it_holds() {
    let mut d = doc_with("A (see Smith, Perry) B");
    let group = d.wrap_inline(3..21, "group", &attrs(&[])).unwrap();
    let smith = d.wrap_inline(9..14, "member", &attrs(&[])).unwrap();
    let chip = d
        .insert_atom(10, "ref", &Payload::new().with("text", "Smith"))
        .unwrap();
    assert_eq!(show(&d), "|A [(see [◆Smith], Perry)] B");
    let before = d.spans();
    d.close_history();

    d.remove_inline(&group).unwrap();
    assert_eq!(show(&d), "|A  B");
    for id in [&group, &smith] {
        assert!(!d.has_object(&id.stored_name()), "{id} went with it");
    }
    assert!(
        d.atom(&chip).is_none(),
        "the chip went with it, metadata and all"
    );
    assert!(d.inline_problems().is_empty(), "{:?}", d.inline_problems());
    check_inline(&d);

    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), before);
    assert!(d.inline(&group).is_some() && d.inline(&smith).is_some());
    assert_eq!(d.atom(&chip).unwrap().meta.str("text"), Some("Smith"));
    check_inline(&d);
}

#[test]
fn nested_nodes_read_as_a_tree_with_their_children() {
    let mut d = doc_with("(see Smith, p. 41; Perry)");
    let group = d.wrap_inline(1..26, "group", &attrs(&[])).unwrap();
    let smith = d.wrap_inline(7..19, "member", &attrs(&[])).unwrap();
    let perry = d.wrap_inline(23..28, "member", &attrs(&[])).unwrap();
    let smith_chip = d
        .insert_atom(8, "ref", &Payload::new().with("text", "Smith"))
        .unwrap();
    assert_eq!(show(&d), "|[(see [◆Smith, p. 41]; [Perry])]");
    let group_node = d.inline(&group).unwrap();
    let smith_node = d.inline(&smith).unwrap();
    let perry_node = d.inline(&perry).unwrap();
    assert_eq!(group_node.depth, 0);
    assert_eq!(
        (smith_node.depth, smith_node.parent.as_ref()),
        (1, Some(&group))
    );
    assert_eq!(perry_node.parent.as_ref(), Some(&group));
    assert_eq!(
        d.inline_nodes(),
        vec![group_node.clone(), smith_node.clone(), perry_node.clone()]
    );

    assert_eq!(
        d.inline_children(&group_node),
        vec![
            InlineChild::Text((2..7).into()),
            InlineChild::Inline(smith_node.clone()),
            InlineChild::Text((22..24).into()),
            InlineChild::Inline(perry_node.clone()),
            InlineChild::Text((31..32).into()),
        ]
    );
    assert_eq!(
        d.inline_children(&smith_node),
        vec![
            InlineChild::Atom {
                id: smith_chip,
                pos: 8
            },
            InlineChild::Text((9..21).into()),
        ]
    );
    assert_eq!(d.inline_at(10), vec![smith_node, group_node.clone()]);
    assert_eq!(d.inline_at(23), vec![group_node.clone()]);
    assert_eq!(d.inline_at(24), vec![group_node], "before Perry's open");
    check_inline(&d);
}

#[test]
fn an_empty_node_and_two_adjacent_nodes_keep_typing_where_it_is_typed() {
    let mut d = doc_with("ab");
    let one = d.insert_inline(2, "footnote", &attrs(&[])).unwrap();
    let two = d.insert_inline(4, "footnote", &attrs(&[])).unwrap();
    assert_eq!(show(&d), "|a[][]b");
    d.insert(3, "x").unwrap();
    d.insert(5, "y").unwrap();
    d.insert(7, "z").unwrap();
    assert_eq!(show(&d), "|a[x]y[z]b");
    let first = d.inline(&one).unwrap();
    let second = d.inline(&two).unwrap();
    assert_eq!(
        d.inline_children(&first),
        vec![InlineChild::Text((3..4).into())]
    );
    assert_eq!(
        d.inline_children(&second),
        vec![InlineChild::Text((7..8).into())]
    );
    assert!(d.inline_at(5).is_empty(), "y is between them");
    for run in d.block_runs(0).unwrap().iter() {
        if run.token().is_none() {
            assert!(
                run.instances.is_empty(),
                "typed text carries no token: {run:?}"
            );
        }
    }
    check_inline(&d);
}

#[test]
fn a_wrap_that_would_cross_a_node_or_a_block_is_refused() {
    let mut d = doc_with("one two three");
    let id = d.wrap_inline(5..8, "footnote", &attrs(&[])).unwrap();
    assert_eq!(show(&d), "|one [two] three");
    for range in [3..7, 6..12, 5..9, 6..10] {
        assert!(
            matches!(
                d.wrap_inline(range.clone(), "footnote", &attrs(&[])),
                Err(ModelError::BadInlineEdit(_))
            ),
            "{range:?}"
        );
    }
    d.wrap_inline(5..10, "group", &attrs(&[])).unwrap();
    d.wrap_inline(7..10, "member", &attrs(&[])).unwrap();
    assert_eq!(show(&d), "|one [[[two]]] three");
    assert_eq!(d.inline_at(9).len(), 3);
    assert!(d.inline(&id).is_some());

    d.split_block(4, BlockType::Paragraph).unwrap();
    assert!(matches!(
        d.wrap_inline(2..8, "footnote", &attrs(&[])),
        Err(ModelError::BadInlineEdit(_))
    ));
    assert!(matches!(
        d.wrap_inline(4..6, "footnote", &attrs(&[])),
        Err(ModelError::BadInlineEdit(_))
    ));
    assert!(matches!(
        d.insert_inline(2, "ref", &attrs(&[])),
        Err(ModelError::NotAnInlineFamily(_))
    ));
    check_inline(&d);
}

#[test]
fn attributes_are_checked_set_one_key_at_a_time_and_undone() {
    let mut d = doc_with("note");
    assert!(matches!(
        d.insert_inline(1, "footnote", &attrs(&[("color", "red")])),
        Err(ModelError::Schema(SchemaError::UnknownAttr { .. }))
    ));
    let id = d.insert_inline(1, "footnote", &attrs(&[])).unwrap();
    assert_eq!(
        d.inline_attrs(&id),
        attrs(&[("label", "")]),
        "a key left out reads at its default"
    );
    d.close_history();
    d.set_inline_attrs(&id, &attrs(&[("label", "2")])).unwrap();
    assert_eq!(d.inline_attrs(&id)["label"], AttrValue::from("2"));
    assert!(matches!(
        d.set_inline_attrs(&id, &[("label".to_owned(), AttrValue::Int(3))].into()),
        Err(ModelError::Schema(SchemaError::InvalidAttr { .. }))
    ));
    let depth = d.undo_depth();
    d.set_inline_attrs(&id, &attrs(&[("label", "2")])).unwrap();
    assert_eq!(
        d.undo_depth(),
        depth,
        "a value already there writes nothing"
    );
    assert!(d.undo().unwrap());
    assert_eq!(d.inline_attrs(&id)["label"], AttrValue::from(""));
    let unknown = proseframe::model::InstanceId::new("footnote");
    assert!(matches!(
        d.set_inline_attrs(&unknown, &attrs(&[])),
        Err(ModelError::UnknownInline(_))
    ));
    check_inline(&d);
}

#[test]
fn a_deleted_close_breaks_the_node_and_its_content_reads_as_its_parents() {
    let mut d = doc_with("(see Smith)");
    let group = d
        .wrap_inline(1..12, "group", &attrs(&[("style", "short")]))
        .unwrap();
    let member = d.wrap_inline(7..12, "member", &attrs(&[])).unwrap();
    assert_eq!(show(&d), "|[(see [Smith])]");
    d.close_history();
    d.delete(15..16).unwrap();
    assert_eq!(show(&d), "|¦(see [Smith])");
    assert!(d.inline(&group).is_none());
    let node = d.inline(&member).unwrap();
    assert_eq!((node.depth, node.parent), (0, None));
    assert!(!d.inline_token_at(1).unwrap().paired);
    let problems = d.inline_problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].id, group);
    assert_eq!(problems[0].fault, InlineFault::Unclosed);
    assert_eq!((problems[0].open, problems[0].close), (Some(1), None));
    assert_eq!(problems[0].attrs["style"], AttrValue::from("short"));
    check_inline(&d);

    assert!(d.undo().unwrap());
    d.close_history();
    d.delete(1..2).unwrap();
    assert_eq!(show(&d), "|(see [Smith])¦");
    assert_eq!(d.inline_problems()[0].fault, InlineFault::Unopened);
    check_inline(&d);
}

#[test]
fn deleting_a_whole_node_as_text_leaves_it_dangling_with_its_attributes() {
    let mut d = doc_with("A note here.");
    let id = d
        .wrap_inline(3..7, "footnote", &attrs(&[("label", "4")]))
        .unwrap();
    d.close_history();
    d.delete(3..9).unwrap();
    assert_eq!(show(&d), "|A  here.");
    let problems = d.inline_problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].fault, InlineFault::Dangling);
    assert_eq!(problems[0].attrs["label"], AttrValue::from("4"));
    assert!(matches!(
        d.repair_inline(&id, InlineRepair::Restore),
        Err(ModelError::BadInlineEdit(_))
    ));
    check_inline(&d);
    assert!(d.undo().unwrap());
    assert!(
        d.inline(&id).is_some(),
        "undo brings the same instance back"
    );
    assert!(d.inline_problems().is_empty());

    d.close_history();
    d.delete(3..9).unwrap();
    d.repair_inline(&id, InlineRepair::Unwrap).unwrap();
    assert!(d.inline_problems().is_empty());
    assert!(!d.has_object(&id.stored_name()));
    check_inline(&d);
}

#[test]
fn restore_closes_at_the_end_of_the_parent_or_opens_at_its_start() {
    let mut d = doc_with("x (see Smith, p. 4) y");
    let group = d.wrap_inline(3..20, "group", &attrs(&[])).unwrap();
    let member = d.wrap_inline(9..17, "member", &attrs(&[])).unwrap();
    assert_eq!(show(&d), "|x [(see [Smith, p]. 4)] y");
    d.close_history();

    d.delete(18..19).unwrap();
    assert_eq!(show(&d), "|x [(see ¦Smith, p. 4)] y");
    d.close_history();
    d.repair_inline(&member, InlineRepair::Restore).unwrap();
    assert_eq!(show(&d), "|x [(see [Smith, p. 4)]] y");
    assert_eq!(d.inline(&member).unwrap().parent.as_ref(), Some(&group));
    assert!(d.inline_problems().is_empty());
    check_inline(&d);
    assert!(d.undo().unwrap(), "the restore is one undo entry");
    assert_eq!(show(&d), "|x [(see ¦Smith, p. 4)] y");
    assert!(d.undo().unwrap());
    assert_eq!(show(&d), "|x [(see [Smith, p]. 4)] y");

    d.close_history();
    d.delete(3..4).unwrap();
    assert_eq!(show(&d), "|x (see [Smith, p]. 4)¦ y");
    d.repair_inline(&group, InlineRepair::Restore).unwrap();
    assert_eq!(show(&d), "|[x (see [Smith, p]. 4)] y");
    assert!(d.inline_problems().is_empty());
    let spans = d.spans();
    d.repair_inline(&group, InlineRepair::Restore).unwrap();
    assert_eq!(d.spans(), spans);
    check_inline(&d);
}

#[test]
fn unwrap_and_remove_of_a_broken_node_keep_or_take_what_restore_would_make() {
    let mut d = doc_with("x (see Smith) y");
    let group = d.wrap_inline(3..14, "group", &attrs(&[])).unwrap();
    d.close_history();
    d.delete(15..16).unwrap();
    assert_eq!(show(&d), "|x ¦(see Smith) y");
    let broken = d.scratch_copy();

    d.repair_inline(&group, InlineRepair::Unwrap).unwrap();
    assert_eq!(show(&d), "|x (see Smith) y");
    assert!(d.inline_problems().is_empty());
    check_inline(&d);
    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), broken.spans());

    d.close_history();
    d.repair_inline(&group, InlineRepair::Remove).unwrap();
    assert_eq!(show(&d), "|x ");
    assert!(d.inline_problems().is_empty());
    assert!(!d.has_object(&group.stored_name()));
    check_inline(&d);
    assert!(d.undo().unwrap());
    assert_eq!(d.spans(), broken.spans());
    check_inline(&d);

    let unknown = proseframe::model::InstanceId::new("group");
    assert!(matches!(
        d.repair_inline(&unknown, InlineRepair::Remove),
        Err(ModelError::UnknownInline(_))
    ));
}

#[test]
fn a_node_split_across_blocks_is_spanning_and_restore_keeps_the_opens_half() {
    let mut d = doc_with("a long note b");
    let id = d.wrap_inline(3..12, "footnote", &attrs(&[])).unwrap();
    d.close_history();
    d.split_block(9, BlockType::Paragraph).unwrap();
    assert_eq!(show(&d), "|a ¦long |note¦ b");
    let problems = d.inline_problems();
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].fault, InlineFault::Spanning);
    assert_eq!((problems[0].open, problems[0].close), (Some(3), Some(14)));
    check_inline(&d);

    d.repair_inline(&id, InlineRepair::Restore).unwrap();
    assert_eq!(show(&d), "|a [long ]|note b");
    assert!(d.inline_problems().is_empty());
    check_inline(&d);
}

#[test]
fn atoms_beside_and_inside_nodes_keep_their_claims() {
    let mut d = doc_with("ab");
    let before = d
        .insert_atom(2, "ref", &Payload::new().with("text", "x"))
        .unwrap();
    let node = d.insert_inline(3, "footnote", &attrs(&[])).unwrap();
    let inside = d
        .insert_atom(4, "ref", &Payload::new().with("text", "y"))
        .unwrap();
    let after = d
        .insert_atom(6, "ref", &Payload::new().with("text", "z"))
        .unwrap();
    assert_eq!(show(&d), "|a◆[◆]◆b");
    assert_eq!(d.atom(&before).unwrap().position(), Some(2));
    assert_eq!(d.atom(&inside).unwrap().position(), Some(4));
    assert_eq!(d.atom(&after).unwrap().position(), Some(6));
    assert_eq!(d.atoms().len(), 3);
    let n = d.inline(&node).unwrap();
    assert_eq!(
        d.inline_children(&n),
        vec![InlineChild::Atom {
            id: inside.clone(),
            pos: 4
        }]
    );
    for pos in [3, 5] {
        assert!(!d.is_atom_at(pos));
        assert!(d.atoms_at(pos).is_empty());
    }
    check_inline(&d);
}

#[test]
fn save_and_load_keep_nodes() {
    if !testing::skip_unless_persist() {
        return;
    }
    let mut d = doc_with("See the note.");
    let id = d
        .wrap_inline(5..13, "footnote", &attrs(&[("label", "1")]))
        .unwrap();
    let bytes = d.save().unwrap();
    let loaded = testing::reload(&bytes, schema()).unwrap();
    assert_eq!(loaded.inline_nodes(), d.inline_nodes());
    assert_eq!(loaded.inline_attrs(&id), d.inline_attrs(&id));
    check_inline(&loaded);

    let plain = testing::reload(&bytes, Schema::builtin()).unwrap();
    assert!(plain.inline_nodes().is_empty());
    assert!(plain.inline_problems().is_empty());
    assert!(plain.has_object(&id.stored_name()));
    assert_eq!(
        plain.text().matches('\u{fffc}').count(),
        3,
        "root marker and two tokens"
    );
    let back = testing::reload_with_schema(&mut testing::without_history(&mut d), schema());
    assert_eq!(back.inline_nodes(), d.inline_nodes());
}

#[test]
fn a_copy_to_another_store_keeps_nodes() {
    let mut d = doc_with("See the note.");
    d.wrap_inline(5..13, "footnote", &attrs(&[("label", "1")]))
        .unwrap();
    let copy = d.copy_to(testing::fresh_store()).unwrap();
    assert_eq!(copy.inline_nodes(), d.inline_nodes());
    check_inline(&copy);
}

#[test]
fn two_replicas_that_insert_a_node_at_one_place_get_two_whole_pairs() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..20 {
        let mut a = doc_with("ab");
        let mut b = a.fork().unwrap();
        let one = a.insert_inline(2, "footnote", &attrs(&[])).unwrap();
        let two = b.insert_inline(2, "footnote", &attrs(&[])).unwrap();
        sync(&mut a, &mut b);
        for d in [&a, &b] {
            assert_eq!(show(d), "|a[][]b");
            assert!(d.inline(&one).is_some() && d.inline(&two).is_some());
            assert!(d.inline_problems().is_empty());
            check_inline(d);
        }
        assert_eq!(a.inline_nodes(), b.inline_nodes());
    }
}

#[test]
fn concurrent_typing_at_each_side_of_each_token_lands_where_it_was_typed() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..20 {
        let mut base = doc_with("ab");
        let id = base.wrap_inline(2..2, "footnote", &attrs(&[])).unwrap();
        base.insert(3, "n").unwrap();
        let mut base = testing::without_history(&mut base);
        assert_eq!(show(&base), "|a[n]b");
        let mut a = base.fork().unwrap();
        let mut b = base.fork().unwrap();
        a.insert(2, "W").unwrap();
        a.insert(4, "X").unwrap();
        b.insert(4, "Y").unwrap();
        b.insert(6, "Z").unwrap();
        sync(&mut a, &mut b);
        for d in [&a, &b] {
            assert_eq!(show(d), "|aW[XnY]Zb");
            let node = d.inline(&id).unwrap();
            assert_eq!(
                d.inline_children(&node),
                vec![InlineChild::Text((4..7).into())]
            );
            check_inline(d);
        }
    }
}

#[test]
fn a_node_deleted_while_a_peer_types_inside_leaves_the_typing_and_reports_the_node() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = doc_with("a note b");
    let id = base
        .wrap_inline(3..7, "footnote", &attrs(&[("label", "7")]))
        .unwrap();
    let mut base = testing::without_history(&mut base);
    let mut a = base.fork().unwrap();
    let mut b = base.fork().unwrap();
    a.delete(3..9).unwrap();
    b.insert(6, "XY").unwrap();
    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(show(d), "|a XY b", "the typing is the paragraph's");
        let problems = d.inline_problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].id, id);
        assert_eq!(problems[0].fault, InlineFault::Dangling);
        assert_eq!(problems[0].attrs["label"], AttrValue::from("7"));
        check_inline(d);
    }

    let mut a = base.fork().unwrap();
    let mut b = base.fork().unwrap();
    a.remove_inline(&id).unwrap();
    b.insert(6, "XY").unwrap();
    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(show(d), "|a XY b");
        assert!(d.inline_problems().is_empty());
        check_inline(d);
    }
}

#[test]
fn a_close_deleted_while_a_peer_types_after_it_reads_unclosed() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = doc_with("a note b");
    let id = base.wrap_inline(3..7, "footnote", &attrs(&[])).unwrap();
    let mut base = testing::without_history(&mut base);
    let mut a = base.fork().unwrap();
    let mut b = base.fork().unwrap();
    a.delete(8..9).unwrap();
    b.insert(9, "XY").unwrap();
    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(show(d), "|a ¦noteXY b");
        let problems = d.inline_problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].fault, InlineFault::Unclosed);
        check_inline(d);
    }
    a.repair_inline(&id, InlineRepair::Restore).unwrap();
    assert_eq!(show(&a), "|a [noteXY b]");
    check_inline(&a);
}

#[test]
fn two_replicas_that_wrap_crossing_ranges_read_the_same_first_opened_tree() {
    if !testing::skip_unless_merge() {
        return;
    }
    for _ in 0..10 {
        let mut base = doc_with("one two three");
        let mut base = testing::without_history(&mut base);
        let mut a = base.fork().unwrap();
        let mut b = base.fork().unwrap();
        let first = a.wrap_inline(1..8, "footnote", &attrs(&[])).unwrap();
        let second = b.wrap_inline(5..14, "footnote", &attrs(&[])).unwrap();
        sync(&mut a, &mut b);
        for d in [&a, &b] {
            assert_eq!(show(d), "|[one ¦two] three¦");
            assert!(d.inline(&first).is_some(), "the one opened first wins");
            let problems = d.inline_problems();
            assert_eq!(problems.len(), 1);
            assert_eq!(problems[0].id, second);
            assert_eq!(problems[0].fault, InlineFault::Crossing);
            check_inline(d);
        }
        assert_eq!(a.inline_problems(), b.inline_problems());
    }
}

#[test]
fn a_peers_enter_inside_a_node_leaves_both_halves_broken() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut base = doc_with("a long note b");
    let id = base.wrap_inline(3..12, "footnote", &attrs(&[])).unwrap();
    let mut base = testing::without_history(&mut base);
    let mut a = base.fork().unwrap();
    let mut b = base.fork().unwrap();
    a.split_block(9, BlockType::Paragraph).unwrap();
    b.insert(4, "X").unwrap();
    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(show(d), "|a ¦Xlong |note¦ b");
        let problems = d.inline_problems();
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].id, id);
        assert_eq!(problems[0].fault, InlineFault::Spanning);
        check_inline(d);
    }
}

#[test]
fn undoing_your_node_after_a_merge_keeps_the_peers_typing_inside() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("a note b");
    let mut b = a.fork().unwrap();
    let id = a.wrap_inline(3..7, "footnote", &attrs(&[])).unwrap();
    sync(&mut a, &mut b);
    b.insert(6, "XY").unwrap();
    sync(&mut a, &mut b);
    assert_eq!(show(&a), "|a [noXYte] b");
    assert!(a.undo().unwrap());
    assert_eq!(show(&a), "|a noXYte b");
    assert!(a.inline(&id).is_none());
    assert!(a.inline_problems().is_empty());
    check_inline(&a);
    sync(&mut a, &mut b);
    check_inline(&b);
}

#[test]
fn concurrent_changes_to_two_attributes_keep_both() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut a = doc_with("a note b");
    let id = a.wrap_inline(3..7, "group", &attrs(&[])).unwrap();
    let mut a = testing::without_history(&mut a);
    let mut b = a.fork().unwrap();
    a.set_inline_attrs(&id, &attrs(&[("style", "short")]))
        .unwrap();
    b.set_inline_attrs(&id, &attrs(&[("prefix", "see")]))
        .unwrap();
    sync(&mut a, &mut b);
    for d in [&a, &b] {
        assert_eq!(
            d.inline_attrs(&id),
            attrs(&[("prefix", "see"), ("style", "short")])
        );
    }
}

#[test]
fn the_repair_command_repairs_and_carries_the_selection() {
    use proseframe::engine::{Command, Editor, Platform, Rejection, Selection, SurfaceConfig};
    let mut d = doc_with("x (see) y");
    let id = d.wrap_inline(3..8, "group", &attrs(&[])).unwrap();
    d.close_history();
    d.delete(9..10).unwrap();
    assert_eq!(show(&d), "|x ¦(see) y");
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema());
    let mut editor = Editor::with_document(testing::without_history(&mut d), config);
    editor
        .execute(Command::MoveTo {
            pos: 11,
            extend: false,
        })
        .unwrap();
    let outcome = editor
        .execute(Command::RepairInline {
            id: id.clone(),
            how: InlineRepair::Unwrap,
        })
        .unwrap();
    assert!(outcome.is_applied());
    assert_eq!(show(editor.document()), "|x (see) y");
    assert_eq!(
        editor.selection(),
        Selection::caret(10),
        "the caret followed the y"
    );
    let unknown = proseframe::model::InstanceId::new("group");
    let outcome = editor
        .execute(Command::RepairInline {
            id: unknown.clone(),
            how: InlineRepair::Remove,
        })
        .unwrap();
    assert_eq!(
        outcome.rejection(),
        Some(&Rejection::UnknownInline(unknown))
    );
    check_cache(editor.document());
}
