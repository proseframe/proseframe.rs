use std::cell::Cell;
use std::rc::Rc;

use super::*;
use crate::model::{BlockSpec, Range as Positions, builtin, testing};
use crate::view::extension::MeasureText;
use crate::view::node::{NodeInfo, NodeView};
use crate::view::presentation::{Gap, NodeLook};
use crate::view::typography::Typography;

thread_local! {
    static REFERENCE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn reference() -> bool {
    REFERENCE.with(Cell::get)
}

impl DocumentLayout {
    pub(super) fn follow_presentation_reference(&mut self, doc: &Document) {
        let index_of = |key: u64| self.slots.iter().position(|slot| slot.key == key);
        let mut presented = std::mem::take(&mut self.presented);
        presented.retain_mut(|node| {
            let Some(index) = index_of(node.first_key) else {
                return false;
            };
            let at = NodeRef {
                pos: self.block_start(index),
                level: node.level,
            };
            match find(doc, &at) {
                Some((blocks, _)) => {
                    node.blocks = blocks;
                    true
                }
                None => false,
            }
        });
        self.presented = presented;
        for g in 0..self.gap.placed.len() {
            let index = match self.gap.placed[g].anchor {
                GapAnchor::Block(key) => index_of(key),
                GapAnchor::End => Some(self.slots.len()),
                GapAnchor::Gone => unreachable!("the reference keeps every key"),
            };
            match index {
                Some(index) => self.gap.placed[g].boundary.index = index,
                None => self.gap.placed[g].boundary_block = None,
            }
            if let Some(node) = self.gap.placed[g].node.clone() {
                let followed = index_of(node.first_key).and_then(|index| {
                    find(
                        doc,
                        &NodeRef {
                            pos: self.block_start(index),
                            level: node.level,
                        },
                    )
                });
                match followed {
                    Some((blocks, _)) => {
                        if let Some(node) = &mut self.gap.placed[g].node {
                            node.blocks = blocks;
                        }
                    }
                    None => self.gap.placed[g].node = None,
                }
            }
        }
        self.locate_gaps_reference(doc);
        self.look();
    }

    pub(super) fn locate_gaps_reference(&mut self, doc: &Document) {
        let schema = doc.schema();
        for g in 0..self.gap.placed.len() {
            let to = self.gap.placed[g].boundary;
            self.gap.placed[g].boundary_block = None;
            self.gap.placed[g].measured = None;
            if to.index > self.slots.len() {
                continue;
            }
            let places = crate::engine::moving::places_in(doc, to.index);
            let Some(place) = crate::engine::moving::find_place(places, to) else {
                continue;
            };
            let around = place.containers();
            let chain = place.chain.clone();
            let node = match self.gap.placed[g].height {
                GapHeight::Px(_) => None,
                GapHeight::Node(node) => {
                    let Some((blocks, level)) = find(doc, &node) else {
                        continue;
                    };
                    Some(PresentedNode {
                        first_key: self.slots[blocks.start].key,
                        level,
                        blocks,
                        look: NodeLook::PLAIN,
                    })
                }
            };
            let (x, width) = match &node {
                Some(node) => self.node_box_at(schema, node, &chain),
                None => {
                    let probe = Block::new(schema.default_block_name()).with_parents(chain.clone());
                    let (left, right) = self.host_padding(schema, &probe, None);
                    (left, (self.width - left - right).max(0.0))
                }
            };
            let gap = &mut self.gap.placed[g];
            gap.boundary = place.boundary;
            gap.boundary_block = Some(to.index);
            gap.around = around;
            gap.chain = chain;
            gap.node = node;
            gap.x = x;
            gap.width = width;
        }
        self.gap.unmeasured = self
            .gap
            .placed
            .iter()
            .any(|gap| gap.node.is_some() && gap.boundary_block.is_some());
        self.places_dirty = true;
    }
}

struct Card;

impl NodeView for Card {
    fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::new(12.0, 8.0, 4.0, 6.0)
    }
}

pub(in crate::view::layout) struct Rng(pub(in crate::view::layout) u64);

impl Rng {
    pub(in crate::view::layout) fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub(in crate::view::layout) fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    pub(in crate::view::layout) fn chance(&mut self, one_in: usize) -> bool {
        self.below(one_in) == 0
    }
}

pub(in crate::view::layout) fn schema() -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside").instanced())
        .unwrap()
        .add_block(BlockSpec::container("callout"))
        .unwrap();
    schema
}

