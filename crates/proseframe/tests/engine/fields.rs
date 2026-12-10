use std::collections::BTreeMap;

use proseframe::adapter::front_end::binding::{Binding, SyncHint, TextBinding};
use proseframe::engine::{
    Boundary, Command, Editor, Keystroke, NodeRef, Outcome, Platform, Rejection, Selection,
    SurfaceConfig,
};
use proseframe::model::{
    AttrKind, AttrRef, AttrSpec, AttrValue, Block, BlockSpec, ContainerId, Document, Schema,
    Splice, builtin, testing,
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
                .attr(
                    AttrSpec::new("tone", AttrKind::Enum(vec!["info".into(), "warn".into()]))
                        .with_default("info"),
                ),
        )
        .unwrap();
    schema
}

fn config(schema: &Schema) -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(schema);
    config
}

fn outer() -> (Editor, ContainerId, AttrRef) {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "one").unwrap();
    for word in ["two", "three", "four"] {
        let end = doc.len();
        doc.split_block(end, Block::new(builtin::PARAGRAPH))
            .unwrap();
        doc.insert(end + 1, word).unwrap();
    }
    let card = ContainerId::new("card");
    let mut label = BTreeMap::new();
    label.insert("label".to_owned(), AttrValue::from("caption"));
    doc.wrap_in_container(1..3, 0, &card, &label).unwrap();
    let doc = testing::without_history(&mut doc);
    let mut ed = Editor::with_document(doc, config(&schema()));
    let end = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    let attr = AttrRef::container(&card, "label");
    (ed, card, attr)
}

fn bound() -> Editor {
    let mut ed = Editor::with_document(
        Document::in_memory(),
        SurfaceConfig::rich_text_for(Platform::Mac).formatting(false),
    );
    ed.bind(Binding::forwarding());
    ed
}

fn pair(outer: &Editor, attr: &AttrRef) -> (Editor, TextBinding) {
    let mut inner = bound();
    let binding = TextBinding::new(attr.clone());
    binding.sync(outer, &mut inner).unwrap();
    let end = inner.document().len();
    inner
        .execute(Command::MoveTo {
            pos: end,
            extend: false,
        })
        .unwrap();
    (inner, binding)
}

fn caret(ed: &Editor) -> usize {
    match ed.selection() {
        Selection::Text { head, anchor, .. } if head == anchor => head,
        other => panic!("a caret: {other:?}"),
    }
}

fn key(spec: &str) -> Keystroke {
    Keystroke::parse_for(spec, Platform::Mac).unwrap()
}

fn type_in(inner: &mut Editor, outer: &mut Editor, binding: &mut TextBinding, text: &str) {
    for c in text.chars() {
        let typed = inner.execute(Command::InsertText(c.to_string())).unwrap();
        binding.after_inner(&typed, inner, outer).unwrap();
    }
}

#[test]
fn edit_text_attr_edits_the_field_and_leaves_the_selection() {
    let (mut ed, card, attr) = outer();
    let selection = ed.selection();
    let depth = ed.document().undo_depth();
    let outcome = ed
        .execute(Command::EditTextAttr {
            attr: attr.clone(),
            splices: vec![Splice::insert(0, "A ")],
        })
        .unwrap();
    assert!(outcome.is_applied());
    assert_eq!(ed.document().text_attr(&attr), "A caption");
    assert_eq!(ed.selection(), selection);
    assert!(!outcome.selection_changed());
    assert!(
        outcome
            .changes()
            .iter()
            .any(|c| c.objects.named() == [card.entry()])
    );
    assert_eq!(ed.document().undo_depth(), depth + 1);
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert_eq!(ed.document().text_attr(&attr), "caption");
}

#[test]
fn edit_text_attr_is_refused_for_a_missing_field_and_a_value_the_spec_refuses() {
    let (mut ed, card, attr) = outer();
    let missing = AttrRef::container(&card, "nothing");
    assert_eq!(
        ed.execute(Command::EditTextAttr {
            attr: missing.clone(),
            splices: vec![Splice::insert(0, "x")],
        })
        .unwrap()
        .rejection(),
        Some(&Rejection::UnknownField(missing))
    );
    assert!(matches!(
        ed.execute(Command::EditTextAttr {
            attr: attr.clone(),
            splices: vec![Splice::insert(0, "two\nlines")],
        })
        .unwrap(),
        Outcome::Rejected(Rejection::ContainerSchema(_))
    ));
    assert!(
        ed.execute(Command::EditTextAttr {
            attr: attr.clone(),
            splices: vec![Splice::delete(3, 10)],
        })
        .is_err(),
        "a splice past the end is the caller's mistake"
    );
    assert_eq!(ed.document().text_attr(&attr), "caption");
}

