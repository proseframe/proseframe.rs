use super::api::Extension;

/// Where an extension paints, named for what is under it and what is
/// over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Layer {
    /// Over the blocks' boxes and the tables, under the selection and
    /// the text: a highlight, which the selection still reads over and
    /// the glyphs stay readable on.
    BelowSelection,
    /// Over the selection, under the text: a fill or a shape the glyphs
    /// sit on that the selection should not tint.
    BelowText,
    /// Over the text and the inline atoms, under the caret: an
    /// underline, a strikethrough, a bracket, a badge, a margin note.
    AboveText,
    /// Over everything the view draws, the caret included: an overlay
    /// that must not be covered, such as a drag preview or a debugging
    /// outline.
    AboveCaret,
}

impl Layer {
    /// The four layers, bottom to top.
    pub const ALL: [Layer; 4] = [
        Layer::BelowSelection,
        Layer::BelowText,
        Layer::AboveText,
        Layer::AboveCaret,
    ];
}

/// One place an extension paints: a [`Layer`], and an order inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot {
    /// The layer.
    pub layer: Layer,
    /// The order inside it; lower is painted first.
    pub order: i32,
}

impl Slot {
    /// A layer and an order inside it.
    pub const fn new(layer: Layer, order: i32) -> Slot {
        Slot { layer, order }
    }
}

impl From<Layer> for Slot {
    fn from(layer: Layer) -> Slot {
        Slot::new(layer, 0)
    }
}

crate::model::pub_for_internals_item! {
    pub fn slot_groups(layer: Layer, extensions: &[Box<dyn Extension>]) -> Vec<(Slot, Vec<usize>)> {
        let mut groups: Vec<(Slot, Vec<usize>)> = Vec::new();
        for (index, extension) in extensions.iter().enumerate() {
            let mut slots = extension.slots();
            slots.retain(|slot| slot.layer == layer);
            slots.sort();
            slots.dedup();
            for slot in slots {
                match groups.iter_mut().find(|(s, _)| *s == slot) {
                    Some((_, members)) => members.push(index),
                    None => groups.push((slot, vec![index])),
                }
            }
        }
        groups.sort_by_key(|(slot, _)| slot.order);
        groups
    }
}
