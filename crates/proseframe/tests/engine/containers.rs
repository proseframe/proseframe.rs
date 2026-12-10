use crate::engine::common::editors::{caret, document_of, every_block, type_str};
use crate::support::attrs;
use std::collections::BTreeMap;

use proseframe::engine::{Command, Editor, Outcome, Rejection};
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, Block, BlockSpec, ContainerId, Document, MarkSpec, ModelError,
    Schema, SchemaError, builtin,
};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("aside")
                .instanced()
                .isolating()
                .attr(
                    AttrSpec::new("tone", AttrKind::Enum(vec!["info".into(), "warn".into()]))
                        .with_default("info"),
                )
                .attr(AttrSpec::new("label", AttrKind::Str).with_default("")),
        )
        .unwrap()
        .add_block(
            BlockSpec::container("section")
                .instanced()
                .attr(AttrSpec::new("title", AttrKind::Str).with_default("")),
        )
        .unwrap()
        .add_mark(MarkSpec::flag("citation").atomic())
        .unwrap();
    schema
}

fn document(blocks: &[(Block, &str)]) -> Document {
    document_of(schema(), blocks)
}

fn editor(blocks: &[(Block, &str)]) -> Editor {
    Editor::with_document(document(blocks), every_block(&schema()))
}

fn p(parents: &[&str]) -> Block {
    Block::new(builtin::PARAGRAPH).with_parents(parents.iter().copied())
}

fn shape(doc: &Document) -> Vec<(Vec<String>, String)> {
    (0..doc.block_count())
        .map(|i| {
            (
                doc.block(i).unwrap().block.parents,
                doc.block_text(i).unwrap(),
            )
        })
        .collect()
}

fn chain(parents: &[&str]) -> Vec<String> {
    parents.iter().map(|p| (*p).to_owned()).collect()
}

fn text_start(doc: &Document, index: usize) -> usize {
    doc.block(index).unwrap().text_range().start
}

fn text_end(doc: &Document, index: usize) -> usize {
    doc.block(index).unwrap().text_range().end
}

const A: &str = "aside:a";
const B: &str = "aside:b";
const A2: &str = "aside:c";

#[test]
fn an_instanced_container_is_named_with_its_id() {
    let schema = schema();
    assert_eq!(schema.parent_spec("aside:7f3c").unwrap().name, "aside");
    assert_eq!(
        schema.container_instance("aside:7f3c"),
        Some(("aside", "7f3c"))
    );
    assert_eq!(schema.container_instance("aside"), None);
    assert_eq!(schema.container_instance("aside:"), None);
    assert_eq!(schema.container_instance("blockquote:7f3c"), None);
    assert!(schema.parent_spec("blockquote:7f3c").is_none());

    assert!(schema.validate_block(&p(&["aside:7f3c"])).is_ok());
    assert!(
        schema
            .validate_block(&p(&[builtin::BLOCKQUOTE, "aside:7f3c", "section:1"]))
            .is_ok()
    );
    assert_eq!(
        schema.validate_block(&p(&["aside"])),
        Err(SchemaError::MissingInstanceId {
            block: builtin::PARAGRAPH.into(),
            parent: "aside".into()
        })
    );
    assert!(matches!(
        schema.validate_block(&p(&["blockquote:7f3c"])),
        Err(SchemaError::NotAParent { .. })
    ));

    let id = ContainerId::parse("aside:7f3c").unwrap();
    assert_eq!((id.name(), id.id()), ("aside", "7f3c"));
    assert_eq!(id.entry(), "aside:7f3c");
    assert_ne!(ContainerId::new("aside"), ContainerId::new("aside"));
}

#[test]
fn a_spec_whose_properties_do_not_go_together_is_refused() {
    let invalid = |spec: BlockSpec| {
        let mut schema = Schema::builtin();
        matches!(
            schema.add_block(spec),
            Err(SchemaError::InvalidSpec { .. } | SchemaError::InvalidName(_))
        )
    };
    assert!(invalid(BlockSpec::text("callout").instanced()));
    assert!(invalid(
        BlockSpec::container("panel").attr(AttrSpec::new("tone", AttrKind::Str))
    ));
    assert!(invalid(BlockSpec::container("grid").table().instanced()));
    assert!(invalid(BlockSpec::container("a:b").instanced()));

    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("note").annotated()).unwrap();
    assert!(matches!(
        schema.add_block(BlockSpec::container("note").instanced()),
        Err(SchemaError::InvalidSpec { .. })
    ));
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("note").instanced())
        .unwrap();
    assert!(matches!(
        schema.add_mark(MarkSpec::flag("note").annotated()),
        Err(SchemaError::InvalidSpec { .. })
    ));

    assert!(BlockSpec::container("x").instanced().selectable);
    assert!(
        !BlockSpec::container("x")
            .instanced()
            .selectable(false)
            .selectable
    );
    assert!(!BlockSpec::container("x").selectable);
}

#[test]
fn two_adjacent_instances_are_two_containers() {
    let doc = document(&[
        (p(&[]), "zero"),
        (p(&[A]), "one"),
        (p(&[A]), "two"),
        (p(&[B]), "three"),
        (p(&[builtin::BLOCKQUOTE]), "four"),
        (p(&[builtin::BLOCKQUOTE]), "five"),
    ]);
    let a = doc.container_at(text_start(&doc, 2), 0).unwrap();
    assert_eq!(a.entry, A);
    assert_eq!(a.blocks, 1..3);
    assert_eq!(a.id(), ContainerId::parse(A));
    assert_eq!(a.name(), "aside");
    assert_eq!(
        a.range,
        proseframe::model::Range::new(doc.block(1).unwrap().range.start, text_end(&doc, 2))
    );
    let b = doc.container_at(text_start(&doc, 3), 0).unwrap();
    assert_eq!(b.blocks, 3..4);
    let quote = doc.container_at(text_start(&doc, 5), 0).unwrap();
    assert_eq!((quote.blocks.clone(), quote.id()), (4..6, None));
    assert_eq!(doc.container_at(text_start(&doc, 0), 0), None);
    assert_eq!(
        doc.containers(),
        vec![
            ContainerId::parse(A).unwrap(),
            ContainerId::parse(B).unwrap()
        ]
    );
    assert_eq!(
        doc.container_blocks(&ContainerId::parse(A).unwrap()),
        vec![1, 2]
    );
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
}

#[test]
fn typing_at_the_seam_lands_in_the_instance_the_caret_is_in() {
    let mut ed = editor(&[(p(&[A]), "one"), (p(&[B]), "two")]);
    let end = text_end(ed.document(), 0);
    caret(&mut ed, end);
    type_str(&mut ed, "x");
    let start = text_start(ed.document(), 1);
    caret(&mut ed, start);
    type_str(&mut ed, "y");
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[A]), "onex".to_owned()),
            (chain(&[B]), "ytwo".to_owned())
        ]
    );
}

#[test]
fn enter_at_the_seam_splits_inside_the_instance_and_undo_takes_it_back() {
    let start = vec![(p(&[A]), "one"), (p(&[B]), "two")];
    let mut ed = editor(&start);
    let before = shape(ed.document());
    let end = text_end(ed.document(), 0);
    caret(&mut ed, end);
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "x");
    let at_b = text_start(ed.document(), 2);
    caret(&mut ed, at_b);
    ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[A]), "one".to_owned()),
            (chain(&[A]), "x".to_owned()),
            (chain(&[B]), String::new()),
            (chain(&[B]), "two".to_owned()),
        ]
    );
    for _ in 0..3 {
        ed.execute(Command::Undo).unwrap();
    }
    assert_eq!(shape(ed.document()), before);
}

#[test]
fn two_instances_two_replicas_insert_at_one_place_stay_two_after_the_merge() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut left = document(&[(p(&[]), "top")]);
    let mut right = left.fork().unwrap();
    for (doc, entry, text) in [(&mut left, A, "left"), (&mut right, B, "right")] {
        let end = doc.len();
        doc.split_block(end, p(&[entry])).unwrap();
        let end = doc.len();
        doc.insert(end, text).unwrap();
    }
    left.merge(&mut right).unwrap();
    right.merge(&mut left).unwrap();
    assert_eq!(shape(&left), shape(&right));
    let shape = shape(&left);
    assert_eq!(shape.len(), 3);
    let a = shape.iter().position(|(c, _)| c == &chain(&[A])).unwrap();
    let b = shape.iter().position(|(c, _)| c == &chain(&[B])).unwrap();
    assert_eq!(
        left.container_at(text_start(&left, a), 0).unwrap().blocks,
        a..a + 1
    );
    assert_eq!(
        left.container_at(text_start(&left, b), 0).unwrap().blocks,
        b..b + 1
    );
    assert_eq!(left.containers().len(), 2);
}

