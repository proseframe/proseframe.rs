use crate::view::view_rig::SHAPER;
use crate::view::view_rig::docs::layout_for;
use std::collections::BTreeMap;

use proseframe::model::testing;
use proseframe::model::{Document, TableId};

fn zero_sized_table() -> (Document, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = TableId::from_string("t0");
    doc.create_table(&id, &[], &[], &BTreeMap::new()).unwrap();
    doc.take_changes();
    (doc, id)
}

#[test]
fn a_zero_sized_table_does_not_panic_the_slot_hit_test() {
    let (doc, _id) = zero_sized_table();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(layout.table_slot_at_point(0.0, 0.0), None);
}

#[test]
fn a_zero_sized_table_stays_out_of_the_stack() {
    let (doc, _id) = zero_sized_table();
    let mut layout = layout_for(&doc, 300.0);
    layout.layout_all(&doc, &SHAPER);
    assert_eq!(layout.block_at_point(0.0, 0.0), 0);
    assert!(layout.total_height() > 0.0);
}