#[test]
fn set_container_attrs_with_a_string_on_a_text_attribute_splices_it() {
    let (mut ed, card, attr) = outer();
    let mut attrs = BTreeMap::new();
    attrs.insert("label".to_owned(), AttrValue::from("captions"));
    assert!(
        ed.execute(Command::SetContainerAttrs {
            container: card.clone(),
            attrs,
        })
        .unwrap()
        .is_applied()
    );
    assert_eq!(ed.document().text_attr(&attr), "captions");
    let mut bad = BTreeMap::new();
    bad.insert("label".to_owned(), AttrValue::from("x\ny"));
    assert!(matches!(
        ed.execute(Command::SetContainerAttrs {
            container: card,
            attrs: bad,
        })
        .unwrap(),
        Outcome::Rejected(Rejection::ContainerSchema(_))
    ));
}

#[test]
fn a_split_gives_the_cut_off_part_a_copy_of_each_field() {
    let (mut ed, card, attr) = outer();
    let three_end = ed.document().block(2).unwrap().range.end;
    ed.execute(Command::MoveTo {
        pos: three_end,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::InsertText("more".into())).unwrap();
    let three = ed.document().block(2).unwrap().range.start + 1;
    ed.execute(Command::MoveTo {
        pos: three,
        extend: false,
    })
    .unwrap();
    assert!(ed.execute(Command::Lift).unwrap().is_applied());
    let containers = ed.document().containers();
    assert_eq!(containers.len(), 2, "{containers:?}");
    let other = containers.iter().find(|c| **c != card).unwrap().clone();
    let copy = AttrRef::container(&other, "label");
    assert_eq!(ed.document().text_attr(&copy), "caption");
    ed.execute(Command::EditTextAttr {
        attr: copy.clone(),
        splices: vec![Splice::insert(7, " 2")],
    })
    .unwrap();
    assert_eq!(ed.document().text_attr(&copy), "caption 2");
    assert_eq!(ed.document().text_attr(&attr), "caption");
}

#[test]
fn a_move_keeps_the_field_and_its_undo() {
    let (mut ed, card, attr) = outer();
    ed.execute(Command::EditTextAttr {
        attr: attr.clone(),
        splices: vec![Splice::insert(7, "!")],
    })
    .unwrap();
    let node = NodeRef::container(&ed.document().container_at(5, 0).unwrap());
    assert!(
        ed.execute(Command::MoveNode {
            node,
            to: Boundary::new(4, 0),
        })
        .unwrap()
        .is_applied()
    );
    assert_eq!(ed.document().containers(), vec![card.clone()]);
    assert_eq!(ed.document().text_attr(&attr), "caption!");
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert!(ed.execute(Command::Undo).unwrap().is_applied());
    assert_eq!(ed.document().text_attr(&attr), "caption");
}

#[test]
fn a_copy_and_a_paste_of_the_container_give_a_second_field() {
    let (mut ed, card, attr) = outer();
    let start = ed.document().container_at(5, 0).unwrap().range.start;
    ed.execute(Command::SelectNode {
        pos: start,
        level: Some(0),
    })
    .unwrap();
    let copied = ed.execute(Command::Copy).unwrap();
    let payload = copied.clipboard().unwrap().clone();
    assert!(
        payload
            .html
            .as_deref()
            .is_some_and(|html| html.contains("data-attr-label=\"caption\"")),
        "{:?}",
        payload.html
    );
    let end = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    assert!(ed.execute(Command::Paste(payload)).unwrap().is_applied());
    let containers = ed.document().containers();
    assert_eq!(containers.len(), 2);
    let pasted = containers.iter().find(|c| **c != card).unwrap().clone();
    let copy = AttrRef::container(&pasted, "label");
    assert_eq!(ed.document().text_attr(&copy), "caption");
    ed.execute(Command::EditTextAttr {
        attr: copy.clone(),
        splices: vec![Splice::delete(0, 1)],
    })
    .unwrap();
    assert_eq!(ed.document().text_attr(&copy), "aption");
    assert_eq!(ed.document().text_attr(&attr), "caption");
}

#[test]
fn a_paste_from_html_makes_the_field_with_its_text() {
    let (mut ed, card, _) = outer();
    let html = format!(
        "<div data-proseframe=\"closed\" data-block-parent=\"card\" data-container-id=\"{}x\" data-attr-label=\"from html\"><p>pasted</p></div>",
        card.id()
    );
    let end = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    let mut payload = proseframe::engine::ClipboardPayload::plain("pasted");
    payload.html = Some(html);
    ed.execute(Command::Paste(payload)).unwrap();
    let pasted = ed
        .document()
        .containers()
        .into_iter()
        .find(|c| *c != card)
        .expect("a second card");
    assert_eq!(
        ed.document()
            .text_attr(&AttrRef::container(&pasted, "label")),
        "from html"
    );
}

#[test]
fn undo_and_redo_in_a_bound_editor_are_passed_on_and_never_run() {
    let mut inner = bound();
    inner.execute(Command::InsertText("abc".into())).unwrap();
    assert_eq!(inner.document().undo_depth(), 0);
    for command in [Command::Undo, Command::Redo] {
        let outcome = inner.execute(command.clone()).unwrap();
        assert_eq!(outcome, Outcome::Forward(command));
        assert!(!outcome.is_applied());
        assert_eq!(inner.bound_value(), "abc");
    }
    let outcome = inner.handle_key(&key("cmd-z")).unwrap();
    assert_eq!(outcome.forwarded(), Some(&Command::Undo));
    let outcome = inner.handle_key(&key("cmd-shift-z")).unwrap();
    assert_eq!(outcome.forwarded(), Some(&Command::Redo));
    assert_eq!(inner.bound_value(), "abc");
}

#[test]
fn a_bound_editor_refuses_marks() {
    let mut inner = bound();
    inner.execute(Command::InsertText("abc".into())).unwrap();
    inner.execute(Command::SelectAll).unwrap();
    assert_eq!(
        inner
            .execute(Command::ToggleFormat(proseframe::model::Mark::flag(
                builtin::BOLD
            )))
            .unwrap()
            .rejection(),
        Some(&Rejection::FormattingDisabled)
    );
}

#[test]
fn splices_cross_the_inner_marker_both_ways() {
    let mut inner = bound();
    assert_eq!(inner.document().len(), 1, "an empty field is its marker");
    let mut field = String::new();
    let apply = |field: &mut String, inner: &mut Editor| {
        for edit in inner.take_splices() {
            assert!(!edit.composing);
            *field = edit.splice.apply(field).unwrap();
        }
    };
    inner.execute(Command::InsertText("hello".into())).unwrap();
    let first = inner.take_splices();
    assert_eq!(first[0].splice, Splice::insert(0, "hello"));
    field = first[0].splice.apply(&field).unwrap();
    inner.execute(Command::InsertText(" world".into())).unwrap();
    apply(&mut field, &mut inner);
    inner
        .execute(Command::MoveTo {
            pos: 1,
            extend: false,
        })
        .unwrap();
    inner
        .execute(Command::DeleteForward(
            proseframe::engine::Granularity::Grapheme,
        ))
        .unwrap();
    inner.execute(Command::InsertText("H".into())).unwrap();
    apply(&mut field, &mut inner);
    inner
        .execute(Command::MoveTo {
            pos: 6,
            extend: false,
        })
        .unwrap();
    inner
        .execute(Command::MoveTo {
            pos: inner.document().len(),
            extend: true,
        })
        .unwrap();
    inner
        .execute(Command::DeleteBackward(
            proseframe::engine::Granularity::Grapheme,
        ))
        .unwrap();
    apply(&mut field, &mut inner);
    assert_eq!(field, "Hello");
    assert_eq!(inner.bound_value(), "Hello");

    let mut inner = bound();
    for value in [
        "world",
        "hello world",
        "hello world!",
        "Hello world!",
        "Hello there!",
    ] {
        inner.sync_from(value, SyncHint::Remote).unwrap();
        assert_eq!(inner.bound_value(), value);
        assert_eq!(inner.document().len(), value.chars().count() + 1);
        assert!(inner.take_splices().is_empty(), "off the record");
    }
    assert_eq!(
        inner.document().text_range(1..inner.document().len()),
        "Hello there!"
    );
}

#[test]
fn a_sync_with_a_peers_insert_before_the_caret_keeps_the_caret_on_its_character() {
    let mut inner = bound();
    inner.sync_from("caption", SyncHint::Remote).unwrap();
    inner
        .execute(Command::MoveTo {
            pos: 5,
            extend: false,
        })
        .unwrap();
    inner.sync_from("a caption", SyncHint::Remote).unwrap();
    assert_eq!(caret(&inner), 7, "still before the t");
    inner.sync_from("a capt", SyncHint::Remote).unwrap();
    assert_eq!(caret(&inner), 7);
}

#[test]
fn a_sync_after_an_outer_undo_puts_the_caret_at_the_changed_range() {
    let mut inner = bound();
    inner.sync_from("caption text", SyncHint::Remote).unwrap();
    inner
        .execute(Command::MoveTo {
            pos: 1,
            extend: false,
        })
        .unwrap();
    inner.sync_from("caption", SyncHint::Undo(7..7)).unwrap();
    assert_eq!(caret(&inner), 8);
    inner
        .sync_from("caption text", SyncHint::Undo(7..12))
        .unwrap();
    assert_eq!(caret(&inner), 13);
}

#[test]
fn a_sync_that_changes_nothing_touches_nothing() {
    let mut inner = bound();
    inner.sync_from("same", SyncHint::Remote).unwrap();
    inner
        .execute(Command::MoveTo {
            pos: 2,
            extend: true,
        })
        .unwrap();
    let selection = inner.selection();
    let mark = inner.document().change_mark();
    let outcome = inner.sync_from("same", SyncHint::Remote).unwrap();
    assert!(outcome.changes().is_empty());
    assert!(!outcome.selection_changed());
    assert_eq!(inner.selection(), selection);
    assert_eq!(
        inner.document().changes_since(mark).map(<[_]>::len),
        Some(0)
    );
}

#[test]
fn an_editor_that_is_not_bound_refuses_a_sync() {
    let mut ed = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
    assert_eq!(
        ed.sync_from("x", SyncHint::Remote).unwrap().rejection(),
        Some(&Rejection::NotBound)
    );
    assert!(!ed.is_bound());
    assert!(ed.take_splices().is_empty());
}

#[test]
fn typing_in_the_field_then_undo_in_the_outer_editor() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    outer.set_time_ms(1000);
    type_in(&mut inner, &mut outer, &mut binding, " text");
    assert_eq!(outer.document().text_attr(&attr), "caption text");
    let undo = outer.handle_key(&key("cmd-z")).unwrap();
    assert!(undo.is_applied());
    assert_eq!(outer.document().text_attr(&attr), "caption");
    binding
        .after_outer(undo.changes(), &outer, &mut inner)
        .unwrap()
        .expect("the field's side object changed");
    assert_eq!(inner.bound_value(), "caption");
    assert_eq!(caret(&inner), 8, "at the end of what is left");
    let redo = outer.handle_key(&key("cmd-shift-z")).unwrap();
    binding
        .after_outer(redo.changes(), &outer, &mut inner)
        .unwrap();
    assert_eq!(inner.bound_value(), "caption text");
}