#[test]
fn two_instances_stay_two_through_save_and_load() {
    if !testing::skip_unless_persist() {
        return;
    }
    let mut doc = document(&[(p(&[A]), "one"), (p(&[B]), "two")]);
    let bytes = doc.save().unwrap();
    let loaded = testing::reload(&bytes, schema()).unwrap();
    assert_eq!(shape(&loaded), shape(&doc));
    assert_eq!(
        loaded
            .container_at(text_start(&loaded, 0), 0)
            .unwrap()
            .blocks,
        0..1
    );
    assert_eq!(loaded.containers(), doc.containers());
}

fn applied(outcome: Outcome) -> proseframe::engine::command::Applied {
    match outcome {
        Outcome::Applied(applied) => applied,
        Outcome::Rejected(r) => panic!("rejected: {r:?}"),
        Outcome::Forward(c) => panic!("passed on: {c:?}"),
    }
}

fn rejected(outcome: Outcome) -> Rejection {
    match outcome {
        Outcome::Rejected(r) => r,
        Outcome::Applied(_) => panic!("applied"),
        Outcome::Forward(c) => panic!("passed on: {c:?}"),
    }
}

fn wrap(ed: &mut Editor, name: &str, with: &[(&str, &str)]) -> ContainerId {
    applied(
        ed.execute(Command::WrapInContainer {
            name: name.to_owned(),
            attrs: attrs(with),
        })
        .unwrap(),
    )
    .container
    .expect("the new instance")
}

#[test]
fn wrapping_makes_a_new_instance_around_the_selected_blocks() {
    let mut ed = editor(&[(p(&[]), "one"), (p(&[]), "two"), (p(&[]), "three")]);
    let (from, to) = (text_start(ed.document(), 0), text_end(ed.document(), 1));
    ed.execute(Command::MoveTo {
        pos: from,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: to,
        extend: true,
    })
    .unwrap();
    let id = wrap(&mut ed, "aside", &[("tone", "warn")]);
    let entry = id.entry();
    assert_eq!(id.name(), "aside");
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[&entry]), "one".to_owned()),
            (chain(&[&entry]), "two".to_owned()),
            (chain(&[]), "three".to_owned()),
        ]
    );
    assert_eq!(
        ed.document().container_attrs(&id),
        attrs(&[("tone", "warn"), ("label", "")])
    );
    assert_eq!(ed.selection().range().start, from);

    let inner = wrap(&mut ed, "section", &[]);
    assert_eq!(
        ed.document().block(0).unwrap().block.parents,
        chain(&[&entry, &inner.entry()])
    );
    assert!(ed.document().validate().is_empty());

    ed.execute(Command::Undo).unwrap();
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().block(0).unwrap().block.parents, chain(&[]));
    assert!(!ed.document().has_object(&entry));
}

#[test]
fn wrapping_is_refused_where_the_reference_finds_no_wrapping() {
    let item = Block::new(builtin::BULLET_ITEM);
    let mut ed = editor(&[(item.clone(), "item"), (p(&[]), "after")]);
    let start = text_start(ed.document(), 0);
    caret(&mut ed, start);
    assert_eq!(
        rejected(
            ed.execute(Command::WrapInContainer {
                name: "aside".into(),
                attrs: BTreeMap::new()
            })
            .unwrap()
        ),
        Rejection::CannotWrap
    );
    for (name, with, why) in [
        (
            builtin::BLOCKQUOTE,
            attrs(&[]),
            "only an instanced container",
        ),
        ("aside", attrs(&[("tone", "loud")]), "not one of"),
        ("aside", attrs(&[("mood", "x")]), "no attribute"),
    ] {
        let Rejection::ContainerSchema(error) = rejected(
            ed.execute(Command::WrapInContainer {
                name: name.into(),
                attrs: with,
            })
            .unwrap(),
        ) else {
            panic!("a schema refusal");
        };
        assert!(error.to_string().contains(why), "{error}");
    }

    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("card")
                .instanced()
                .attr(AttrSpec::new("source", AttrKind::Str)),
        )
        .unwrap();
    assert!(matches!(
        schema.validate_container_attrs("card", &attrs(&[]), true),
        Err(SchemaError::MissingAttr { .. })
    ));
    assert!(
        schema
            .validate_container_attrs("card", &attrs(&[]), false)
            .is_ok()
    );
}

#[test]
fn attributes_are_read_with_their_defaults_and_written_key_by_key() {
    let mut ed = editor(&[(p(&[A]), "one")]);
    let a = ContainerId::parse(A).unwrap();
    assert_eq!(
        ed.document().container_attrs(&a),
        attrs(&[("tone", "info"), ("label", "")])
    );
    applied(
        ed.execute(Command::SetContainerAttrs {
            container: a.clone(),
            attrs: attrs(&[("tone", "warn")]),
        })
        .unwrap(),
    );
    applied(
        ed.execute(Command::SetContainerAttrs {
            container: a.clone(),
            attrs: attrs(&[("label", "Note")]),
        })
        .unwrap(),
    );
    assert_eq!(
        ed.document().container_attrs(&a),
        attrs(&[("tone", "warn"), ("label", "Note")])
    );
    assert_eq!(
        ed.document().object_get(&[A, "tone"]).unwrap().as_str(),
        Some("warn")
    );
}

#[test]
fn attributes_are_checked_on_write() {
    let mut ed = editor(&[(p(&[A]), "one")]);
    let a = ContainerId::parse(A).unwrap();
    for (with, error) in [
        (
            attrs(&[("tone", "loud")]),
            "\"aside\".tone: \"loud\" is not one of [\"info\", \"warn\"]",
        ),
        (
            attrs(&[("mood", "x")]),
            "\"aside\" has no attribute \"mood\"",
        ),
    ] {
        let Rejection::ContainerSchema(e) = rejected(
            ed.execute(Command::SetContainerAttrs {
                container: a.clone(),
                attrs: with.clone(),
            })
            .unwrap(),
        ) else {
            panic!("a schema refusal");
        };
        assert_eq!(e.to_string(), error);
        assert!(matches!(
            ed.document_mut().set_container_attrs(&a, &with),
            Err(ModelError::Schema(_))
        ));
    }
    let tone = Some(AttrValue::from("warn"));
    assert!(
        ed.document_mut()
            .set_container_attrs(&a, &attrs(&[("tone", "warn")]))
            .is_ok()
    );
    assert_eq!(ed.document().container_attrs(&a).get("tone"), tone.as_ref());
    let gone = ContainerId::parse("aside:gone").unwrap();
    assert_eq!(
        rejected(
            ed.execute(Command::SetContainerAttrs {
                container: gone.clone(),
                attrs: attrs(&[("tone", "warn")]),
            })
            .unwrap()
        ),
        Rejection::UnknownContainer(gone)
    );
}

#[test]
fn an_attribute_change_is_an_undo_step_of_its_own_and_groups_like_any_command() {
    let mut ed = editor(&[(p(&[A]), "one")]);
    let a = ContainerId::parse(A).unwrap();
    let end = text_end(ed.document(), 0);
    caret(&mut ed, end);
    type_str(&mut ed, "x");
    let set = |ed: &mut Editor, tone: &str| {
        applied(
            ed.execute(Command::SetContainerAttrs {
                container: a.clone(),
                attrs: attrs(&[("tone", tone)]),
            })
            .unwrap(),
        );
    };
    set(&mut ed, "warn");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().container_attrs(&a)["tone"], "info".into());
    assert_eq!(ed.document().block_text(0).unwrap(), "onex");
    ed.execute(Command::Redo).unwrap();
    assert_eq!(ed.document().container_attrs(&a)["tone"], "warn".into());

    let mut ed = editor(&[(p(&[A]), "one")]);
    ed.set_time_ms(1_000);
    set(&mut ed, "warn");
    ed.set_time_ms(1_100);
    set(&mut ed, "info");
    ed.set_time_ms(1_200);
    set(&mut ed, "warn");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().container_attrs(&a)["tone"], "info".into());
    assert!(!ed.document().can_undo());
    let mut ed = editor(&[(p(&[A]), "one")]);
    ed.set_time_ms(1_000);
    set(&mut ed, "warn");
    ed.set_time_ms(5_000);
    set(&mut ed, "info");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().container_attrs(&a)["tone"], "warn".into());

    let mut ed = editor(&[(p(&[A]), "one")]);
    let end = text_end(ed.document(), 0);
    caret(&mut ed, end);
    ed.grouped(|ed| {
        ed.execute(Command::InsertText("!".into()))?;
        ed.execute(Command::SetContainerAttrs {
            container: a.clone(),
            attrs: attrs(&[("label", "Note")]),
        })?;
        Ok(())
    })
    .unwrap();
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().block_text(0).unwrap(), "one");
    assert_eq!(ed.document().container_attrs(&a)["label"], "".into());
    assert!(!ed.document().can_undo());
}

