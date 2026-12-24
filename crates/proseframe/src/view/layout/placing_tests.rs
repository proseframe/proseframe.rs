use super::presented::follow_tests::{Rng, layout, some_document, some_edit, some_presentation};
use super::*;
use crate::model::testing;
use crate::view::shaper::MonoShaper;

const SHAPER: MonoShaper = MonoShaper { advance: 10.0 };

fn placed(layout: &mut DocumentLayout) -> String {
    layout.settle_tables();
    let stack = &layout.walk.stack;
    let blocks: Vec<Place> = layout.slots.iter().map(|s| layout.place_of(s)).collect();
    let nodes: Vec<(f32, f32)> = (layout.nodes.iter())
        .map(|node| (stack.at(node.top), stack.at(node.bottom)))
        .collect();
    let tables: Vec<_> = (layout.tables.iter())
        .map(|table| (table.y, &table.row_y, table.hidden))
        .collect();
    format!("{blocks:?}\n{nodes:?}\n{tables:?}\n{}", stack.end())
}

#[test]
fn placing_what_changed_equals_placing_everything_again() {
    for seed in 1..=200u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let blocks = 4 + rng.below(40);
        let mut doc = some_document(&mut rng, blocks);
        let mut layout = layout();
        for step in 0..40 {
            if rng.chance(20) {
                let presentation = some_presentation(&mut rng, &doc);
                layout.set_presentation(&doc, presentation);
            } else if rng.chance(8) {
                layout.set_presentation(&doc, Default::default());
            }
            some_edit(&mut rng, &mut doc);
            layout.sync(&doc);
            if rng.chance(2) {
                layout.total_height();
            }
            let top = rng.below(900) as f32;
            layout.layout_visible(&doc, top..top + 200.0, 20.0, &SHAPER);
            let changed = placed(&mut layout);
            layout.places_dirty = true;
            assert_eq!(changed, placed(&mut layout), "seed {seed}, step {step}");
        }
    }
}

#[test]
fn a_key_places_its_own_block_and_none_after_it() {
    for (name, set) in [
        ("paragraph", Block::new(builtin::PARAGRAPH)),
        (
            "quotation",
            Block::new(builtin::PARAGRAPH).with_parents([builtin::BLOCKQUOTE]),
        ),
        (
            "card",
            Block::new(builtin::PARAGRAPH).with_parents(["callout"]),
        ),
    ] {
        let mut doc = testing::fresh_with_schema(super::presented::follow_tests::schema());
        doc.set_block_type(0, set.clone()).unwrap();
        for _ in 0..500 {
            doc.insert(doc.len(), "a few words here").unwrap();
            doc.split_block(doc.len(), set.clone()).unwrap();
        }
        doc.take_changes();
        let mut layout = layout();
        layout.sync(&doc);
        layout.layout_visible(&doc, 0.0..400.0, 0.0, &SHAPER);
        let last = layout.block_top(500);
        for (text, moves) in [("x", false), ("words that take another row ", true)] {
            let text = text.repeat(if moves { 3 } else { 1 });
            let before = layout.tally.blocks_placed;
            doc.insert(1, &text).unwrap();
            layout.sync(&doc);
            layout.layout_visible(&doc, 0.0..400.0, 0.0, &SHAPER);
            let height = layout.total_height();
            assert_eq!(layout.block_top(500) > last, moves, "{name}: {text}");
            assert!(height > last, "{name}");
            let placed = layout.tally.blocks_placed - before;
            assert!(placed <= 2, "{name}: {text}: placed {placed} blocks");
        }
    }
}