#[test]
fn undo_in_the_field_runs_in_the_outer_editor() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    let depth = outer.document().undo_depth();
    outer.set_time_ms(1000);
    type_in(&mut inner, &mut outer, &mut binding, "s!");
    assert_eq!(outer.document().undo_depth(), depth + 1);
    let undo = inner.handle_key(&key("cmd-z")).unwrap();
    binding.after_inner(&undo, &mut inner, &mut outer).unwrap();
    assert_eq!(outer.document().text_attr(&attr), "caption");
    assert_eq!(inner.bound_value(), "caption");
    assert_eq!(caret(&inner), 8, "where the text changed");
    assert_eq!(inner.document().undo_depth(), 0);
    let redo = inner.handle_key(&key("cmd-shift-z")).unwrap();
    binding.after_inner(&redo, &mut inner, &mut outer).unwrap();
    assert_eq!(outer.document().text_attr(&attr), "captions!");
    assert_eq!(inner.bound_value(), "captions!");
    assert_eq!(caret(&inner), 10, "after what came back");
}

#[test]
fn an_undo_of_the_body_leaves_the_field_editor_alone() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    type_in(&mut inner, &mut outer, &mut binding, "s");
    outer.document_mut().close_history();
    let typed = outer.execute(Command::InsertText("!".into())).unwrap();
    assert!(
        binding
            .after_outer(typed.changes(), &outer, &mut inner)
            .unwrap()
            .is_none(),
        "the body changed, not the field"
    );
    inner
        .execute(Command::MoveTo {
            pos: 3,
            extend: false,
        })
        .unwrap();
    let before = inner.selection();
    let undo = inner.execute(Command::Undo).unwrap();
    binding.after_inner(&undo, &mut inner, &mut outer).unwrap();
    assert!(!outer.document().text().contains('!'));
    assert_eq!(inner.bound_value(), "captions");
    assert_eq!(inner.selection(), before, "the field did not change");
}