#[test]
fn concurrent_changes_to_two_attributes_both_survive_a_merge() {
    if !testing::skip_unless_merge() {
        return;
    }
    let a = ContainerId::parse(A).unwrap();
    let mut left = document(&[(p(&[A]), "one")]);
    left.set_container_attrs(&a, &attrs(&[("label", "start")]))
        .unwrap();
    let mut right = left.fork().unwrap();
    left.set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    right
        .set_container_attrs(&a, &attrs(&[("label", "Note")]))
        .unwrap();
    left.merge(&mut right).unwrap();
    right.merge(&mut left).unwrap();
    let want = attrs(&[("tone", "warn"), ("label", "Note")]);
    assert_eq!(left.container_attrs(&a), want);
    assert_eq!(right.container_attrs(&a), want);
}

#[test]
fn an_attribute_a_peer_wrote_that_the_spec_does_not_declare_is_read_away() {
    let a = ContainerId::parse(A).unwrap();
    let mut doc = document(&[(p(&[A]), "one")]);
    doc.set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    doc.object_put(&[A, "mood"], "grim").unwrap();
    assert_eq!(doc.object_get(&[A, "mood"]).unwrap().as_str(), Some("grim"));
    assert_eq!(
        doc.container_attrs(&a),
        attrs(&[("tone", "warn"), ("label", "")])
    );
}

#[test]
fn an_instance_whose_blocks_are_gone_keeps_its_side_object_and_undo_brings_it_back() {
    let a = ContainerId::parse(A).unwrap();
    let mut ed = editor(&[(p(&[]), "zero"), (p(&[A]), "one"), (p(&[]), "two")]);
    applied(
        ed.execute(Command::SetContainerAttrs {
            container: a.clone(),
            attrs: attrs(&[("tone", "warn")]),
        })
        .unwrap(),
    );
    ed.set_time_ms(10_000);
    let gone = ed.document().block(1).unwrap().range;
    ed.document_mut().delete(gone).unwrap();
    assert!(ed.document().container_blocks(&a).is_empty());
    assert!(ed.document().containers().is_empty());
    assert!(ed.document().has_object(A));
    assert_eq!(ed.document().container_attrs(&a)["tone"], "warn".into());
    assert_eq!(
        rejected(
            ed.execute(Command::SetContainerAttrs {
                container: a.clone(),
                attrs: attrs(&[("tone", "info")]),
            })
            .unwrap()
        ),
        Rejection::UnknownContainer(a.clone())
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().container_blocks(&a), vec![1]);
    assert_eq!(ed.document().container_attrs(&a)["tone"], "warn".into());
}

const S: &str = "section:s";

#[test]
fn a_command_that_cuts_an_instance_in_two_gives_the_part_after_the_cut_its_own_id() {
    let s = ContainerId::parse(S).unwrap();
    let mut ed = editor(&[(p(&[S]), "one"), (p(&[S]), "two"), (p(&[S]), "three")]);
    applied(
        ed.execute(Command::SetContainerAttrs {
            container: s.clone(),
            attrs: attrs(&[("title", "T")]),
        })
        .unwrap(),
    );
    let middle = text_start(ed.document(), 1);
    caret(&mut ed, middle);
    applied(ed.execute(Command::Lift).unwrap());
    let shape = shape(ed.document());
    assert_eq!(shape[0], (chain(&[S]), "one".to_owned()));
    assert_eq!(shape[1], (chain(&[]), "two".to_owned()));
    let fresh = &shape[2].0[0];
    assert_ne!(fresh, S);
    let fresh = ContainerId::parse(fresh).unwrap();
    assert_eq!(fresh.name(), "section");
    assert_eq!(ed.document().container_attrs(&fresh)["title"], "T".into());
    assert_eq!(ed.document().containers().len(), 2);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape_of(&ed), vec![chain(&[S]), chain(&[S]), chain(&[S])]);
}

fn shape_of(ed: &Editor) -> Vec<Vec<String>> {
    shape(ed.document()).into_iter().map(|(c, _)| c).collect()
}

#[test]
fn an_instance_a_merge_left_in_two_runs_is_read_not_repaired() {
    let mut ed = editor(&[(p(&[S]), "one"), (p(&[]), "two"), (p(&[S]), "three")]);
    let s = ContainerId::parse(S).unwrap();
    assert_eq!(ed.document().container_blocks(&s), vec![0, 2]);
    assert_eq!(ed.document().containers(), vec![s.clone()]);
    let first = text_start(ed.document(), 0);
    assert_eq!(ed.document().container_at(first, 0).unwrap().blocks, 0..1);
    let last = text_start(ed.document(), 2);
    assert_eq!(ed.document().container_at(last, 0).unwrap().blocks, 2..3);
    let at = text_end(ed.document(), 1);
    caret(&mut ed, at);
    type_str(&mut ed, "!");
    assert_eq!(shape_of(&ed), vec![chain(&[S]), chain(&[]), chain(&[S])]);
    assert!(ed.document().validate().is_empty());
}

fn key(ed: &mut Editor, name: &str) -> Outcome {
    let stroke = proseframe::engine::Keystroke::parse(name).unwrap();
    ed.handle_key(&stroke).unwrap()
}

#[test]
fn two_sections_join_at_the_seam_and_undo_brings_the_second_back_with_its_id() {
    let s2 = "section:t";
    let mut ed = editor(&[(p(&[S]), "aa"), (p(&[s2]), "bb")]);
    let second = ContainerId::parse(s2).unwrap();
    ed.document_mut()
        .set_container_attrs(&second, &attrs(&[("title", "two")]))
        .unwrap();
    ed.set_time_ms(10_000);
    let at = text_start(ed.document(), 1);
    caret(&mut ed, at);
    key(&mut ed, "backspace");
    assert_eq!(shape_of(&ed), vec![chain(&[S]), chain(&[S])]);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape_of(&ed), vec![chain(&[S]), chain(&[s2])]);
    assert_eq!(
        ed.document().container_attrs(&second)["title"],
        "two".into()
    );
}

#[test]
fn enter_on_an_empty_block_in_the_middle_of_a_section_splits_it_into_two_instances() {
    let mut ed = editor(&[(p(&[S]), "aa"), (p(&[S]), ""), (p(&[S]), "cc")]);
    let s = ContainerId::parse(S).unwrap();
    ed.document_mut()
        .set_container_attrs(&s, &attrs(&[("title", "T")]))
        .unwrap();
    let at = text_start(ed.document(), 1);
    caret(&mut ed, at);
    key(&mut ed, "enter");
    let after = shape_of(&ed);
    assert_eq!(after[0], chain(&[S]));
    assert_eq!(after[1], after[2]);
    assert_ne!(after[1], chain(&[S]));
    let fresh = ContainerId::parse(&after[1][0]).unwrap();
    assert_eq!(ed.document().container_attrs(&fresh)["title"], "T".into());
    key(&mut ed, "enter");
    let after = shape_of(&ed);
    assert_eq!(after[1], chain(&[]));
    assert_eq!(after[2][0], fresh.entry());
}

use proseframe::engine::Selection;

fn select_container(ed: &mut Editor, index: usize, level: usize) -> Outcome {
    let pos = ed.document().block(index).unwrap().range.start;
    ed.execute(Command::SelectNode {
        pos,
        level: Some(level),
    })
    .unwrap()
}

#[test]
fn a_selectable_container_is_selected_whole_by_its_first_marker_and_level() {
    let q = builtin::BLOCKQUOTE;
    let mut ed = editor(&[
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[q]), "cc"),
        (p(&[q, B]), "dd"),
        (p(&[]), "qq"),
    ]);
    applied(select_container(&mut ed, 1, 0));
    let doc = ed.document();
    let a = doc.container_at(text_start(doc, 1), 0).unwrap();
    assert_eq!(
        ed.selection(),
        Selection::Node {
            pos: a.range.start,
            level: Some(0),
            end: a.range.end
        }
    );
    assert_eq!(ed.selection().range(), a.range);
    assert_eq!(ed.selection().node_level(), Some(0));
    assert_eq!(ed.node_selection_blocks(), Some(1..3));
    assert_eq!(ed.document().selection(), Some(a.range));

    applied(select_container(&mut ed, 4, 1));
    assert_eq!(ed.node_selection_blocks(), Some(4..5));

    for (index, level) in [(1, 1), (2, 0), (3, 0), (4, 0), (0, 0)] {
        assert_eq!(
            rejected(select_container(&mut ed, index, level)),
            Rejection::NotThisHandler,
            "block {index} level {level}"
        );
    }
    assert_eq!(ed.node_selection_blocks(), Some(4..5));
}