fn some_block(rng: &mut Rng) -> Block {
    let paragraph = Block::new(builtin::PARAGRAPH);
    let aside = if rng.chance(2) {
        "aside:a1"
    } else {
        "aside:b2"
    };
    match rng.below(14) {
        0..=4 => paragraph,
        5 => paragraph.with_parents([builtin::BLOCKQUOTE]),
        6 => paragraph.with_parents(["callout"]),
        7 => paragraph.with_parents([aside]),
        8 => paragraph.with_parents([builtin::BLOCKQUOTE, "callout"]),
        9 => Block::new(builtin::BULLET_ITEM),
        10 => Block::new(builtin::BULLET_ITEM).with_parents([builtin::BULLET_ITEM]),
        11 => paragraph.with_parents([builtin::BULLET_ITEM]),
        12 => Block::new(builtin::ORDERED_ITEM).with_parents(["callout"]),
        _ => Block::new(builtin::HORIZONTAL_RULE),
    }
}

pub(in crate::view::layout) fn some_document(rng: &mut Rng, blocks: usize) -> Document {
    let mut doc = testing::fresh_with_schema(schema());
    for i in 0..blocks {
        let block = some_block(rng);
        let atom = block.type_name == builtin::HORIZONTAL_RULE;
        if i == 0 {
            let _ = doc.set_block_type(0, block);
        } else if doc.split_block(doc.len(), block).is_err() {
            continue;
        }
        if !atom {
            let _ = doc.insert(doc.len(), "a few words here");
        }
    }
    doc.take_changes();
    testing::without_history(&mut doc)
}

fn somewhere(rng: &mut Rng, doc: &Document) -> usize {
    rng.below(doc.len() + 1)
}

fn some_marker(rng: &mut Rng, doc: &Document) -> (usize, usize) {
    let index = rng.below(doc.block_count());
    (index, doc.block(index).unwrap().range.start)
}

pub(in crate::view::layout) fn some_edit(rng: &mut Rng, doc: &mut Document) {
    match rng.below(11) {
        0..=2 => {
            let at = somewhere(rng, doc);
            let block = some_block(rng);
            let _ = doc.split_block(at, block);
        }
        3 | 4 => {
            let (_, marker) = some_marker(rng, doc);
            let _ = doc.join_block(marker);
        }
        5 => {
            let from = somewhere(rng, doc);
            let to = (from + 1 + rng.below(40)).min(doc.len());
            let _ = doc.delete(Positions::new(from, to));
        }
        6 => {
            let at = somewhere(rng, doc);
            let _ = doc.insert(at, "more");
        }
        7 | 8 => {
            let (index, _) = some_marker(rng, doc);
            let block = some_block(rng);
            let _ = doc.set_block_type(index, block);
        }
        9 => {
            let (index, _) = some_marker(rng, doc);
            let _ = doc.delete_block(index);
        }
        _ => {
            if rng.chance(3) {
                let block = some_block(rng);
                let _ = doc.insert_block_at_start(block);
            } else {
                let (_, marker) = some_marker(rng, doc);
                let _ = doc.insert_table(marker, 1 + rng.below(2), 1 + rng.below(2));
            }
        }
    }
}

pub(in crate::view::layout) fn some_presentation(rng: &mut Rng, doc: &Document) -> Presentation {
    let mut presentation = Presentation::new();
    for _ in 0..rng.below(16) {
        let at = Boundary {
            index: rng.below(doc.block_count() + 2),
            depth: rng.below(3),
            in_next: rng.chance(3),
        };
        let height = if rng.chance(8) {
            let (_, marker) = some_marker(rng, doc);
            GapHeight::Node(NodeRef {
                pos: marker,
                level: (!rng.chance(2)).then(|| rng.below(2)),
            })
        } else {
            GapHeight::Px(4.0 + rng.below(40) as f32)
        };
        presentation = presentation.with_gap(Gap::new(at, height));
    }
    for _ in 0..rng.below(3) {
        let (_, marker) = some_marker(rng, doc);
        let look = if rng.chance(3) {
            NodeLook::collapsed()
        } else {
            NodeLook::faded(0.5)
        };
        let node = NodeRef {
            pos: marker,
            level: (!rng.chance(2)).then(|| rng.below(2)),
        };
        presentation = presentation.with_node(node, look);
    }
    presentation
}