#[test]
fn a_composition_in_the_field_is_one_outer_entry() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    let depth = outer.document().undo_depth();
    let begun = inner.begin_composition().unwrap();
    binding.after_inner(&begun, &mut inner, &mut outer).unwrap();
    for (k, text) in ["k", "か", "かな"].iter().enumerate() {
        outer.set_time_ms(1000 + 2000 * k as u64);
        let step = inner
            .update_composition(text, text.chars().count())
            .unwrap();
        binding.after_inner(&step, &mut inner, &mut outer).unwrap();
    }
    let ended = inner.end_composition().unwrap();
    binding.after_inner(&ended, &mut inner, &mut outer).unwrap();
    assert_eq!(outer.document().text_attr(&attr), "captionかな");
    assert_eq!(outer.document().undo_depth(), depth + 1);
    assert!(!outer.document().in_undo_group());
    let undo = inner.execute(Command::Undo).unwrap();
    binding.after_inner(&undo, &mut inner, &mut outer).unwrap();
    assert_eq!(inner.bound_value(), "caption");
}

#[test]
fn a_canceled_composition_leaves_no_outer_entry() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    let depth = outer.document().undo_depth();
    let begun = inner.begin_composition().unwrap();
    binding.after_inner(&begun, &mut inner, &mut outer).unwrap();
    let step = inner.update_composition("か", 1).unwrap();
    binding.after_inner(&step, &mut inner, &mut outer).unwrap();
    assert!(outer.document().in_undo_group());
    let canceled = inner.cancel_composition().unwrap();
    binding
        .after_inner(&canceled, &mut inner, &mut outer)
        .unwrap();
    assert_eq!(outer.document().text_attr(&attr), "caption");
    assert!(!outer.document().in_undo_group());
    assert_eq!(outer.document().undo_depth(), depth);
}