#[test]
fn a_container_said_not_to_be_selectable_is_not() {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced().selectable(false))
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema.clone());
    doc.set_block_type(0, p(&[A])).unwrap();
    doc.insert(1, "aa").unwrap();
    let mut ed = Editor::with_document(testing::without_history(&mut doc), every_block(&schema));
    assert_eq!(
        rejected(select_container(&mut ed, 0, 0)),
        Rejection::NotThisHandler
    );
}

#[test]
fn enter_over_a_selected_container_makes_a_paragraph_after_it_or_before_it_at_the_start_of_its_parent()
 {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[]), "qq")]);
    applied(select_container(&mut ed, 1, 0));
    key(&mut ed, "enter");
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "pp".to_owned()),
            (chain(&[A]), "aa".to_owned()),
            (chain(&[]), String::new()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
    assert_eq!(
        ed.selection(),
        Selection::caret(text_start(ed.document(), 2))
    );

    let mut ed = editor(&[(p(&[A]), "aa"), (p(&[A]), "bb"), (p(&[]), "qq")]);
    ed.document_mut()
        .set_container_attrs(&ContainerId::parse(A).unwrap(), &attrs(&[("tone", "warn")]))
        .unwrap();
    applied(select_container(&mut ed, 0, 0));
    key(&mut ed, "enter");
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), String::new()),
            (chain(&[A]), "aa".to_owned()),
            (chain(&[A]), "bb".to_owned()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
    assert_eq!(
        ed.selection(),
        Selection::caret(text_start(ed.document(), 0))
    );
    assert_eq!(
        ed.document()
            .container_attrs(&ContainerId::parse(A).unwrap())["tone"],
        "warn".into()
    );

    let q = builtin::BLOCKQUOTE;
    let mut ed = editor(&[(p(&[q, A]), "aa"), (p(&[q]), "bb")]);
    applied(select_container(&mut ed, 0, 1));
    key(&mut ed, "enter");
    assert_eq!(
        shape_of(&ed),
        vec![chain(&[q]), chain(&[q, A]), chain(&[q])]
    );

    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa")]);
    applied(select_container(&mut ed, 1, 0));
    key(&mut ed, "enter");
    assert_eq!(shape_of(&ed), vec![chain(&[]), chain(&[A]), chain(&[])]);
    assert_eq!(
        ed.selection(),
        Selection::caret(text_start(ed.document(), 2))
    );
}

#[test]
fn backspace_and_delete_over_a_selected_container_delete_it_and_undo_restores_it_with_its_id_and_attributes()
 {
    for name in ["backspace", "delete"] {
        let mut ed = editor(&[
            (p(&[]), "pp"),
            (p(&[A]), "aa"),
            (p(&[A]), "bb"),
            (p(&[]), "qq"),
        ]);
        let a = ContainerId::parse(A).unwrap();
        ed.document_mut()
            .set_container_attrs(&a, &attrs(&[("tone", "warn"), ("label", "L")]))
            .unwrap();
        ed.set_time_ms(10_000);
        let before = shape(ed.document());
        applied(select_container(&mut ed, 1, 0));
        let selected = ed.selection();
        applied(key(&mut ed, name));
        assert_eq!(
            shape(ed.document()),
            vec![(chain(&[]), "pp".to_owned()), (chain(&[]), "qq".to_owned())],
            "{name}"
        );
        assert!(ed.document().containers().is_empty());
        assert_eq!(
            ed.selection(),
            Selection::caret(text_start(ed.document(), 1)),
            "{name}"
        );
        ed.execute(Command::Undo).unwrap();
        assert_eq!(shape(ed.document()), before, "{name}");
        assert_eq!(ed.document().containers(), vec![a.clone()]);
        assert_eq!(
            ed.document().container_attrs(&a),
            attrs(&[("tone", "warn"), ("label", "L")])
        );
        assert_eq!(ed.selection(), selected, "{name}: selected again");
        ed.execute(Command::Redo).unwrap();
        assert_eq!(shape_of(&ed), vec![chain(&[]), chain(&[])], "{name}");
    }
}

#[test]
fn deleting_a_selected_container_that_is_all_its_parent_holds_leaves_an_empty_paragraph() {
    let mut ed = editor(&[(p(&[A]), "aa"), (p(&[A]), "bb")]);
    applied(select_container(&mut ed, 0, 0));
    applied(key(&mut ed, "backspace"));
    assert_eq!(shape(ed.document()), vec![(chain(&[]), String::new())]);
    assert_eq!(ed.selection(), Selection::caret(1));

    let q = builtin::BLOCKQUOTE;
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[q, A]), "aa"), (p(&[]), "qq")]);
    applied(select_container(&mut ed, 1, 1));
    applied(key(&mut ed, "delete"));
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "pp".to_owned()),
            (chain(&[q]), String::new()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
    assert_eq!(
        ed.selection(),
        Selection::caret(text_start(ed.document(), 1))
    );
}

#[test]
fn typing_over_a_selected_container_replaces_it_and_undo_brings_it_back() {
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
    ];
    let mut ed = editor(&start);
    let before = shape(ed.document());
    applied(select_container(&mut ed, 1, 0));
    let selected = ed.selection();
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "pp".to_owned()),
            (chain(&[]), "x".to_owned()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
    assert_eq!(ed.selection(), Selection::caret(text_end(ed.document(), 1)));
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape(ed.document()), before);
    assert_eq!(ed.selection(), selected);

    applied(
        ed.execute(Command::Paste(
            proseframe::engine::clipboard::ClipboardPayload::plain("yy"),
        ))
        .unwrap(),
    );
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "pp".to_owned()),
            (chain(&[]), "yy".to_owned()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
}

#[test]
fn backspace_after_an_isolating_container_selects_it_and_delete_before_it_does_too() {
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
    ];
    let mut ed = editor(&start);
    let before = shape(ed.document());
    let at = text_start(ed.document(), 3);
    caret(&mut ed, at);
    applied(key(&mut ed, "backspace"));
    assert_eq!(shape(ed.document()), before);
    assert_eq!(ed.selection().node_level(), Some(0));
    assert_eq!(ed.node_selection_blocks(), Some(1..3));
    applied(key(&mut ed, "backspace"));
    assert_eq!(shape_of(&ed), vec![chain(&[]), chain(&[])]);

    let mut ed = editor(&start);
    let at = text_end(ed.document(), 0);
    caret(&mut ed, at);
    applied(key(&mut ed, "delete"));
    assert_eq!(shape(ed.document()), before);
    assert_eq!(ed.node_selection_blocks(), Some(1..3));
}

#[test]
fn arrow_keys_leave_a_selected_container() {
    use proseframe::engine::command::Direction;
    use proseframe::model::tablemap::Axis;
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
    ];
    let vertical = |direction| Command::CaptureArrow {
        axis: Axis::Vertical,
        direction,
        extend: false,
        end_of_textblock: false,
    };
    let arrows: [(&str, Option<Command>, bool); 4] = [
        ("left", None, false),
        ("up", Some(vertical(Direction::Backward)), false),
        ("right", None, true),
        ("down", Some(vertical(Direction::Forward)), true),
    ];
    for (name, command, forward) in arrows {
        let mut ed = editor(&start);
        applied(select_container(&mut ed, 1, 0));
        match command {
            Some(command) => {
                applied(ed.execute(command).unwrap());
            }
            None => {
                applied(key(&mut ed, name));
            }
        }
        let want = if forward {
            text_start(ed.document(), 3)
        } else {
            text_end(ed.document(), 0)
        };
        assert_eq!(ed.selection(), Selection::caret(want), "{name}");
    }
}

#[test]
fn arrow_keys_from_the_block_after_a_container_enter_its_text() {
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
    ];
    let mut ed = editor(&start);
    let at = text_start(ed.document(), 3);
    caret(&mut ed, at);
    key(&mut ed, "left");
    assert_eq!(ed.selection(), Selection::caret(text_end(ed.document(), 2)));
    let mut ed = editor(&start);
    let at = text_end(ed.document(), 0);
    caret(&mut ed, at);
    key(&mut ed, "right");
    assert_eq!(
        ed.selection(),
        Selection::caret(text_start(ed.document(), 1))
    );
}

