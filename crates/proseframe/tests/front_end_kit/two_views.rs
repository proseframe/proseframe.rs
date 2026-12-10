use std::collections::BTreeMap;

use proseframe::engine::drawn::TextEnd;
use proseframe::model::{
    AttrKind, AttrRef, AttrSpec, AttrValue, Block, BlockSpec, ContainerId, Document, Schema,
    builtin, testing,
};

use super::typing::paragraph;
use super::{Case, Driver, DriverExt, Second};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "two_views_side_by_side_type_into_the_one_clicked",
        two_views_side_by_side_type_into_the_one_clicked,
    ),
    (
        "a_field_shows_its_attribute_and_typing_in_it_lands_in_the_outer_document",
        a_field_shows_its_attribute_and_typing_in_it_lands_in_the_outer_document,
    ),
    (
        "undo_and_redo_in_a_field_run_on_the_outer_document",
        undo_and_redo_in_a_field_run_on_the_outer_document,
    ),
    (
        "an_undo_in_the_outer_view_takes_the_text_out_of_the_field",
        an_undo_in_the_outer_view_takes_the_text_out_of_the_field,
    ),
];

const HALF: (f32, f32) = (300.0, 300.0);
const OUTER: usize = 0;
const SECOND: usize = 1;

fn click_into(d: &mut dyn Driver, view: usize) {
    d.turn_to(view);
    let at = d.caret_point(TextEnd::at(1));
    d.click(at, 1, false);
}

fn text_of(d: &mut dyn Driver, view: usize) -> String {
    d.turn_to(view);
    d.block_text(0)
}

fn focused(d: &mut dyn Driver, view: usize) -> bool {
    d.turn_to(view);
    d.with_core(|core| core.is_focused())
}

pub fn two_views_side_by_side_type_into_the_one_clicked(d: &mut dyn Driver) {
    d.open(paragraph("left"), HALF);
    d.open_second(Second::Document(Box::new(paragraph("right"))));
    for (clicked, other, typed) in [(SECOND, OUTER, "R"), (OUTER, SECOND, "L")] {
        click_into(d, clicked);
        d.type_text(typed);
        assert!(
            focused(d, clicked) && !focused(d, other),
            "only the clicked view has focus"
        );
    }
    assert_eq!(text_of(d, OUTER), "Lleft");
    assert_eq!(text_of(d, SECOND), "Rright");
}

fn card() -> (Document, AttrRef) {
    let mut schema = Schema::builtin();
    schema
        .add_block(
            BlockSpec::container("card")
                .instanced()
                .attr(AttrSpec::new("label", AttrKind::Text).single_line()),
        )
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "one").unwrap();
    doc.split_block(4, Block::new(builtin::PARAGRAPH)).unwrap();
    doc.insert(5, "two").unwrap();
    let card = ContainerId::new("card");
    let mut attrs = BTreeMap::new();
    attrs.insert("label".to_owned(), AttrValue::from("caption"));
    doc.wrap_in_container(1..2, 0, &card, &attrs).unwrap();
    (
        testing::without_history(&mut doc),
        AttrRef::container(&card, "label"),
    )
}

fn open_field(d: &mut dyn Driver) -> AttrRef {
    let (doc, attr) = card();
    d.open(doc, HALF);
    d.open_second(Second::Field(attr.clone()));
    attr
}

fn type_at_the_end_of_the_field(d: &mut dyn Driver, text: &str) {
    click_into(d, SECOND);
    let end = d.with_editor(|e| e.document().len());
    d.caret_at(end);
    d.type_text(text);
    d.frame();
}

fn label(d: &mut dyn Driver, attr: &AttrRef) -> String {
    d.turn_to(OUTER);
    d.with_editor(|e| e.document().text_attr(attr))
}

fn assert_both_show(d: &mut dyn Driver, attr: &AttrRef, value: &str) {
    d.frame();
    assert_eq!(label(d, attr), value, "the outer document's attribute");
    assert_eq!(text_of(d, SECOND), value, "the field");
}

pub fn a_field_shows_its_attribute_and_typing_in_it_lands_in_the_outer_document(
    d: &mut dyn Driver,
) {
    let attr = open_field(d);
    assert_both_show(d, &attr, "caption");
    assert!(d.with_editor(|e| e.is_bound()));
    type_at_the_end_of_the_field(d, "s!");
    assert_both_show(d, &attr, "captions!");
    let depth = d.with_editor(|e| e.document().undo_depth());
    assert_eq!(depth, 0, "the field keeps no history of its own");
}

pub fn undo_and_redo_in_a_field_run_on_the_outer_document(d: &mut dyn Driver) {
    let attr = open_field(d);
    type_at_the_end_of_the_field(d, "s");
    assert_both_show(d, &attr, "captions");
    for (key, value) in [("cmd-z", "caption"), ("cmd-shift-z", "captions")] {
        d.key(key);
        assert_both_show(d, &attr, value);
    }
}

pub fn an_undo_in_the_outer_view_takes_the_text_out_of_the_field(d: &mut dyn Driver) {
    let attr = open_field(d);
    type_at_the_end_of_the_field(d, " text");
    assert_both_show(d, &attr, "caption text");
    click_into(d, OUTER);
    d.key("cmd-z");
    assert_both_show(d, &attr, "caption");
}
