use crate::engine::common::editors::{caret, document_of, every_block, para, texts, type_str};
use crate::harness::builder::{CONTAINERS, INLINE_IMAGE, container_spec};
use crate::harness::{Built, document_under, each_ends_as_on, press, render, shown};
use crate::support::attrs;

use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::command::{Applied, Direction};
use proseframe::engine::html::{AtomCodecs, from_html_fragment};
use proseframe::engine::{Boundary, Command, Editor, NodeRef, Outcome, Rejection, Selection};
use proseframe::model::tablemap::Axis;
use proseframe::model::testing;
use proseframe::model::{
    AttrValue, Block, BlockSpec, ContainerId, Document, MarkSpec, ModelError, Range, Schema,
    builtin,
};

fn schema() -> Schema {
    let mut schema = Schema::builtin();
    for name in CONTAINERS {
        schema.add_block(container_spec(name).unwrap()).unwrap();
    }
    schema
        .add_mark(MarkSpec::flag(INLINE_IMAGE).atomic())
        .unwrap();
    schema
}

fn doc_at(start: &str) -> Document {
    document_under(start, schema())
}

fn at(start: &str) -> Editor {
    let mut ed = Editor::with_document(doc_at(start), every_block(&schema()));
    ed.set_selection(Built::from_notation(start).selection())
        .unwrap();
    ed
}

fn drawn(ed: &Editor) -> String {
    render(ed.document(), None)
}

fn id(entry: &str) -> ContainerId {
    ContainerId::parse(entry).unwrap()
}

fn text_start(doc: &Document, index: usize) -> usize {
    doc.block(index).unwrap().text_range().start
}

fn text_end(doc: &Document, index: usize) -> usize {
    doc.block(index).unwrap().text_range().end
}

fn marker(ed: &Editor, index: usize) -> usize {
    ed.document().block(index).unwrap().range.start
}

fn applied(outcome: Outcome) -> Applied {
    match outcome {
        Outcome::Applied(applied) => applied,
        other => panic!("not applied: {other:?}"),
    }
}

fn rejected(outcome: Outcome) -> Rejection {
    match outcome {
        Outcome::Rejected(r) => r,
        other => panic!("not rejected: {other:?}"),
    }
}

fn run(ed: &mut Editor, command: Command) -> Outcome {
    ed.execute(command).unwrap()
}

fn set(ed: &mut Editor, entry: &str, with: &[(&str, &str)]) -> Outcome {
    run(
        ed,
        Command::SetContainerAttrs {
            container: id(entry),
            attrs: attrs(with),
        },
    )
}

fn attr(ed: &Editor, entry: &str, name: &str) -> AttrValue {
    ed.document().container_attrs(&id(entry))[name].clone()
}

fn wrap_in(ed: &mut Editor, name: &str, with: &[(&str, &str)]) -> Outcome {
    run(
        ed,
        Command::WrapInContainer {
            name: name.to_owned(),
            attrs: attrs(with),
        },
    )
}

fn wrap(ed: &mut Editor, name: &str, with: &[(&str, &str)]) -> ContainerId {
    applied(wrap_in(ed, name, with))
        .container
        .expect("the new instance")
}

fn select(ed: &mut Editor, index: usize, level: usize) -> Outcome {
    let pos = marker(ed, index);
    run(
        ed,
        Command::SelectNode {
            pos,
            level: Some(level),
        },
    )
}

fn selected(start: &str, index: usize, level: usize) -> Editor {
    let mut ed = at(start);
    applied(select(&mut ed, index, level));
    ed
}

fn move_node(ed: &mut Editor, node: NodeRef, to: Boundary) -> Outcome {
    run(ed, Command::MoveNode { node, to })
}

fn move_block(ed: &mut Editor, index: usize, to: Boundary) -> Outcome {
    let node = NodeRef::block(marker(ed, index));
    move_node(ed, node, to)
}

fn move_container(ed: &mut Editor, index: usize, level: usize, to: Boundary) -> Outcome {
    let node = container(ed, index, level);
    move_node(ed, node, to)
}

fn caret_at(ed: &mut Editor, place: fn(&Document, usize) -> usize, index: usize) {
    let pos = place(ed.document(), index);
    caret(ed, pos);
}

fn container(ed: &Editor, index: usize, level: usize) -> NodeRef {
    NodeRef {
        pos: marker(ed, index),
        level: Some(level),
    }
}

fn chains(ed: &Editor) -> Vec<Vec<String>> {
    let doc = ed.document();
    (0..doc.block_count())
        .map(|i| doc.block(i).unwrap().block.parents)
        .collect()
}

fn instances(ed: &Editor) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in chains(ed).into_iter().flatten() {
        if entry.contains(':') && !out.contains(&entry) {
            out.push(entry);
        }
    }
    out
}

fn valid(ed: &Editor) {
    assert_eq!(ed.document().validate(), vec![], "{}", drawn(ed));
}

fn undo(ed: &mut Editor) {
    ed.execute(Command::Undo).unwrap();
}

fn redo(ed: &mut Editor) {
    ed.execute(Command::Redo).unwrap();
}