#[test]
fn select_parent_from_inside_a_selectable_container_selects_it_as_a_node() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[A]), "bb")]);
    let at = text_start(ed.document(), 2) + 1;
    caret(&mut ed, at);
    ed.execute(Command::SelectParentBlock).unwrap();
    ed.execute(Command::SelectParentBlock).unwrap();
    assert_eq!(ed.node_selection_blocks(), Some(1..3));
    assert_eq!(ed.selection().node_level(), Some(0));
}

#[test]
fn a_node_selection_of_a_container_follows_a_peers_edit_inside_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[]), "qq")]);
    applied(select_container(&mut ed, 1, 0));
    let mut other = ed.document_mut().fork().unwrap();
    let at = text_start(&other, 1);
    other.insert(at, "xyz").unwrap();
    ed.merge(&mut other).unwrap();
    let a = ed
        .document()
        .container_at(text_start(ed.document(), 1), 0)
        .unwrap();
    assert_eq!(ed.selection().range(), a.range);
    assert_eq!(ed.document().block_text(1).unwrap(), "xyzaa");
}

#[test]
fn the_quote_toggle_over_a_selected_container_wraps_it_whole_and_lifts_it_back_out() {
    let q = builtin::BLOCKQUOTE;
    let quote = Block::new(builtin::PARAGRAPH).within(q);
    let mut ed = editor(&[
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A, q]), "bb"),
        (p(&[]), "qq"),
    ]);
    applied(select_container(&mut ed, 1, 0));
    assert!(!ed.is_block_active(&quote));
    applied(ed.execute(Command::ToggleBlockType(quote.clone())).unwrap());
    assert_eq!(
        shape_of(&ed),
        vec![chain(&[]), chain(&[q, A]), chain(&[q, A, q]), chain(&[])]
    );
    assert_eq!(ed.selection().node_level(), Some(1));
    assert!(ed.is_block_active(&quote));
    applied(ed.execute(Command::ToggleBlockType(quote)).unwrap());
    assert_eq!(
        shape_of(&ed),
        vec![chain(&[]), chain(&[A]), chain(&[A, q]), chain(&[])]
    );
}

#[test]
fn wrapping_a_selected_container_puts_the_new_one_around_it() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[A]), "bb")]);
    applied(select_container(&mut ed, 1, 0));
    let section = wrap(&mut ed, "section", &[]);
    let s = section.entry();
    assert_eq!(
        shape_of(&ed),
        vec![chain(&[]), chain(&[&s, A]), chain(&[&s, A])]
    );
}

#[test]
fn a_selected_container_in_a_table_cell_is_deleted_and_replaced_inside_the_cell() {
    let mut ed = editor(&[(p(&[]), "pp")]);
    applied(
        ed.execute(Command::InsertTable {
            rows: 1,
            cols: 2,
            header_row: false,
        })
        .unwrap(),
    );
    type_str(&mut ed, "c1");
    let aside = wrap(&mut ed, "aside", &[]);
    let cell = ed.document().container_blocks(&aside)[0];
    let in_cell = ed.document().block(cell).unwrap().block;
    assert!(in_cell.parents.contains(&aside.entry()));
    assert!(in_cell.is_cell());
    let parents_before = in_cell.parents.clone();
    let outer: Vec<String> = parents_before
        .iter()
        .filter(|e| **e != aside.entry())
        .cloned()
        .collect();
    let level = parents_before
        .iter()
        .position(|e| *e == aside.entry())
        .unwrap();

    ed.set_time_ms(10_000);
    applied(select_container(&mut ed, cell, level));
    applied(key(&mut ed, "enter"));
    let next = ed.document().block(cell + 1).unwrap().block;
    assert_eq!(next.parents, outer);
    assert_eq!(next.cell_table(), in_cell.cell_table());
    assert_eq!(next.cell_col(), in_cell.cell_col());
    assert!(ed.document().validate().is_empty());
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().block(cell).unwrap().block, in_cell);

    applied(select_container(&mut ed, cell, level));
    applied(key(&mut ed, "delete"));
    let left = ed.document().block(cell).unwrap();
    assert_eq!(left.block.parents, outer);
    assert!(left.block.is_cell());
    assert_eq!(ed.document().block_text(cell).unwrap(), "");
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    assert!(ed.document().containers().is_empty());
}

#[test]
fn deleting_a_selected_container_that_opens_with_a_table_leaves_no_cell_behind() {
    let mut ed = editor(&[(p(&[A]), "aa")]);
    caret(&mut ed, 1);
    applied(
        ed.execute(Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        })
        .unwrap(),
    );
    let first = ed.document().block(0).unwrap().block;
    assert_eq!(
        first.parents.first().map(String::as_str),
        Some(A),
        "{first:?}"
    );
    applied(select_container(&mut ed, 0, 0));
    applied(key(&mut ed, "backspace"));
    let only = ed.document().block(0).unwrap().block;
    assert_eq!(ed.document().block_count(), 1);
    assert!(only.parents.is_empty() && !only.is_cell(), "{only:?}");
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

use proseframe::engine::{Boundary, NodeRef};

fn move_node(ed: &mut Editor, node: NodeRef, to: Boundary) -> Outcome {
    ed.execute(Command::MoveNode { node, to }).unwrap()
}

fn marker(ed: &Editor, index: usize) -> usize {
    ed.document().block(index).unwrap().range.start
}

fn move_block(ed: &mut Editor, index: usize, to: Boundary) -> Outcome {
    let node = NodeRef::block(marker(ed, index));
    move_node(ed, node, to)
}

fn move_container(ed: &mut Editor, index: usize, level: usize, to: Boundary) -> Outcome {
    let node = NodeRef {
        pos: marker(ed, index),
        level: Some(level),
    };
    move_node(ed, node, to)
}

fn texts(ed: &Editor) -> Vec<String> {
    (0..ed.document().block_count())
        .map(|i| ed.document().block_text(i).unwrap())
        .collect()
}

#[test]
fn a_container_moves_down_and_up_keeping_its_id_and_attributes_as_one_undo_step() {
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
        (p(&[]), "rr"),
    ];
    let mut ed = editor(&start);
    let a = ContainerId::parse(A).unwrap();
    ed.document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    let before = shape(ed.document());
    let node = NodeRef::container(&ed.document().container_at(marker(&ed, 1), 0).unwrap());
    applied(move_node(&mut ed, node, Boundary::new(4, 0)));
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "pp".to_owned()),
            (chain(&[]), "qq".to_owned()),
            (chain(&[A]), "aa".to_owned()),
            (chain(&[A]), "bb".to_owned()),
            (chain(&[]), "rr".to_owned()),
        ]
    );
    assert_eq!(ed.document().containers(), vec![a.clone()]);
    assert_eq!(ed.document().container_attrs(&a)["tone"], "warn".into());
    assert_eq!(ed.node_selection_blocks(), Some(2..4));
    assert_eq!(
        ed.selected_node(),
        Some(NodeRef {
            pos: marker(&ed, 2),
            level: Some(0)
        })
    );
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );

    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape(ed.document()), before);
    ed.execute(Command::Redo).unwrap();
    assert_eq!(texts(&ed), ["pp", "qq", "aa", "bb", "rr"]);

    let node = ed.selected_node().unwrap();
    applied(move_node(&mut ed, node, Boundary::new(0, 0)));
    assert_eq!(texts(&ed), ["aa", "bb", "pp", "qq", "rr"]);
    assert_eq!(shape_of(&ed)[..3], [chain(&[A]), chain(&[A]), chain(&[])]);
    assert_eq!(ed.node_selection_blocks(), Some(0..2));
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(texts(&ed), ["pp", "qq", "aa", "bb", "rr"]);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape(ed.document()), before);
    assert_eq!(ed.document().container_attrs(&a)["tone"], "warn".into());
}

#[test]
fn the_first_block_of_the_document_moves_away_and_back() {
    let start = [(p(&[A]), "aa"), (p(&[]), "pp"), (p(&[]), "qq")];
    let mut ed = editor(&start);
    let before = shape(ed.document());
    let node = NodeRef {
        pos: 0,
        level: Some(0),
    };
    applied(move_node(&mut ed, node, Boundary::new(3, 0)));
    assert_eq!(texts(&ed), ["pp", "qq", "aa"]);
    assert_eq!(shape_of(&ed), [chain(&[]), chain(&[]), chain(&[A])]);
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape(ed.document()), before);
    ed.execute(Command::Redo).unwrap();
    assert_eq!(texts(&ed), ["pp", "qq", "aa"]);
    applied(move_container(&mut ed, 2, 0, Boundary::new(0, 0)));
    assert_eq!(shape(ed.document()), before);
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    applied(move_block(&mut ed, 0, Boundary::new(3, 0)));
    assert_eq!(texts(&ed), ["", "pp", "qq", "aa"]);
    assert_eq!(
        shape_of(&ed),
        [chain(&[A]), chain(&[]), chain(&[]), chain(&[])]
    );
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape(ed.document()), before);
}

