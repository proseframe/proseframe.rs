use super::presented::follow_tests::{Rng, layout, some_document, some_edit, some_presentation};
use super::*;
use crate::engine::hidden::{Hidden, HiddenRange, HiddenText, Hiding};
use crate::model::{Range as Positions, testing};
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

struct SomeWords;

impl HiddenText for SomeWords {
    fn hidden(&self, doc: &crate::model::Contents) -> Vec<HiddenRange> {
        let mut out = Vec::new();
        for block in doc.blocks() {
            let text = doc.block_text(block.index).unwrap_or_default();
            let at = block.range.start + 1;
            if text.starts_with("more") {
                let band = Placeholder::block(12.0, "rest");
                out.push(HiddenRange::folded(block.range).with_placeholder(band));
            } else if text.is_ascii() {
                let few = text.match_indices("few ").map(|(i, few)| {
                    let range = HiddenRange::omitted(Positions::new(at + i, at + i + few.len()));
                    range.with_placeholder(Placeholder::inline(9.0, "word"))
                });
                out.extend(few);
            }
        }
        out
    }
}

#[test]
fn hiding_what_changed_equals_hiding_everything_again() {
    let mut followed = 0;
    for seed in 1..=200u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let blocks = 4 + rng.below(20);
        let mut doc = some_document(&mut rng, blocks);
        let hiding = Rc::new(Hiding::new());
        hiding.set("words".into(), Rc::new(SomeWords));
        let mut layout = layout();
        layout.set_hiding(Some(hiding.clone()));
        layout.sync(&doc);
        for step in 0..40 {
            let before = hiding.resolve(&doc);
            for _ in 0..1 + rng.below(2) {
                if rng.chance(2) {
                    let at = 1 + rng.below(doc.len());
                    let _ = doc.insert(at, ["x", "few ", "more"][rng.below(3)]);
                } else if rng.chance(2) {
                    let at = 1 + rng.below(doc.len());
                    let _ = doc.delete(Positions::new(at, (at + 1).min(doc.len())));
                } else {
                    some_edit(&mut rng, &mut doc);
                }
            }
            if rng.chance(3) {
                continue;
            }
            layout.sync(&doc);
            let after = hiding.resolve(&doc);
            followed += usize::from(after.edited_since(&before).is_some());
            let again = Hidden::resolve(&doc, SomeWords.hidden(&doc));
            let parts = |hidden: &Hidden| {
                let shown: Vec<_> = hidden.placeholders().cloned().collect();
                let ranges = (hidden.spans().to_vec(), hidden.omitted().to_vec());
                (ranges, hidden.hidden_blocks().to_vec(), shown)
            };
            assert_eq!(parts(&after), parts(&again), "seed {seed}, step {step}");
            for (index, slot) in layout.slots.iter().enumerate() {
                let wanted = again.block_hiding_in(&doc, index);
                assert_eq!(
                    slot.hiding, wanted,
                    "seed {seed}, step {step}, block {index}"
                );
            }
        }
    }
    assert!(followed > 1000, "followed {followed} edits");
}