#[test]
fn keys_at_the_seam_of_two_instances_and_around_an_isolating_one_stay_where_the_caret_is() {
    let seam_end = r#"doc(aside(p("one<a>")), aside(p("two")))"#;
    let seam_start = r#"doc(aside(p("one")), aside(p("<a>two")))"#;
    let after = r#"doc(p("pp"), aside(p("aa"), p("bb")), p("<a>qq"))"#;
    let before = r#"doc(p("pp<a>"), aside(p("aa"), p("bb")), p("qq"))"#;
    each_ends_as_on(
        &[
            (
                seam_end,
                "type:x",
                r#"doc(aside(p("onex<a>")), aside(p("two")))"#,
            ),
            (
                seam_start,
                "type:y",
                r#"doc(aside(p("one")), aside(p("y<a>two")))"#,
            ),
            (
                seam_end,
                "enter",
                r#"doc(aside(p("one"), p("<a>")), aside(p("two")))"#,
            ),
            (
                seam_start,
                "enter",
                r#"doc(aside(p("one")), aside(p(), p("<a>two")))"#,
            ),
            (seam_end, "enter type:x undo", seam_end),
            (
                after,
                "backspace",
                r#"doc(p("pp<a>"), aside(p("aa"), p("bb<b>")), p("qq"))"#,
            ),
            (after, "backspace backspace", r#"doc(p("pp"), p("<a>qq"))"#),
            (
                before,
                "delete",
                r#"doc(p("pp<a>"), aside(p("aa"), p("bb<b>")), p("qq"))"#,
            ),
            (
                after,
                "left",
                r#"doc(p("pp"), aside(p("aa"), p("bb<a>")), p("qq"))"#,
            ),
            (
                before,
                "right",
                r#"doc(p("pp"), aside(p("<a>aa"), p("bb")), p("qq"))"#,
            ),
            (
                r#"doc(section(p("aa")), section(p("<a>bb")))"#,
                "backspace",
                r#"doc(section(p("aa"), p("<a>bb")))"#,
            ),
            (
                r#"doc(p("pp"), blockquote(p("<a>aa"), p("bb<b>")), p("qq"))"#,
                "backspace",
                r#"doc(p("pp"), blockquote(p("<a>")), p("qq"))"#,
            ),
        ],
        at,
    );
}

#[test]
fn two_adjacent_instances_are_two_containers() {
    let ed = at(
        r#"doc(p("zero"), aside(p("one"), p("two")), aside(p("three")), blockquote(p("four"), p("five")))"#,
    );
    let doc = ed.document();
    let (a, b) = ("aside:c1", "aside:c2");
    let first = doc.container_at(text_start(doc, 2), 0).unwrap();
    assert_eq!(
        (first.entry.as_str(), first.blocks.clone(), first.name()),
        (a, 1..3, "aside")
    );
    assert_eq!(first.id(), Some(id(a)));
    assert_eq!(
        first.range,
        Range::new(doc.block(1).unwrap().range.start, text_end(doc, 2))
    );
    assert_eq!(
        doc.container_at(text_start(doc, 3), 0).unwrap().blocks,
        3..4
    );
    let quote = doc.container_at(text_start(doc, 5), 0).unwrap();
    assert_eq!((quote.blocks.clone(), quote.id()), (4..6, None));
    assert_eq!(doc.container_at(text_start(doc, 0), 0), None);
    assert_eq!(doc.containers(), vec![id(a), id(b)]);
    assert_eq!(doc.container_blocks(&id(a)), vec![1, 2]);
    valid(&ed);
}

#[test]
fn two_instances_stay_two_through_a_merge_and_through_save_and_load() {
    if testing::skip_unless_merge() {
        let mut left = doc_at(r#"doc(p("top"))"#);
        let mut right = left.fork().unwrap();
        for (doc, entry, text) in [
            (&mut left, "aside:l", "left"),
            (&mut right, "aside:r", "right"),
        ] {
            doc.split_block(doc.len(), para(&[entry])).unwrap();
            doc.insert(doc.len(), text).unwrap();
        }
        left.merge(&mut right).unwrap();
        right.merge(&mut left).unwrap();
        let shown = render(&left, None);
        assert_eq!(shown, render(&right, None));
        assert!(
            [
                r#"doc(p("top"), aside(p("left")), aside(p("right")))"#,
                r#"doc(p("top"), aside(p("right")), aside(p("left")))"#,
            ]
            .contains(&shown.as_str()),
            "{shown}"
        );
        assert_eq!(left.containers().len(), 2);
    }
    if testing::skip_unless_persist() {
        let mut doc = doc_at(r#"doc(aside(p("one")), aside(p("two")))"#);
        let loaded = testing::reload(&doc.save().unwrap(), schema()).unwrap();
        assert_eq!(render(&loaded, None), render(&doc, None));
        assert_eq!(loaded.containers(), doc.containers());
    }
}

#[test]
fn wrapping_makes_a_new_instance_around_the_selected_blocks() {
    let mut ed = at(r#"doc(p("<a>one"), p("two<b>"), p("three"))"#);
    let outer = wrap(&mut ed, "aside", &[("tone", "warn")]);
    assert_eq!(outer.name(), "aside");
    assert_eq!(
        shown(&ed),
        r#"doc(aside(p("<a>one"), p("two<b>")), p("three"))"#
    );
    assert_eq!(
        ed.document().container_attrs(&outer),
        attrs(&[("tone", "warn"), ("label", "")])
    );
    let inner = wrap(&mut ed, "section", &[]);
    assert_eq!(chains(&ed)[0], [outer.entry(), inner.entry()]);
    assert_eq!(
        drawn(&ed),
        r#"doc(aside(section(p("one"), p("two"))), p("three"))"#
    );
    valid(&ed);
    undo(&mut ed);
    undo(&mut ed);
    assert_eq!(drawn(&ed), r#"doc(p("one"), p("two"), p("three"))"#);
    assert!(!ed.document().has_object(&outer.entry()));
}

#[test]
fn wrapping_is_refused_where_the_reference_finds_no_wrapping_or_the_schema_says_no() {
    let mut ed = at(r#"doc(ul(li(p("<a>item"))), p("after"))"#);
    assert_eq!(
        rejected(wrap_in(&mut ed, "aside", &[])),
        Rejection::CannotWrap
    );
    for (name, with, why) in [
        (builtin::BLOCKQUOTE, &[][..], "only an instanced container"),
        ("aside", &[("tone", "loud")][..], "not one of"),
        ("aside", &[("mood", "x")][..], "no attribute"),
    ] {
        let Rejection::ContainerSchema(error) = rejected(wrap_in(&mut ed, name, with)) else {
            panic!("a schema refusal");
        };
        assert!(error.to_string().contains(why), "{error}");
    }
}

#[test]
fn attributes_are_read_with_their_defaults_written_key_by_key_and_checked_on_write() {
    let a = "aside:c1";
    let mut ed = at(r#"doc(aside(p("one")))"#);
    let defaults = attrs(&[("tone", "info"), ("label", "")]);
    assert_eq!(ed.document().container_attrs(&id(a)), defaults);
    applied(set(&mut ed, a, &[("tone", "warn")]));
    applied(set(&mut ed, a, &[("label", "Note")]));
    assert_eq!(
        ed.document().container_attrs(&id(a)),
        attrs(&[("tone", "warn"), ("label", "Note")])
    );
    assert_eq!(
        ed.document().object_get(&[a, "tone"]).unwrap().as_str(),
        Some("warn")
    );
    for (with, error) in [
        (
            ("tone", "loud"),
            "\"aside\".tone: \"loud\" is not one of [\"info\", \"warn\"]",
        ),
        (("mood", "x"), "\"aside\" has no attribute \"mood\""),
    ] {
        let Rejection::ContainerSchema(e) = rejected(set(&mut ed, a, &[with])) else {
            panic!("a schema refusal");
        };
        assert_eq!(e.to_string(), error);
        assert!(matches!(
            ed.document_mut()
                .set_container_attrs(&id(a), &attrs(&[with])),
            Err(ModelError::Schema(_))
        ));
    }
    assert_eq!(
        rejected(set(&mut ed, "aside:gone", &[("tone", "warn")])),
        Rejection::UnknownContainer(id("aside:gone"))
    );
}

#[test]
fn an_attribute_change_is_an_undo_step_of_its_own_and_groups_like_any_command() {
    let a = "aside:c1";
    let mut ed = at(r#"doc(aside(p("one<a>")))"#);
    type_str(&mut ed, "x");
    applied(set(&mut ed, a, &[("tone", "warn")]));
    undo(&mut ed);
    assert_eq!(
        (attr(&ed, a, "tone"), texts(ed.document())),
        ("info".into(), vec!["onex".to_owned()])
    );
    redo(&mut ed);
    assert_eq!(attr(&ed, a, "tone"), "warn".into());

    for (times, after_undo, can_undo) in [
        (&[1_000, 1_100, 1_200][..], "info", false),
        (&[1_000, 5_000][..], "warn", true),
    ] {
        let mut ed = at(r#"doc(aside(p("one")))"#);
        for (i, ms) in times.iter().enumerate() {
            ed.set_time_ms(*ms);
            applied(set(&mut ed, a, &[("tone", ["warn", "info"][i % 2])]));
        }
        undo(&mut ed);
        assert_eq!(attr(&ed, a, "tone"), after_undo.into(), "{times:?}");
        assert_eq!(ed.document().can_undo(), can_undo, "{times:?}");
    }

    let mut ed = at(r#"doc(aside(p("one<a>")))"#);
    ed.grouped(|ed| {
        ed.execute(Command::InsertText("!".into()))?;
        ed.execute(Command::SetContainerAttrs {
            container: id(a),
            attrs: attrs(&[("label", "Note")]),
        })?;
        Ok(())
    })
    .unwrap();
    undo(&mut ed);
    assert_eq!(
        (texts(ed.document()), attr(&ed, a, "label")),
        (vec!["one".to_owned()], "".into())
    );
    assert!(!ed.document().can_undo());
}

#[test]
fn attributes_merge_key_by_key_and_one_the_spec_does_not_declare_is_read_away() {
    let a = id("aside:c1");
    if testing::skip_unless_merge() {
        let mut left = doc_at(r#"doc(aside(p("one")))"#);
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
        assert_eq!(
            (left.container_attrs(&a), right.container_attrs(&a)),
            (want.clone(), want)
        );
    }
    let mut doc = doc_at(r#"doc(aside(p("one")))"#);
    doc.set_container_attrs(&a, &attrs(&[("tone", "warn")]))
        .unwrap();
    doc.object_put(&[&a.entry(), "mood"], "grim").unwrap();
    assert_eq!(
        doc.object_get(&[&a.entry(), "mood"]).unwrap().as_str(),
        Some("grim")
    );
    assert_eq!(
        doc.container_attrs(&a),
        attrs(&[("tone", "warn"), ("label", "")])
    );
}

#[test]
fn an_instance_whose_blocks_are_gone_keeps_its_side_object_and_undo_brings_it_back() {
    let a = "aside:c1";
    let mut ed = at(r#"doc(p("zero"), aside(p("one")), p("two"))"#);
    applied(set(&mut ed, a, &[("tone", "warn")]));
    ed.set_time_ms(10_000);
    let gone = ed.document().block(1).unwrap().range;
    ed.document_mut().delete(gone).unwrap();
    assert!(ed.document().container_blocks(&id(a)).is_empty());
    assert!(ed.document().containers().is_empty());
    assert!(ed.document().has_object(a));
    assert_eq!(attr(&ed, a, "tone"), "warn".into());
    assert_eq!(
        rejected(set(&mut ed, a, &[("tone", "info")])),
        Rejection::UnknownContainer(id(a))
    );
    undo(&mut ed);
    assert_eq!(ed.document().container_blocks(&id(a)), vec![1]);
    assert_eq!(attr(&ed, a, "tone"), "warn".into());
}

#[test]
fn a_command_that_cuts_an_instance_in_two_gives_the_part_after_the_cut_its_own_id() {
    let s = "section:c1";
    let mut ed = at(r#"doc(section(p("one"), p("<a>two"), p("three")))"#);
    applied(set(&mut ed, s, &[("title", "T")]));
    applied(run(&mut ed, Command::Lift));
    assert_eq!(
        drawn(&ed),
        r#"doc(section(p("one")), p("two"), section(p("three")))"#
    );
    let fresh = id(&chains(&ed)[2][0]);
    assert_ne!(fresh.entry(), s);
    assert_eq!(fresh.name(), "section");
    assert_eq!(ed.document().container_attrs(&fresh)["title"], "T".into());
    assert_eq!(ed.document().containers().len(), 2);
    undo(&mut ed);
    assert_eq!(chains(&ed), vec![vec![s.to_owned()]; 3]);

    let mut ed = at(r#"doc(section(p("aa"), p("<a>"), p("cc")))"#);
    applied(set(&mut ed, s, &[("title", "T")]));
    press(&mut ed, "enter");
    assert_eq!(
        drawn(&ed),
        r#"doc(section(p("aa")), section(p(), p("cc")))"#
    );
    let fresh = id(&chains(&ed)[1][0]);
    assert_eq!(ed.document().container_attrs(&fresh)["title"], "T".into());
    press(&mut ed, "enter");
    assert_eq!(
        drawn(&ed),
        r#"doc(section(p("aa")), p(), section(p("cc")))"#
    );
    assert_eq!(chains(&ed)[2], [fresh.entry()]);
}

#[test]
fn joining_two_sections_is_undone_with_the_second_ones_id_and_attributes() {
    let t = "section:c2";
    let mut ed = at(r#"doc(section(p("aa")), section(p("<a>bb")))"#);
    ed.document_mut()
        .set_container_attrs(&id(t), &attrs(&[("title", "two")]))
        .unwrap();
    ed.set_time_ms(10_000);
    press(&mut ed, "backspace");
    undo(&mut ed);
    assert_eq!(chains(&ed)[1], [t]);
    assert_eq!(attr(&ed, t, "title"), "two".into());
}

#[test]
fn an_instance_a_merge_left_in_two_runs_is_read_not_repaired() {
    let s = "section:s";
    let blocks = [
        (para(&[s]), "one"),
        (para(&[]), "two"),
        (para(&[s]), "three"),
    ];
    let mut ed = Editor::with_document(document_of(schema(), &blocks), every_block(&schema()));
    assert_eq!(ed.document().container_blocks(&id(s)), vec![0, 2]);
    assert_eq!(ed.document().containers(), vec![id(s)]);
    for (index, run) in [(0, 0..1), (2, 2..3)] {
        let at = text_start(ed.document(), index);
        assert_eq!(ed.document().container_at(at, 0).unwrap().blocks, run);
    }
    let at = text_end(ed.document(), 1);
    caret(&mut ed, at);
    type_str(&mut ed, "!");
    assert_eq!(
        chains(&ed),
        [vec![s.to_owned()], vec![], vec![s.to_owned()]]
    );
    valid(&ed);
}

#[test]
fn a_selectable_container_is_selected_whole_by_its_first_marker_and_level() {
    let mut ed = at(
        r#"doc(p("pp"), aside(p("aa"), p("bb")), blockquote(p("cc"), aside(p("dd"))), p("qq"))"#,
    );
    applied(select(&mut ed, 1, 0));
    let a = ed
        .document()
        .container_at(text_start(ed.document(), 1), 0)
        .unwrap();
    assert_eq!(
        ed.selection(),
        Selection::Node {
            pos: a.range.start,
            level: Some(0),
            end: a.range.end
        }
    );
    assert_eq!(ed.selection().range(), a.range);
    assert_eq!(ed.node_selection_blocks(), Some(1..3));
    assert_eq!(ed.document().selection(), Some(a.range));
    applied(select(&mut ed, 4, 1));
    assert_eq!(ed.node_selection_blocks(), Some(4..5));
    for (index, level) in [(1, 1), (2, 0), (3, 0), (4, 0), (0, 0)] {
        assert_eq!(
            rejected(select(&mut ed, index, level)),
            Rejection::NotThisHandler,
            "block {index} level {level}"
        );
    }
    assert_eq!(ed.node_selection_blocks(), Some(4..5));

    let mut ed = at(r#"doc(p("pp"), aside(p("aa"), p("<a>bb")))"#);
    ed.execute(Command::SelectParentBlock).unwrap();
    ed.execute(Command::SelectParentBlock).unwrap();
    assert_eq!(
        (ed.node_selection_blocks(), ed.selection().node_level()),
        (Some(1..3), Some(0))
    );

    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced().selectable(false))
        .unwrap();
    let doc = document_of(schema.clone(), &[(para(&["aside:a"]), "aa")]);
    let mut ed = Editor::with_document(doc, every_block(&schema));
    assert_eq!(rejected(select(&mut ed, 0, 0)), Rejection::NotThisHandler);
}

#[test]
fn keys_over_a_selected_container_act_on_it_whole() {
    for (start, (index, level), keys, want) in [
        (
            r#"doc(p("pp"), aside(p("aa")), p("qq"))"#,
            (1, 0),
            "enter",
            r#"doc(p("pp"), aside(p("aa")), p("<a>"), p("qq"))"#,
        ),
        (
            r#"doc(p("pp"), aside(p("aa")))"#,
            (1, 0),
            "enter",
            r#"doc(p("pp"), aside(p("aa")), p("<a>"))"#,
        ),
        (
            r#"doc(aside(p("aa"), p("bb")), p("qq"))"#,
            (0, 0),
            "enter",
            r#"doc(p("<a>"), aside(p("aa"), p("bb")), p("qq"))"#,
        ),
        (
            r#"doc(blockquote(aside(p("aa")), p("bb")))"#,
            (0, 1),
            "enter",
            r#"doc(blockquote(p("<a>"), aside(p("aa")), p("bb")))"#,
        ),
        (
            r#"doc(aside(p("aa"), p("bb")))"#,
            (0, 0),
            "backspace",
            r#"doc(p("<a>"))"#,
        ),
        (
            r#"doc(p("pp"), blockquote(aside(p("aa"))), p("qq"))"#,
            (1, 1),
            "delete",
            r#"doc(p("pp"), blockquote(p("<a>")), p("qq"))"#,
        ),
        (
            r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#,
            (1, 0),
            "type:x",
            r#"doc(p("pp"), p("x<a>"), p("qq"))"#,
        ),
        (
            r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#,
            (1, 0),
            "left",
            r#"doc(p("pp<a>"), aside(p("aa"), p("bb")), p("qq"))"#,
        ),
        (
            r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#,
            (1, 0),
            "right",
            r#"doc(p("pp"), aside(p("aa"), p("bb")), p("<a>qq"))"#,
        ),
    ] {
        let mut ed = selected(start, index, level);
        let refused = press(&mut ed, keys);
        assert_eq!(shown(&ed), want, "{keys} on {start} ({refused:?})");
        valid(&ed);
    }
    for (direction, want) in [
        (
            Direction::Backward,
            r#"doc(p("pp<a>"), aside(p("aa")), p("qq"))"#,
        ),
        (
            Direction::Forward,
            r#"doc(p("pp"), aside(p("aa")), p("<a>qq"))"#,
        ),
    ] {
        let mut ed = selected(r#"doc(p("pp"), aside(p("aa")), p("qq"))"#, 1, 0);
        applied(run(
            &mut ed,
            Command::CaptureArrow {
                axis: Axis::Vertical,
                direction,
                extend: false,
                end_of_textblock: false,
            },
        ));
        assert_eq!(shown(&ed), want, "{direction:?}");
    }
}

#[test]
fn a_selected_container_deleted_or_replaced_comes_back_whole_with_undo() {
    let start = r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#;
    let a = "aside:c1";
    for keys in ["backspace", "delete", "type:x"] {
        let mut ed = at(start);
        applied(set(&mut ed, a, &[("tone", "warn"), ("label", "L")]));
        ed.set_time_ms(10_000);
        applied(select(&mut ed, 1, 0));
        let before = shown(&ed);
        press(&mut ed, keys);
        assert!(ed.document().containers().is_empty(), "{keys}");
        let after = shown(&ed);
        undo(&mut ed);
        assert_eq!(shown(&ed), before, "{keys}");
        assert_eq!(ed.document().containers(), vec![id(a)]);
        assert_eq!(
            ed.document().container_attrs(&id(a)),
            attrs(&[("tone", "warn"), ("label", "L")])
        );
        redo(&mut ed);
        assert_eq!(drawn(&ed), render(&doc_at(&after), None), "{keys}");
    }
    let mut ed = selected(start, 1, 0);
    applied(run(&mut ed, Command::Paste(ClipboardPayload::plain("yy"))));
    assert_eq!(drawn(&ed), r#"doc(p("pp"), p("yy"), p("qq"))"#);

    let mut ed = selected(r#"doc(aside(p("aa"), p("bb")), p("qq"))"#, 0, 0);
    applied(set(&mut ed, "aside:c1", &[("tone", "warn")]));
    press(&mut ed, "enter");
    assert_eq!(attr(&ed, "aside:c1", "tone"), "warn".into());
}

#[test]
fn a_node_selection_of_a_container_follows_a_peers_edit_inside_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut ed = selected(r#"doc(p("pp"), aside(p("aa")), p("qq"))"#, 1, 0);
    let mut other = ed.document_mut().fork().unwrap();
    other.insert(text_start(&other, 1), "xyz").unwrap();
    ed.merge(&mut other).unwrap();
    let a = ed
        .document()
        .container_at(text_start(ed.document(), 1), 0)
        .unwrap();
    assert_eq!(ed.selection().range(), a.range);
    assert_eq!(ed.document().block_text(1).unwrap(), "xyzaa");
}

#[test]
fn the_quote_toggle_and_a_wrap_over_a_selected_container_go_around_it_whole() {
    let quote = Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE);
    let mut ed = selected(
        r#"doc(p("pp"), aside(p("aa"), blockquote(p("bb"))), p("qq"))"#,
        1,
        0,
    );
    assert!(!ed.is_block_active(&quote));
    applied(run(&mut ed, Command::ToggleBlockType(quote.clone())));
    assert_eq!(
        drawn(&ed),
        r#"doc(p("pp"), blockquote(aside(p("aa"), blockquote(p("bb")))), p("qq"))"#
    );
    assert_eq!(ed.selection().node_level(), Some(1));
    assert!(ed.is_block_active(&quote));
    applied(run(&mut ed, Command::ToggleBlockType(quote)));
    assert_eq!(
        drawn(&ed),
        r#"doc(p("pp"), aside(p("aa"), blockquote(p("bb"))), p("qq"))"#
    );

    let mut ed = selected(r#"doc(p("pp"), aside(p("aa"), p("bb")))"#, 1, 0);
    wrap(&mut ed, "section", &[]);
    assert_eq!(
        drawn(&ed),
        r#"doc(p("pp"), section(aside(p("aa"), p("bb"))))"#
    );
}

#[test]
fn the_quote_toggle_in_a_list_items_own_paragraph_is_refused_as_findwrapping_finds_nothing() {
    let quote = Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE);
    let start = r#"doc(ul(li(p("one")), li(p("two"), p("in"))))"#;
    for index in [0, 1] {
        let mut ed = at(start);
        let at = text_start(ed.document(), index) + 1;
        caret(&mut ed, at);
        assert!(!ed.can(&Command::ToggleBlockType(quote.clone())));
        assert_eq!(
            rejected(run(&mut ed, Command::ToggleBlockType(quote.clone()))),
            Rejection::CannotWrap
        );
        assert_eq!(drawn(&ed), render(&doc_at(start), None));
    }
    let mut ed = at(start);
    let at = text_start(ed.document(), 2);
    caret(&mut ed, at);
    applied(run(&mut ed, Command::ToggleBlockType(quote)));
    assert_eq!(chains(&ed)[2], [builtin::BULLET_ITEM, builtin::BLOCKQUOTE]);
}

#[test]
fn a_selected_container_in_a_table_cell_is_deleted_and_replaced_inside_the_cell() {
    let mut ed = at(r#"doc(p("pp"))"#);
    applied(run(
        &mut ed,
        Command::InsertTable {
            rows: 1,
            cols: 2,
            header_row: false,
        },
    ));
    type_str(&mut ed, "c1");
    let aside = wrap(&mut ed, "aside", &[]);
    let cell = ed.document().container_blocks(&aside)[0];
    let in_cell = ed.document().block(cell).unwrap().block;
    assert!(in_cell.is_cell());
    let level = in_cell
        .parents
        .iter()
        .position(|e| *e == aside.entry())
        .unwrap();
    let outer: Vec<String> = in_cell
        .parents
        .iter()
        .filter(|e| **e != aside.entry())
        .cloned()
        .collect();
    ed.set_time_ms(10_000);
    applied(select(&mut ed, cell, level));
    applied(press_one(&mut ed, "enter"));
    let next = ed.document().block(cell + 1).unwrap().block;
    assert_eq!(next.parents, outer);
    assert_eq!(
        (next.cell_table(), next.cell_col()),
        (in_cell.cell_table(), in_cell.cell_col())
    );
    valid(&ed);
    undo(&mut ed);
    assert_eq!(ed.document().block(cell).unwrap().block, in_cell);

    applied(select(&mut ed, cell, level));
    applied(press_one(&mut ed, "delete"));
    let left = ed.document().block(cell).unwrap().block;
    assert_eq!(left.parents, outer);
    assert!(left.is_cell());
    assert_eq!(ed.document().block_text(cell).unwrap(), "");
    valid(&ed);
    assert!(ed.document().containers().is_empty());

    let mut ed = at(r#"doc(aside(p("<a>aa")))"#);
    applied(run(
        &mut ed,
        Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        },
    ));
    assert_eq!(chains(&ed)[0].first().map(String::as_str), Some("aside:c1"));
    applied(select(&mut ed, 0, 0));
    applied(press_one(&mut ed, "backspace"));
    let only = ed.document().block(0).unwrap().block;
    assert_eq!(ed.document().block_count(), 1);
    assert!(only.parents.is_empty() && !only.is_cell(), "{only:?}");
    valid(&ed);
}

fn press_one(ed: &mut Editor, name: &str) -> Outcome {
    let stroke = proseframe::engine::Keystroke::parse(name).unwrap();
    ed.handle_key(&stroke).unwrap()
}

#[test]
fn a_node_moves_and_is_selected_where_it_lands_as_one_undo_step() {
    for (start, (index, level), to, want, selected) in [
        (
            r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"), p("rr"))"#,
            (1, Some(0)),
            Boundary::new(4, 0),
            r#"doc(p("pp"), p("qq"), aside(p("aa"), p("bb")), p("rr"))"#,
            Some(2..4),
        ),
        (
            r#"doc(p("pp"), p("qq"), aside(p("aa"), p("bb")), p("rr"))"#,
            (2, Some(0)),
            Boundary::new(0, 0),
            r#"doc(aside(p("aa"), p("bb")), p("pp"), p("qq"), p("rr"))"#,
            Some(0..2),
        ),
        (
            r#"doc(aside(p("aa")), p("pp"), p("qq"))"#,
            (0, Some(0)),
            Boundary::new(3, 0),
            r#"doc(p("pp"), p("qq"), aside(p("aa")))"#,
            Some(2..3),
        ),
        (
            r#"doc(aside(p("aa")), p("pp"), p("qq"))"#,
            (0, None),
            Boundary::new(3, 0),
            r#"doc(aside(p()), p("pp"), p("qq"), p("aa"))"#,
            None,
        ),
        (
            r#"doc(p("pp"), aside(p("aa")), p("qq"))"#,
            (1, None),
            Boundary::new(0, 0),
            r#"doc(p("aa"), p("pp"), aside(p()), p("qq"))"#,
            None,
        ),
        (
            r#"doc(aside(p("aa")), aside(p("bb")), p("qq"))"#,
            (0, Some(0)),
            Boundary::new(2, 0),
            r#"doc(aside(p("bb")), aside(p("aa")), p("qq"))"#,
            Some(1..2),
        ),
        (
            r#"doc(section(p("s1"), ul(li(p("li"))), blockquote(p("sq"))), p("pp"))"#,
            (0, Some(0)),
            Boundary::new(4, 0),
            r#"doc(p("pp"), section(p("s1"), ul(li(p("li"))), blockquote(p("sq"))))"#,
            Some(1..4),
        ),
        (
            r#"doc(ul(li(p("one")), li(p("two"))), p("pp"))"#,
            (2, None),
            Boundary::new(1, 2),
            r#"doc(ul(li(p("one"), p("pp")), li(p("two"))))"#,
            None,
        ),
        (
            r#"doc(ul(li(p("one")), li(p("two"))), p("pp"))"#,
            (0, None),
            Boundary::new(3, 0),
            r#"doc(ul(li(p("two"))), p("pp"), ul(li(p("one"))))"#,
            None,
        ),
    ] {
        let mut ed = at(start);
        if start.starts_with("doc(ul") {
            assert_eq!(
                ed.boundaries_at(1),
                vec![Boundary::new(1, 1), Boundary::new(1, 2)]
            );
        }
        let ids = ed.document().containers();
        let node = NodeRef {
            pos: marker(&ed, index),
            level,
        };
        applied(move_node(&mut ed, node, to));
        assert_eq!(drawn(&ed), want, "{node:?} to {to:?} in {start}");
        assert_eq!(ed.document().containers().len(), ids.len(), "{start}");
        if selected.is_some() {
            assert_eq!(ed.node_selection_blocks(), selected, "{start}");
        }
        valid(&ed);
        undo(&mut ed);
        assert_eq!(drawn(&ed), render(&doc_at(start), None), "undo in {start}");
    }
}

#[test]
fn a_moved_container_keeps_its_id_and_attributes() {
    let a = "aside:c1";
    let mut ed = at(r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#);
    applied(set(&mut ed, a, &[("tone", "warn")]));
    let node = NodeRef::container(&ed.document().container_at(marker(&ed, 1), 0).unwrap());
    applied(move_node(&mut ed, node, Boundary::new(4, 0)));
    assert_eq!(ed.document().containers(), vec![id(a)]);
    assert_eq!(attr(&ed, a, "tone"), "warn".into());
    assert_eq!(ed.selected_node(), Some(container(&ed, 2, 0)));
    let back = ed.selected_node().unwrap();
    applied(move_node(&mut ed, back, Boundary::new(0, 0)));
    undo(&mut ed);
    undo(&mut ed);
    assert_eq!(
        drawn(&ed),
        r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#
    );
    assert_eq!(attr(&ed, a, "tone"), "warn".into());
}

#[test]
fn a_node_moves_into_and_out_of_another_container() {
    let start = r#"doc(p("pp"), aside(p("aa")), section(p("s1"), p("s2")), blockquote(p("q1")))"#;
    let mut ed = at(start);
    assert_eq!(ed.boundaries_at(3), vec![Boundary::new(3, 1)]);
    assert_eq!(
        ed.boundaries_at(4),
        vec![
            Boundary::new(4, 0),
            Boundary::new(4, 1),
            Boundary::in_next(4, 1)
        ]
    );
    for (to, want, level) in [
        (
            Boundary::new(3, 1),
            r#"doc(p("pp"), section(p("s1"), aside(p("aa")), p("s2")), blockquote(p("q1")))"#,
            1,
        ),
        (
            Boundary::new(5, 1),
            r#"doc(p("pp"), section(p("s1"), p("s2")), blockquote(p("q1"), aside(p("aa"))))"#,
            1,
        ),
        (Boundary::new(1, 0), start, 0),
    ] {
        let aside = ed.selected_node().unwrap_or(container(&ed, 1, 0));
        applied(move_node(&mut ed, aside, to));
        assert_eq!(drawn(&ed), render(&doc_at(want), None), "{to:?}");
        assert_eq!(ed.selection().node_level(), Some(level), "{to:?}");
        valid(&ed);
    }
}

#[test]
fn a_move_is_refused_into_the_node_itself() {
    let start = r#"doc(p("pp"), section(p("s1"), p("s2")), p("qq"))"#;
    let mut ed = at(start);
    let section = container(&ed, 1, 0);
    for to in [
        Boundary::new(2, 1),
        Boundary::new(1, 1),
        Boundary::new(3, 1),
        Boundary::new(2, 0),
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
    let inner = container(&ed, 2, 0);
    let text = NodeRef::block(text_start(ed.document(), 1));
    for node in [inner, text] {
        assert_eq!(
            rejected(move_node(&mut ed, node, Boundary::new(0, 0))),
            Rejection::CannotMove
        );
    }
    applied(move_node(&mut ed, section, Boundary::new(1, 0)));
    applied(move_node(&mut ed, section, Boundary::new(3, 0)));
    assert_eq!(drawn(&ed), render(&doc_at(start), None));
}

#[test]
fn a_block_atom_a_paragraph_and_inline_content_move_and_are_selected_where_they_land() {
    let mut ed = at(r#"doc(p("pp"), hr(), aside(p("aa")), p("qq"))"#);
    applied(move_block(&mut ed, 1, Boundary::new(4, 0)));
    assert_eq!(
        ed.document().block(3).unwrap().block.type_name,
        builtin::HORIZONTAL_RULE
    );
    assert_eq!(ed.selection(), Selection::node(marker(&ed, 3)));
    applied(move_block(&mut ed, 0, Boundary::new(2, 1)));
    assert_eq!(
        shown(&ed),
        r#"doc(aside(p("aa"), p("<a>pp<b>")), p("qq"), hr)"#
    );
    valid(&ed);

    let mut ed = at(r#"doc(p("pp"), aside(p(strong("bold "), img())), p("qq"))"#);
    let runs = ed.document().block_runs(1).unwrap().into_owned();
    applied(move_container(&mut ed, 1, 0, Boundary::new(3, 0)));
    assert_eq!(ed.document().block_runs(2).unwrap().into_owned(), runs);
    assert_eq!(
        drawn(&ed),
        r#"doc(p("pp"), p("qq"), aside(p(strong("bold "), img())))"#
    );
    valid(&ed);
}

#[test]
fn a_move_right_after_typing_is_an_undo_step_of_its_own() {
    let mut ed = at(r#"doc(p("pp<a>"), aside(p("aa")), p("qq"))"#);
    type_str(&mut ed, "x");
    applied(move_container(&mut ed, 1, 0, Boundary::new(3, 0)));
    undo(&mut ed);
    assert_eq!(texts(ed.document()), ["ppx", "aa", "qq"]);
    undo(&mut ed);
    assert_eq!(texts(ed.document()), ["pp", "aa", "qq"]);
}

#[test]
fn a_table_moves_as_one_node_and_keeps_its_cells() {
    let mut ed = at(r#"doc(p("pp<a>"), p("qq"))"#);
    applied(run(
        &mut ed,
        Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        },
    ));
    type_str(&mut ed, "c1");
    let first = (0..ed.document().block_count())
        .find(|&i| ed.document().block(i).unwrap().block.is_cell())
        .unwrap();
    let level = chains(&ed)[first]
        .iter()
        .position(|e| e == builtin::TABLE)
        .unwrap();
    let tables = ed.document().tables();
    let count = ed.document().block_count();
    applied(move_container(
        &mut ed,
        first,
        level,
        Boundary::new(count, 0),
    ));
    valid(&ed);
    assert_eq!(ed.document().tables(), tables);
    assert!(ed.document().block(count - 4).unwrap().block.is_cell());
    assert_eq!(texts(ed.document())[..2], ["pp", "qq"]);
    undo(&mut ed);
    assert!(ed.document().block(first).unwrap().block.is_cell());
    valid(&ed);
}

#[test]
fn every_node_moved_to_every_place_leaves_a_valid_document_that_one_undo_restores() {
    let documents = [
        r#"doc(p("pp"), aside(p("aa"), blockquote(p("aq"))), section(p("s1"), ul(li(p("li"), p("lp")))), blockquote(p("q1")), hr(), p("qq"))"#,
        r#"doc(aside(p("aa")), aside(p("bb")), blockquote(aside(p("cc")), p("dd")))"#,
        r#"doc(ul(li(p("one")), li(p("two"), p("in"))), section(p("ss")))"#,
    ];
    let mut applied_moves = 0;
    for start in documents {
        let base = at(start);
        let before = drawn(&base);
        let letters = |doc: &Document| {
            let mut all: Vec<char> = texts(doc).concat().chars().collect();
            all.sort_unstable();
            all
        };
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
                    let mut ed = at(start);
                    ed.set_time_ms(1_000_000);
                    let what = format!("{node:?} to {to:?} in {before}");
                    if let Outcome::Rejected(_) = move_node(&mut ed, node, to) {
                        assert_eq!(drawn(&ed), before, "{what}");
                        continue;
                    }
                    applied_moves += 1;
                    valid(&ed);
                    let doc = ed.document();
                    assert_eq!(letters(doc), letters(base.document()), "{what}");
                    assert_eq!(doc.containers(), base.document().containers(), "{what}");
                    let moved = ed.document().spans();
                    undo(&mut ed);
                    assert_eq!(drawn(&ed), before, "{what}: undo");
                    redo(&mut ed);
                    assert_eq!(ed.document().spans(), moved, "{what}: redo");
                }
            }
        }
    }
    assert!(applied_moves > 100, "{applied_moves}");
}

fn copy(ed: &mut Editor) -> ClipboardPayload {
    applied(run(ed, Command::Copy)).clipboard.expect("a copy")
}

fn paste(ed: &mut Editor, payload: ClipboardPayload) {
    applied(run(ed, Command::Paste(payload)));
}

#[test]
fn an_instance_is_written_to_html_with_its_type_its_id_and_its_attributes_and_read_back() {
    let a = "aside:c1";
    let mut ed = at(r#"doc(p("pp"), aside(p("aa"), p("bb")))"#);
    applied(set(
        &mut ed,
        a,
        &[("tone", "warn"), ("label", "Note & more")],
    ));
    applied(select(&mut ed, 1, 0));
    let payload = copy(&mut ed);
    let html = payload.html.clone().unwrap();
    assert!(
        html.starts_with(
            "<div data-proseframe=\"closed\" data-block-parent=\"aside\" \
             data-container-id=\"c1\" data-attr-label=\"Note &amp; more\" \
             data-attr-tone=\"warn\"><p>aa</p><p>bb</p></div>"
        ),
        "{html}"
    );
    let fragment = payload.fragment.as_ref().unwrap();
    assert_eq!(fragment.containers.len(), 1);
    assert_eq!(
        fragment.container(a).unwrap().attrs,
        ed.document().container_attrs(&id(a))
    );
    let (blocks, _, containers) = from_html_fragment(&html, &schema(), &AtomCodecs::none());
    assert_eq!(
        blocks
            .iter()
            .map(|b| b.block.parents.clone())
            .collect::<Vec<_>>(),
        vec![vec![a.to_owned()]; 2]
    );
    assert_eq!(containers, fragment.containers);

    let html = "<div data-block-parent=\"aside\" data-attr-tone=\"warn\" data-attr-nope=\"x\">\
                <p>one</p></div><div data-block-parent=\"aside\"><p>two</p></div>\
                <div data-block-parent=\"aside:7f3c\"><p>three</p></div>";
    let (blocks, _, containers) = from_html_fragment(html, &schema(), &AtomCodecs::none());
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
fn a_pasted_copy_is_a_new_instance_and_a_pasted_cut_keeps_its_id() {
    let a = "aside:c1";
    let start = r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#;
    let mut ed = at(start);
    applied(set(&mut ed, a, &[("tone", "warn"), ("label", "L")]));
    applied(select(&mut ed, 1, 0));
    let payload = copy(&mut ed);
    caret_at(&mut ed, text_end, 3);
    ed.set_time_ms(100_000);
    paste(&mut ed, payload.clone());
    let found = instances(&ed);
    assert_eq!(found.len(), 2, "{}", drawn(&ed));
    assert_eq!(found[0], a);
    let copy_id = id(&found[1]);
    assert_eq!(
        ed.document().container_attrs(&copy_id),
        attrs(&[("tone", "warn"), ("label", "L")])
    );
    assert_eq!(ed.document().container_blocks(&copy_id).len(), 2);
    valid(&ed);
    undo(&mut ed);
    assert_eq!(drawn(&ed), render(&doc_at(start), None));
    redo(&mut ed);
    assert_eq!(attr(&ed, &copy_id.entry(), "tone"), "warn".into());
    paste(&mut ed, payload);
    assert_eq!(instances(&ed).len(), 3);

    let mut ed = at(start);
    applied(set(&mut ed, a, &[("tone", "warn"), ("label", "L")]));
    applied(select(&mut ed, 1, 0));
    let payload = applied(run(&mut ed, Command::Cut)).clipboard.unwrap();
    assert!(ed.document().containers().is_empty());
    caret_at(&mut ed, text_end, 1);
    paste(&mut ed, payload);
    assert_eq!(instances(&ed), [a]);
    assert_eq!(
        ed.document().container_attrs(&id(a)),
        attrs(&[("tone", "warn"), ("label", "L")])
    );
    valid(&ed);
}

#[test]
fn a_paste_into_another_document_keeps_the_id_and_carries_the_attributes() {
    let a = "aside:c1";
    let mut source = at(r#"doc(aside(p("aa")), p("pp"))"#);
    applied(set(&mut source, a, &[("tone", "warn")]));
    applied(select(&mut source, 0, 0));
    let payload = copy(&mut source);
    for payload in [
        payload.clone(),
        ClipboardPayload {
            fragment: None,
            ..payload
        },
    ] {
        let mut target = at(r#"doc(p("xx<a>"))"#);
        paste(&mut target, payload);
        assert_eq!(instances(&target), [a]);
        assert_eq!(attr(&target, a, "tone"), "warn".into());
    }
}

#[test]
fn a_pasted_container_replaces_an_empty_paragraph_and_one_copied_from_a_quote_is_alone() {
    let mut ed = selected(r#"doc(aside(p("aa"), p("bb")), p())"#, 0, 0);
    let payload = copy(&mut ed);
    caret_at(&mut ed, text_start, 2);
    paste(&mut ed, payload);
    assert_eq!(
        drawn(&ed),
        r#"doc(aside(p("aa"), p("bb")), aside(p("aa"), p("bb")))"#
    );

    let mut ed = selected(r#"doc(blockquote(aside(p("aa")), p("qq")), p("pp"))"#, 0, 1);
    let payload = copy(&mut ed);
    let fragment = payload.fragment.as_ref().unwrap();
    assert!(fragment.closed);
    assert_eq!(fragment.blocks[0].block.parents, ["aside:c1"]);
    caret_at(&mut ed, text_end, 2);
    paste(&mut ed, payload);
    assert_eq!(
        drawn(&ed),
        r#"doc(blockquote(aside(p("aa")), p("qq")), p("pp"), aside(p("aa")))"#
    );
    assert_eq!(instances(&ed).len(), 2);
}

#[test]
fn a_container_moved_on_one_replica_while_another_edits_inside_it_keeps_one_id() {
    if !testing::skip_unless_merge() {
        return;
    }
    let a = "aside:c1";
    let mut mover = at(r#"doc(p("pp"), aside(p("aa"), p("bb")), p("qq"))"#);
    applied(set(&mut mover, a, &[("tone", "warn")]));
    let mut other =
        Editor::with_document(mover.document_mut().fork().unwrap(), every_block(&schema()));
    caret_at(&mut other, text_end, 2);
    type_str(&mut other, "!");
    applied(run(&mut other, Command::SplitBlock));
    type_str(&mut other, "cc");
    applied(move_container(&mut mover, 1, 0, Boundary::new(4, 0)));
    mover.merge(other.document_mut()).unwrap();

    valid(&mover);
    let doc = mover.document();
    assert_eq!(doc.containers(), vec![id(a)], "{}", drawn(&mover));
    assert_eq!(attr(&mover, a, "tone"), "warn".into());
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for i in doc.container_blocks(&id(a)) {
        match runs.last_mut() {
            Some(run) if *run.last().unwrap() + 1 == i => run.push(i),
            _ => runs.push(vec![i]),
        }
    }
    assert_eq!(runs.len(), 2, "{}", drawn(&mover));
    for run in &runs {
        let node = doc.container_at(text_start(doc, run[0]), 0).unwrap();
        assert_eq!(node.blocks, run[0]..run[run.len() - 1] + 1);
    }
    let end = mover.document().len();
    caret(&mut mover, end);
    type_str(&mut mover, "x");
    assert_eq!(mover.document().containers(), vec![id(a)]);
}