#[test]
fn a_node_moves_into_and_out_of_another_container() {
    let q = builtin::BLOCKQUOTE;
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[S]), "s1"),
        (p(&[S]), "s2"),
        (p(&[q]), "q1"),
    ];
    let mut ed = editor(&start);
    let aside = NodeRef {
        pos: marker(&ed, 1),
        level: Some(0),
    };
    assert_eq!(ed.boundaries_at(3), vec![Boundary::new(3, 1)]);
    assert_eq!(
        ed.boundaries_at(4),
        vec![
            Boundary::new(4, 0),
            Boundary::new(4, 1),
            Boundary::in_next(4, 1)
        ]
    );
    applied(move_node(&mut ed, aside, Boundary::new(3, 1)));
    assert_eq!(texts(&ed), ["pp", "s1", "aa", "s2", "q1"]);
    assert_eq!(
        shape_of(&ed),
        [
            chain(&[]),
            chain(&[S]),
            chain(&[S, A]),
            chain(&[S]),
            chain(&[q])
        ]
    );
    assert_eq!(ed.selection().node_level(), Some(1));
    let aside = ed.selected_node().unwrap();
    applied(move_node(&mut ed, aside, Boundary::new(5, 1)));
    assert_eq!(texts(&ed), ["pp", "s1", "s2", "q1", "aa"]);
    assert_eq!(shape_of(&ed)[4], chain(&[q, A]));
    let aside = ed.selected_node().unwrap();
    applied(move_node(&mut ed, aside, Boundary::new(1, 0)));
    assert_eq!(texts(&ed), ["pp", "aa", "s1", "s2", "q1"]);
    assert_eq!(shape(ed.document()), shape(&document(&start)));
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn a_move_is_refused_into_the_node_itself() {
    let mut ed = editor(&[
        (p(&[]), "pp"),
        (p(&[S]), "s1"),
        (p(&[S]), "s2"),
        (p(&[]), "qq"),
    ]);
    let before = shape(ed.document());
    let section = NodeRef {
        pos: marker(&ed, 1),
        level: Some(0),
    };
    for to in [
        Boundary::new(2, 1),
        Boundary::new(1, 1),
        Boundary::new(3, 1),
    ] {
        assert_eq!(
            rejected(move_node(&mut ed, section, to)),
            Rejection::CannotMove,
            "{to:?}"
        );
    }
    assert!(!ed.can(&Command::MoveNode {
        node: section,
        to: Boundary::new(2, 1)
    }));
    assert!(ed.can(&Command::MoveNode {
        node: section,
        to: Boundary::new(4, 0)
    }));
    let inside = text_start(ed.document(), 1);
    assert_eq!(
        rejected(move_node(&mut ed, section, Boundary::new(2, 0))),
        Rejection::CannotMove
    );
    assert_eq!(
        rejected(move_container(&mut ed, 2, 0, Boundary::new(0, 0))),
        Rejection::CannotMove
    );
    assert_eq!(
        rejected(move_node(
            &mut ed,
            NodeRef::block(inside),
            Boundary::new(0, 0)
        )),
        Rejection::CannotMove
    );
    applied(move_node(&mut ed, section, Boundary::new(1, 0)));
    applied(move_node(&mut ed, section, Boundary::new(3, 0)));
    assert_eq!(shape(ed.document()), before);
}

#[test]
fn a_block_atom_and_a_paragraph_move_and_are_selected_where_they_land() {
    let rule = Block::new(builtin::HORIZONTAL_RULE);
    let mut ed = editor(&[(p(&[]), "pp"), (rule, ""), (p(&[A]), "aa"), (p(&[]), "qq")]);
    applied(move_block(&mut ed, 1, Boundary::new(4, 0)));
    let types: Vec<String> = (0..4)
        .map(|i| ed.document().block(i).unwrap().block.type_name)
        .collect();
    assert_eq!(types[3], builtin::HORIZONTAL_RULE);
    assert_eq!(ed.selection(), Selection::node(marker(&ed, 3)));
    applied(move_block(&mut ed, 0, Boundary::new(2, 1)));
    assert_eq!(texts(&ed)[..3], ["aa", "pp", "qq"]);
    assert_eq!(shape_of(&ed)[..2], [chain(&[A]), chain(&[A])]);
    let pp = ed.document().block(1).unwrap().text_range();
    assert_eq!(ed.selection(), Selection::new(pp.start, pp.end));
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn a_moved_node_keeps_its_marks_and_its_inline_atoms() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "bold "), (p(&[]), "qq")]);
    let (from, to) = (text_start(ed.document(), 1), text_end(ed.document(), 1));
    ed.execute(Command::MoveTo {
        pos: from,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: to,
        extend: true,
    })
    .unwrap();
    ed.execute(Command::ToggleFormat(proseframe::model::Mark::flag(
        builtin::BOLD,
    )))
    .unwrap();
    caret(&mut ed, to);
    let atom = applied(
        ed.execute(Command::InsertAtom {
            family: "citation".into(),
            meta: proseframe::model::Payload::new().with("text", "[1]"),
        })
        .unwrap(),
    )
    .instance
    .unwrap();
    let spans_before = ed.document().block_runs(1).unwrap().into_owned();
    let node = NodeRef {
        pos: marker(&ed, 1),
        level: Some(0),
    };
    applied(move_node(&mut ed, node, Boundary::new(3, 0)));
    assert_eq!(
        ed.document().block_runs(2).unwrap().into_owned(),
        spans_before
    );
    let position = ed.document().atom(&atom).unwrap().position().unwrap();
    assert!(ed.document().block(2).unwrap().range.contains(position));
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(
        ed.document().block_runs(1).unwrap().into_owned(),
        spans_before
    );
}

#[test]
fn moving_all_a_container_holds_out_of_it_leaves_an_empty_paragraph_in_it() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[]), "qq")]);
    applied(move_block(&mut ed, 1, Boundary::new(0, 0)));
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "aa".to_owned()),
            (chain(&[]), "pp".to_owned()),
            (chain(&[A]), String::new()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn a_move_right_after_typing_is_an_undo_step_of_its_own() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[]), "qq")]);
    let at = text_end(ed.document(), 0);
    caret(&mut ed, at);
    type_str(&mut ed, "x");
    applied(move_container(&mut ed, 1, 0, Boundary::new(3, 0)));
    ed.execute(Command::Undo).unwrap();
    assert_eq!(texts(&ed), ["ppx", "aa", "qq"]);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(texts(&ed), ["pp", "aa", "qq"]);
}

