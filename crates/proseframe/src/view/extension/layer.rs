use super::api::Extension;

/// Where an extension paints, named for what is under it and what is
/// over it.
///
/// The view's own drawing, bottom to top, with the four layers in it:
///
/// 1. each block's own box (a code block's panel, a block renderer's
///    drawing), then a table's washes and hairlines;
/// 2. **[`Layer::BelowSelection`]**;
/// 3. the selection;
/// 4. **[`Layer::BelowText`]**;
/// 5. the quote bars and list markers, the glyphs with their underlines
///    and strikethroughs, then the inline atoms;
/// 6. **[`Layer::AboveText`]**;
/// 7. the composition underline and the caret;
/// 8. **[`Layer::AboveCaret`]**.
///
/// Everything is in document space and inside the view's content mask.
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
///
/// What is painted at one slot is one **group**. A layer's groups are
/// painted in ascending `order`, each over the ones before it on every
/// front end — one that batches its drawing by shape kind opens a
/// compositing layer per group, so a path in a later group is never
/// drawn under a rectangle in an earlier one. Inside a group the
/// extensions paint in the order they were installed, so a later one
/// draws over an earlier one at the same slot.
///
/// Most extensions paint at order 0 of the layers they use. An extension
/// that draws two things in one layer, one of which must cover the
/// other whatever shapes they are made of, declares two slots.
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
    /// Order 0 of the layer.
    fn from(layer: Layer) -> Slot {
        Slot::new(layer, 0)
    }
}

crate::model::pub_for_internals_item! {
    /// The groups painted in one layer: each slot in ascending order, with
    /// the indices of the extensions that declared it, in installation
    /// order.
    ///
    /// [`crate::adapter::front_end::paint::draw`] paints a
    /// [`crate::adapter::front_end::paint::Step::Layer`] in exactly this
    /// order; it is public so a test can pin the order without a window.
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