fn state(layout: &mut DocumentLayout) -> String {
    let frames = layout.gap_frames();
    let gaps: Vec<_> = layout
        .gap
        .placed
        .iter()
        .map(|gap| {
            (
                gap.index,
                gap.boundary,
                gap.boundary_block,
                gap.around.clone(),
                gap.chain.clone(),
                gap.x,
                gap.width,
                gap.node.clone(),
                gap.measured,
                gap.room,
                gap.top,
            )
        })
        .collect();
    let slots: Vec<_> = layout
        .slots
        .iter()
        .map(|slot| (slot.key, layout.place_of(slot).y, slot.collapsed, slot.fade))
        .collect();
    format!(
        "gaps {gaps:?}\nnodes {:?}\nframes {frames:?}\nunmeasured {}\nslots {slots:?}",
        layout.presented, layout.gap.unmeasured
    )
}

fn as_reference<T>(f: impl FnOnce() -> T) -> T {
    REFERENCE.with(|r| r.set(true));
    let out = f();
    REFERENCE.with(|r| r.set(false));
    out
}

pub(in crate::view::layout) fn layout() -> DocumentLayout {
    let mut layout = DocumentLayout::new(Typography::default());
    layout.set_width(600.0);
    layout.set_node_view("callout", Rc::new(Card));
    layout.set_node_view("aside", Rc::new(Card));
    layout
}

#[test]
fn following_through_edits_equals_finding_everything_again() {
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let blocks = 4 + rng.below(40);
        let mut doc = some_document(&mut rng, blocks);
        let (mut fast, mut slow) = (layout(), layout());
        let presentation = some_presentation(&mut rng, &doc);
        fast.set_presentation(&doc, presentation.clone());
        as_reference(|| slow.set_presentation(&doc, presentation));
        assert_eq!(state(&mut fast), state(&mut slow), "seed {seed}, presented");
        for step in 0..40 {
            for _ in 0..1 + rng.below(3) {
                some_edit(&mut rng, &mut doc);
            }
            match rng.below(12) {
                0 => {
                    let presentation = some_presentation(&mut rng, &doc);
                    fast.set_presentation(&doc, presentation.clone());
                    as_reference(|| slow.set_presentation(&doc, presentation));
                }
                1 => {
                    let width = 300.0 + rng.below(400) as f32;
                    fast.set_width(width);
                    slow.set_width(width);
                    fast.sync(&doc);
                    as_reference(|| slow.sync(&doc));
                }
                _ => {
                    fast.sync(&doc);
                    as_reference(|| slow.sync(&doc));
                }
            }
            assert_eq!(
                state(&mut fast),
                state(&mut slow),
                "seed {seed}, step {step}"
            );
        }
    }
}

#[test]
fn following_header_gaps_equals_finding_everything_again() {
    let mut rng = Rng(7);
    let mut doc = testing::fresh_with_schema(schema());
    for i in 0..200 {
        if i > 0 {
            doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
                .unwrap();
        }
        doc.insert(doc.len(), "the words of one turn").unwrap();
    }
    doc.take_changes();
    let mut doc = testing::without_history(&mut doc);
    let mut presentation = Presentation::new();
    for b in (0..200).step_by(4) {
        presentation = presentation.with_gap(Gap::new(Boundary::new(b, 0), GapHeight::Px(24.0)));
    }
    let (mut fast, mut slow) = (layout(), layout());
    fast.set_presentation(&doc, presentation.clone());
    as_reference(|| slow.set_presentation(&doc, presentation));
    for step in 0..400 {
        let (index, marker) = some_marker(&mut rng, &doc);
        match rng.below(5) {
            0 => {
                let at = marker + 1 + rng.below(10);
                let _ = doc.split_block(at.min(doc.len()), Block::new(builtin::PARAGRAPH));
            }
            1 => {
                let _ = doc.join_block(marker);
            }
            2 => {
                let _ = doc.delete_block(index);
            }
            3 => {
                let end = doc.block(index).unwrap().range.end;
                let _ = doc.delete(Positions::new(marker + 1, end));
                let _ = doc.insert(marker + 1, "typed again");
            }
            _ => {
                let _ = doc.insert(marker + 1, "a word ");
            }
        }
        fast.sync(&doc);
        as_reference(|| slow.sync(&doc));
        assert_eq!(state(&mut fast), state(&mut slow), "step {step}");
    }
}