#[test]
fn a_moved_container_keeps_what_it_holds_nested() {
    let q = builtin::BLOCKQUOTE;
    let item = Block::new(builtin::BULLET_ITEM).with_parents([S]);
    let mut ed = editor(&[
        (p(&[S]), "s1"),
        (item, "li"),
        (p(&[S, q]), "sq"),
        (p(&[]), "pp"),
    ]);
    let before: Vec<Vec<String>> = shape_of(&ed)[..3].to_vec();
    applied(move_node(
        &mut ed,
        NodeRef {
            pos: 0,
            level: Some(0),
        },
        Boundary::new(4, 0),
    ));
    assert_eq!(texts(&ed), ["pp", "s1", "li", "sq"]);
    assert_eq!(shape_of(&ed)[1..], before[..]);
    assert_eq!(
        ed.document().block(2).unwrap().block.type_name,
        builtin::BULLET_ITEM
    );
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn a_list_items_block_moves_its_item_and_a_list_has_a_place_between_items() {
    let item = || Block::new(builtin::BULLET_ITEM);
    let mut ed = editor(&[(item(), "one"), (item(), "two"), (p(&[]), "pp")]);
    assert_eq!(
        ed.boundaries_at(1),
        vec![Boundary::new(1, 1), Boundary::new(1, 2)]
    );
    applied(move_block(&mut ed, 2, Boundary::new(1, 2)));
    assert_eq!(texts(&ed), ["one", "pp", "two"]);
    assert_eq!(shape_of(&ed)[1], chain(&[builtin::BULLET_ITEM]));
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    applied(move_block(&mut ed, 0, Boundary::new(3, 0)));
    assert_eq!(texts(&ed), ["two", "one", "pp"]);
    assert_eq!(
        shape_of(&ed),
        [chain(&[]), chain(&[]), chain(&[builtin::BULLET_ITEM])]
    );
    assert!(ed.document().validate().is_empty());
}

#[test]
fn moving_one_of_two_adjacent_instances_past_the_other_keeps_them_two() {
    let mut ed = editor(&[(p(&[A]), "aa"), (p(&[B]), "bb"), (p(&[]), "qq")]);
    applied(move_node(
        &mut ed,
        NodeRef {
            pos: 0,
            level: Some(0),
        },
        Boundary::new(2, 0),
    ));
    assert_eq!(shape_of(&ed), [chain(&[B]), chain(&[A]), chain(&[])]);
    assert_eq!(ed.node_selection_blocks(), Some(1..2));
    assert_eq!(
        ed.document().containers(),
        vec![
            ContainerId::parse(A).unwrap(),
            ContainerId::parse(B).unwrap()
        ]
    );
}

#[test]
fn every_node_moved_to_every_place_leaves_a_valid_document_that_one_undo_restores() {
    let q = builtin::BLOCKQUOTE;
    let item =
        |parents: &[&str]| Block::new(builtin::BULLET_ITEM).with_parents(parents.iter().copied());
    let rule = Block::new(builtin::HORIZONTAL_RULE);
    let documents: Vec<Vec<(Block, &str)>> = vec![
        vec![
            (p(&[]), "pp"),
            (p(&[A]), "aa"),
            (p(&[A, q]), "aq"),
            (p(&[S]), "s1"),
            (item(&[S]), "li"),
            (p(&[S, builtin::BULLET_ITEM]), "lp"),
            (p(&[q]), "q1"),
            (rule.clone(), ""),
            (p(&[]), "qq"),
        ],
        vec![
            (p(&[A]), "aa"),
            (p(&[B]), "bb"),
            (p(&[q, A2]), "cc"),
            (p(&[q]), "dd"),
        ],
        vec![
            (item(&[]), "one"),
            (item(&[]), "two"),
            (p(&[builtin::BULLET_ITEM]), "in"),
            (p(&[S]), "ss"),
        ],
    ];
    let mut applied_moves = 0;
    for start in &documents {
        let base = editor(start);
        let before = shape(base.document());
        let mut letters: Vec<char> = before.iter().flat_map(|(_, t)| t.chars()).collect();
        letters.sort_unstable();
        let mut nodes = Vec::new();
        for index in 0..base.document().block_count() {
            let info = base.document().block(index).unwrap();
            nodes.push(NodeRef::block(info.range.start));
            for level in 0..info.block.parents.len() {
                if let Some(c) = base.document().container_at(info.range.start, level)
                    && c.range.start == info.range.start
                {
                    nodes.push(NodeRef::container(&c));
                }
            }
        }
        for node in nodes {
            for index in 0..=base.document().block_count() {
                for to in base.boundaries_at(index) {
                    let mut ed = editor(start);
                    ed.set_time_ms(1_000_000);
                    let outcome = move_node(&mut ed, node, to);
                    let what = format!("{node:?} to {to:?} in {before:?}");
                    if let Outcome::Rejected(_) = outcome {
                        assert_eq!(shape(ed.document()), before, "{what}");
                        continue;
                    }
                    applied_moves += 1;
                    let doc = ed.document();
                    assert!(doc.validate().is_empty(), "{what}: {:?}", doc.validate());
                    let mut after: Vec<char> =
                        shape(doc).iter().flat_map(|(_, t)| t.chars()).collect();
                    after.sort_unstable();
                    assert_eq!(after, letters, "{what}");
                    assert_eq!(doc.containers(), base.document().containers(), "{what}");
                    let moved = shape(doc);
                    ed.execute(Command::Undo).unwrap();
                    assert_eq!(shape(ed.document()), before, "{what}: undo");
                    ed.execute(Command::Redo).unwrap();
                    assert_eq!(shape(ed.document()), moved, "{what}: redo");
                }
            }
        }
    }
    assert!(applied_moves > 100, "{applied_moves}");
}

use proseframe::engine::clipboard::ClipboardPayload;

fn copy(ed: &mut Editor) -> ClipboardPayload {
    applied(ed.execute(Command::Copy).unwrap())
        .clipboard
        .expect("a copy")
}

fn paste(ed: &mut Editor, payload: ClipboardPayload) {
    applied(ed.execute(Command::Paste(payload)).unwrap());
}

fn instances(ed: &Editor) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for chain in shape_of(ed) {
        for entry in chain {
            if entry.contains(':') && !out.contains(&entry) {
                out.push(entry);
            }
        }
    }
    out
}

#[test]
fn an_instance_is_written_to_html_with_its_type_its_id_and_its_attributes_and_read_back() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[A]), "bb")]);
    let a = ContainerId::parse(A).unwrap();
    ed.document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn"), ("label", "Note & more")]))
        .unwrap();
    applied(select_container(&mut ed, 1, 0));
    let payload = copy(&mut ed);
    let html = payload.html.clone().unwrap();
    assert!(
        html.starts_with(
            "<div data-proseframe=\"closed\" data-block-parent=\"aside\" \
             data-container-id=\"a\" data-attr-label=\"Note &amp; more\" \
             data-attr-tone=\"warn\"><p>aa</p><p>bb</p></div>"
        ),
        "{html}"
    );
    let fragment = payload.fragment.as_ref().unwrap();
    assert_eq!(fragment.containers.len(), 1);
    assert_eq!(
        fragment.container(A).unwrap().attrs,
        ed.document().container_attrs(&a)
    );

    let (blocks, _, containers) = proseframe::engine::html::from_html_fragment(
        &html,
        &schema(),
        &proseframe::engine::html::AtomCodecs::none(),
    );
    assert_eq!(
        blocks
            .iter()
            .map(|b| b.block.parents.clone())
            .collect::<Vec<_>>(),
        vec![chain(&[A]), chain(&[A])]
    );
    assert_eq!(containers, fragment.containers);
}

#[test]
fn html_names_an_instance_without_an_id_with_a_fresh_one_and_reads_a_whole_entry_as_it_is() {
    let codecs = proseframe::engine::html::AtomCodecs::none();
    let html = "<div data-block-parent=\"aside\" data-attr-tone=\"warn\" data-attr-nope=\"x\">\
                <p>one</p></div><div data-block-parent=\"aside\"><p>two</p></div>\
                <div data-block-parent=\"aside:7f3c\"><p>three</p></div>";
    let (blocks, _, containers) =
        proseframe::engine::html::from_html_fragment(html, &schema(), &codecs);
    let entries: Vec<&String> = blocks.iter().map(|b| &b.block.parents[0]).collect();
    assert_eq!(entries.len(), 3);
    assert!(entries[0].starts_with("aside:") && entries[1].starts_with("aside:"));
    assert_ne!(entries[0], entries[1], "two divs are two instances");
    assert_eq!(entries[2], "aside:7f3c");
    assert_eq!(containers[0].attrs, attrs(&[("tone", "warn")]));
    assert!(
        blocks
            .iter()
            .all(|b| schema().validate_block(&b.block).is_ok())
    );
}

#[test]
fn copy_then_paste_makes_a_second_instance_with_a_new_id_and_the_same_attributes() {
    let mut ed = editor(&[
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
    ]);
    let a = ContainerId::parse(A).unwrap();
    ed.document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    applied(select_container(&mut ed, 1, 0));
    let payload = copy(&mut ed);
    let at = text_end(ed.document(), 3);
    caret(&mut ed, at);
    paste(&mut ed, payload.clone());
    let found = instances(&ed);
    assert_eq!(found.len(), 2, "{:?}", shape(ed.document()));
    assert_eq!(found[0], A);
    let copy_id = ContainerId::parse(&found[1]).unwrap();
    assert_ne!(copy_id.entry(), A);
    assert_eq!(
        ed.document().container_attrs(&copy_id)["tone"],
        "warn".into()
    );
    assert_eq!(ed.document().container_blocks(&copy_id).len(), 2);
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    paste(&mut ed, payload);
    assert_eq!(instances(&ed).len(), 3);
}