#[test]
fn an_edit_the_outer_editor_refuses_puts_the_field_back() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    let typed = inner.execute(Command::InsertLineBreak).unwrap();
    let forwarded = binding
        .after_inner(&typed, &mut inner, &mut outer)
        .unwrap()
        .unwrap();
    assert!(matches!(
        forwarded,
        Outcome::Rejected(Rejection::ContainerSchema(_))
    ));
    assert_eq!(outer.document().text_attr(&attr), "caption");
    assert_eq!(inner.bound_value(), "caption");
}

#[test]
fn a_moved_container_keeps_its_field_bound() {
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    let node = NodeRef::container(&outer.document().container_at(5, 0).unwrap());
    let moved = outer
        .execute(Command::MoveNode {
            node,
            to: Boundary::new(4, 0),
        })
        .unwrap();
    binding
        .after_outer(moved.changes(), &outer, &mut inner)
        .unwrap();
    type_in(&mut inner, &mut outer, &mut binding, "!");
    assert_eq!(outer.document().text_attr(&attr), "caption!");
}

#[test]
fn a_peers_edit_flows_into_the_field_and_keeps_the_caret() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut outer, _, attr) = outer();
    let (mut inner, mut binding) = pair(&outer, &attr);
    inner
        .execute(Command::MoveTo {
            pos: 4,
            extend: false,
        })
        .unwrap();
    let mut peer = outer.document_mut().fork().unwrap();
    peer.edit_text_attr(&attr, &[Splice::insert(0, "A ")])
        .unwrap();
    let merged = outer.merge(&mut peer).unwrap();
    binding
        .after_outer(merged.changes(), &outer, &mut inner)
        .unwrap()
        .unwrap();
    assert_eq!(inner.bound_value(), "A caption");
    assert_eq!(caret(&inner), 6, "still before the t");
    type_in(&mut inner, &mut outer, &mut binding, "p");
    assert_eq!(outer.document().text_attr(&attr), "A capption");
}