#[test]
fn cut_then_paste_keeps_the_id_and_the_attributes() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[]), "qq")]);
    let a = ContainerId::parse(A).unwrap();
    ed.document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn"), ("label", "L")]))
        .unwrap();
    applied(select_container(&mut ed, 1, 0));
    let payload = applied(ed.execute(Command::Cut).unwrap())
        .clipboard
        .unwrap();
    assert!(ed.document().containers().is_empty());
    let at = text_end(ed.document(), 1);
    caret(&mut ed, at);
    paste(&mut ed, payload);
    assert_eq!(instances(&ed), vec![A.to_owned()]);
    assert_eq!(
        ed.document().container_attrs(&a),
        attrs(&[("tone", "warn"), ("label", "L")])
    );
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn a_paste_into_another_document_keeps_the_id_and_carries_the_attributes() {
    let mut source = editor(&[(p(&[A]), "aa"), (p(&[]), "pp")]);
    let a = ContainerId::parse(A).unwrap();
    source
        .document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    applied(select_container(&mut source, 0, 0));
    let payload = copy(&mut source);
    for payload in [
        payload.clone(),
        ClipboardPayload {
            fragment: None,
            ..payload
        },
    ] {
        let mut target = editor(&[(p(&[]), "xx")]);
        let at = text_end(target.document(), 0);
        caret(&mut target, at);
        paste(&mut target, payload);
        assert_eq!(instances(&target), vec![A.to_owned()]);
        assert_eq!(target.document().container_attrs(&a)["tone"], "warn".into());
    }
}

#[test]
fn a_paste_of_an_instance_is_one_undo_step_with_its_attributes() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[A]), "aa"), (p(&[]), "qq")]);
    let a = ContainerId::parse(A).unwrap();
    ed.document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    applied(select_container(&mut ed, 1, 0));
    let payload = copy(&mut ed);
    let before = shape(ed.document());
    let at = text_end(ed.document(), 2);
    caret(&mut ed, at);
    ed.set_time_ms(100_000);
    paste(&mut ed, payload);
    let copy_id = ContainerId::parse(&instances(&ed)[1]).unwrap();
    ed.execute(Command::Undo).unwrap();
    assert_eq!(shape(ed.document()), before);
    ed.execute(Command::Redo).unwrap();
    assert_eq!(
        ed.document().container_attrs(&copy_id)["tone"],
        "warn".into()
    );
}

#[test]
fn a_copied_container_replaces_the_empty_paragraph_it_is_pasted_into() {
    let mut ed = editor(&[(p(&[A]), "aa"), (p(&[A]), "bb"), (p(&[]), "")]);
    applied(select_container(&mut ed, 0, 0));
    let payload = copy(&mut ed);
    let at = text_start(ed.document(), 2);
    caret(&mut ed, at);
    paste(&mut ed, payload);
    let found = instances(&ed);
    assert_eq!(found.len(), 2, "{:?}", shape(ed.document()));
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[A]), "aa".to_owned()),
            (chain(&[A]), "bb".to_owned()),
            (chain(&[&found[1]]), "aa".to_owned()),
            (chain(&[&found[1]]), "bb".to_owned()),
        ]
    );
}

#[test]
fn a_container_copied_from_inside_a_quote_is_the_node_alone() {
    let q = builtin::BLOCKQUOTE;
    let mut ed = editor(&[(p(&[q, A]), "aa"), (p(&[q]), "qq"), (p(&[]), "pp")]);
    applied(select_container(&mut ed, 0, 1));
    let payload = copy(&mut ed);
    let fragment = payload.fragment.as_ref().unwrap();
    assert!(fragment.closed);
    assert_eq!(fragment.blocks[0].block.parents, chain(&[A]));
    let at = text_end(ed.document(), 2);
    caret(&mut ed, at);
    paste(&mut ed, payload);
    let last = shape(ed.document()).pop().unwrap();
    assert_eq!(last.1, "aa");
    assert_eq!(last.0.len(), 1, "no quote around it: {last:?}");
    assert_ne!(last.0[0], A);
}

#[test]
fn the_quote_toggle_in_a_list_items_own_paragraph_is_refused_as_findwrapping_finds_nothing() {
    let quote = Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE);
    let item = || Block::new(builtin::BULLET_ITEM);
    let mut ed = editor(&[
        (item(), "one"),
        (item(), "two"),
        (p(&[builtin::BULLET_ITEM]), "in"),
    ]);
    let before = shape(ed.document());
    for index in [0, 1] {
        let at = text_start(ed.document(), index) + 1;
        caret(&mut ed, at);
        assert!(!ed.can(&Command::ToggleBlockType(quote.clone())));
        assert_eq!(
            rejected(ed.execute(Command::ToggleBlockType(quote.clone())).unwrap()),
            Rejection::CannotWrap
        );
        assert_eq!(shape(ed.document()), before);
    }
    let at = text_start(ed.document(), 2);
    caret(&mut ed, at);
    applied(ed.execute(Command::ToggleBlockType(quote)).unwrap());
    assert_eq!(
        shape_of(&ed)[2],
        chain(&[builtin::BULLET_ITEM, builtin::BLOCKQUOTE])
    );
}

#[test]
fn backspace_over_all_the_text_of_two_paragraphs_in_a_quote_empties_the_first_and_keeps_the_quote()
{
    let q = builtin::BLOCKQUOTE;
    let mut ed = editor(&[
        (p(&[]), "pp"),
        (p(&[q]), "aa"),
        (p(&[q]), "bb"),
        (p(&[]), "qq"),
    ]);
    let (from, to) = (text_start(ed.document(), 1), text_end(ed.document(), 2));
    caret(&mut ed, from);
    ed.execute(Command::MoveTo {
        pos: to,
        extend: true,
    })
    .unwrap();
    key(&mut ed, "backspace");
    assert_eq!(
        shape(ed.document()),
        vec![
            (chain(&[]), "pp".to_owned()),
            (chain(&[q]), String::new()),
            (chain(&[]), "qq".to_owned()),
        ]
    );
}

#[test]
fn a_container_moved_on_one_replica_while_another_edits_inside_it_keeps_one_id() {
    if !testing::skip_unless_merge() {
        return;
    }
    let start = [
        (p(&[]), "pp"),
        (p(&[A]), "aa"),
        (p(&[A]), "bb"),
        (p(&[]), "qq"),
    ];
    let mut mover = editor(&start);
    let a = ContainerId::parse(A).unwrap();
    mover
        .document_mut()
        .set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    let mut editor_b =
        Editor::with_document(mover.document_mut().fork().unwrap(), every_block(&schema()));
    let at = text_end(editor_b.document(), 2);
    caret(&mut editor_b, at);
    type_str(&mut editor_b, "!");
    applied(editor_b.execute(Command::SplitBlock).unwrap());
    type_str(&mut editor_b, "cc");
    applied(move_container(&mut mover, 1, 0, Boundary::new(4, 0)));
    mover.merge(editor_b.document_mut()).unwrap();

    let doc = mover.document();
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_eq!(doc.containers(), vec![a.clone()], "{:?}", shape(doc));
    assert_eq!(doc.container_attrs(&a)["tone"], "warn".into());
    let runs: Vec<Vec<usize>> = {
        let blocks = doc.container_blocks(&a);
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for i in blocks {
            match runs.last_mut() {
                Some(run) if *run.last().unwrap() + 1 == i => run.push(i),
                _ => runs.push(vec![i]),
            }
        }
        runs
    };
    assert_eq!(runs.len(), 2, "{:?}", shape(doc));
    for run in &runs {
        let at = text_start(doc, run[0]);
        let node = doc.container_at(at, 0).unwrap();
        assert_eq!(node.blocks, run[0]..run[run.len() - 1] + 1);
    }
    let end = doc.len();
    caret(&mut mover, end);
    type_str(&mut mover, "x");
    assert_eq!(mover.document().containers(), vec![a]);
}

#[test]
fn a_table_moves_as_one_node_and_keeps_its_cells() {
    let mut ed = editor(&[(p(&[]), "pp"), (p(&[]), "qq")]);
    let at = text_end(ed.document(), 0);
    caret(&mut ed, at);
    applied(
        ed.execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap(),
    );
    type_str(&mut ed, "c1");
    let first = (0..ed.document().block_count())
        .find(|&i| ed.document().block(i).unwrap().block.is_cell())
        .unwrap();
    let table = ed.document().block(first).unwrap().block;
    let level = table
        .parents
        .iter()
        .position(|e| e == builtin::TABLE)
        .unwrap();
    let tables_before = ed.document().tables();
    let count = ed.document().block_count();
    applied(move_container(
        &mut ed,
        first,
        level,
        Boundary::new(count, 0),
    ));
    let doc = ed.document();
    assert!(doc.validate().is_empty(), "{:?}", doc.validate());
    assert_eq!(doc.tables(), tables_before);
    assert!(
        doc.block(count - 4).unwrap().block.is_cell(),
        "{:?}",
        shape(doc)
    );
    assert_eq!(texts(&ed)[..2], ["pp", "qq"]);
    ed.execute(Command::Undo).unwrap();
    assert!(ed.document().block(first).unwrap().block.is_cell());
    assert!(ed.document().validate().is_empty());
}
