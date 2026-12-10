use std::rc::Rc;

use crate::engine::NodeRef;
use crate::model::Document;
use crate::view::node::ExposedNode;
use crate::view::paint::{self, Decorations, ExposedBlock, Step};
use crate::view::shaper::Shaper;

use super::{BlockLayout, DocumentLayout, Rect, StackItem};

/// One node's laid-out content as steps to paint anywhere: its blocks'
/// text with their marks, decorations and inline atoms, its tables, its
/// block renderers, and the node views' `paint` and `paint_over` of the
/// node and of the nodes inside it, at the node's current wrap width, in
/// **node-local space** (the origin at the top-left of the node's frame).
/// Never the caret, the selection, an extension's layer or a hosted
/// element, and nothing the presentation does to the node (it is painted
/// whole and opaque; the host picks the opacity).
///
/// Paint it with [`paint::run_image`], through a painter that hands out
/// [`NodeImage::blocks`] as its exposed blocks and puts node-local
/// `(0, 0)` where the host wants it, and hooks whose
/// [`paint::PaintParts::nodes`] are [`NodeImage::nodes`]: what GPUI's
/// `NodeImageElement` and egui's `EditorWidget::paint_node_image` do.
#[derive(Clone, Debug)]
pub struct NodeImage {
    node: NodeRef,
    frame: Rect,
    blocks: Vec<(usize, (f32, f32), Rc<BlockLayout>)>,
    nodes: Vec<ExposedNode>,
    steps: Vec<Step>,
}

impl NodeImage {
    /// The node it is an image of.
    pub fn node(&self) -> NodeRef {
        self.node
    }

    /// How wide and how tall it is: the node's frame (its view's, insets
    /// included), or the box of its blocks for a node no view draws, the
    /// gap its last block leaves after itself left out.
    pub fn size(&self) -> (f32, f32) {
        (self.frame.width, self.frame.height)
    }

    /// Where the node's frame was in the document when the image was made
    /// (document space; where it would be, for a node the presentation
    /// collapsed): the image's `(0, 0)` is this frame's top-left.
    pub fn frame(&self) -> Rect {
        self.frame
    }

    /// The node's blocks, node-local: index, the top-left of the block's
    /// box, layout. What the steps' `exposed` indices name, and what a
    /// painter of the image hands out as its exposed blocks.
    pub fn blocks(&self) -> &[(usize, (f32, f32), Rc<BlockLayout>)] {
        &self.blocks
    }

    /// The nodes with views inside the image (the node's own first), with
    /// their frames node-local: what [`Step::Node`] indexes.
    pub fn nodes(&self) -> &[ExposedNode] {
        &self.nodes
    }

    /// What to paint, in order ([`paint::steps`] without the selection,
    /// the caret or a layer; with the inline node views at rest,
    /// `paint::steps_with_inline`).
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

/// A node's image ([`NodeImage`]).
impl DocumentLayout {
    /// The image of `node` ([`NodeImage`]): its blocks laid out where they
    /// are not (the node scrolled off, or collapsed by the presentation),
    /// sharing their layouts with the flow, and its paint steps in
    /// node-local space at its current wrap width. `None` when the node is
    /// not found, or every block of it is hidden.
    ///
    /// A table inside it is drawn as the page draws it. Laid out off the
    /// page, a block's height may change from its estimate and move what
    /// is below it, as any measurement does.
    pub fn node_image(
        &mut self,
        doc: &Document,
        node: NodeRef,
        shaper: &dyn Shaper,
    ) -> Option<NodeImage> {
        self.sync(doc);
        self.ensure_nodes(doc, shaper);
        let (blocks, level) = super::presented::find(doc, &node)?;
        for index in blocks.clone() {
            self.ensure_block(doc, index, shaper);
        }
        self.ensure_places();
        let takes_room = |slot: &super::Slot| !(slot.hiding.whole && slot.hiding.band.is_none());
        if !blocks.clone().any(|index| takes_room(&self.slots[index])) {
            return None;
        }
        let own = (0..self.nodes.len()).find(|&n| {
            let slot = &self.nodes[n];
            slot.blocks == blocks
                && match level {
                    Some(level) => slot.entry.is_some() && slot.level == level,
                    None => slot.entry.is_none(),
                }
        });
        let inside: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| {
                let slot = &self.nodes[n];
                slot.own.is_some()
                    && slot.cell.is_none()
                    && slot.blocks.start >= blocks.start
                    && slot.blocks.end <= blocks.end
                    && match level {
                        Some(level) => slot.entry.is_none() || slot.level >= level,
                        None => slot.entry.is_none(),
                    }
            })
            .collect();
        let frame = match own {
            Some(n) => self.own_frame(n),
            None => self.blocks_box(blocks.clone()),
        };
        let (fx, fy) = (frame.x, frame.y);
        let laid: Vec<(usize, (f32, f32), Rc<BlockLayout>)> = blocks
            .clone()
            .filter(|&index| takes_room(&self.slots[index]))
            .filter_map(|index| {
                let slot = &self.slots[index];
                let layout = slot.layout.clone()?;
                Some((index, (slot.place.x - fx, slot.place.y - fy), layout))
            })
            .collect();
        let mut nodes: Vec<ExposedNode> = Vec::new();
        for n in inside {
            let node_frame = self.own_frame(n);
            let mut exposed = self.exposed_node(n, node_frame);
            exposed.collapsed = self.nodes[n].shown.is_none();
            exposed.opacity = 1.0;
            exposed.translate(-fx, -fy);
            nodes.push(exposed);
        }
        if let Some(n) = own
            && let Some(at) = nodes.iter().position(|e| e.key == self.nodes[n].key)
        {
            let mine = nodes.remove(at);
            nodes.insert(0, mine);
        }
        let mut tables = Vec::new();
        for table in &self.tables {
            let mut cells = table.cells.iter().flat_map(|cell| cell.blocks.iter());
            if table.hidden || !cells.all(|b| blocks.contains(b)) {
                continue;
            }
            let painting = table.painting();
            let shift = |r: Rect| r.translated(-fx, -fy);
            tables.push(paint::Table {
                frame: shift(painting.frame),
                headers: painting.headers.into_iter().map(shift).collect(),
                rules: painting.rules.into_iter().map(shift).collect(),
                resize_handle: None,
            });
        }
        let exposed: Vec<ExposedBlock<'_>> = laid
            .iter()
            .map(|(index, origin, layout)| ExposedBlock {
                index: *index,
                origin: *origin,
                layout: layout.as_ref(),
            })
            .collect();
        let decorations = Decorations {
            tables,
            nodes: crate::view::frame::painted_nodes(&nodes),
            ..Decorations::default()
        };
        let inline = crate::view::inline::exposed(
            doc,
            self,
            &laid,
            &crate::view::inline::StateInputs {
                selection: &crate::engine::Selection::caret(1),
                selection_drawn: false,
                caret_drawn: false,
                focused: false,
                hover: None,
            },
        );
        let steps: Vec<Step> = paint::steps_with_inline(
            &exposed,
            &decorations,
            &inline,
            &self.theme,
            &self.typography,
        )
        .into_iter()
        .filter(|step| !matches!(step, Step::Layer(_) | Step::Caret(_)))
        .collect();
        drop(exposed);
        Some(NodeImage {
            node,
            frame,
            blocks: laid,
            nodes,
            steps,
        })
    }

    fn own_frame(&self, n: usize) -> Rect {
        let node = &self.nodes[n];
        let (x, width) = self.base_box(&self.slots[node.blocks.start]);
        Rect::new(
            x + node.dx,
            node.top,
            (width - node.dwidth).max(0.0),
            (node.bottom - node.top).max(0.0),
        )
    }

    fn blocks_box(&self, blocks: std::ops::Range<usize>) -> Rect {
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut top, mut bottom) = (f32::INFINITY, f32::NEG_INFINITY);
        for index in blocks {
            let slot = &self.slots[index];
            if slot.hiding.whole && slot.hiding.band.is_none() {
                continue;
            }
            left = left.min(slot.place.x);
            right = right.max(slot.place.x + slot.place.width);
            top = top.min(slot.place.y);
            let trailing = self.own_trailing(StackItem::Block(index)).unwrap_or(0.0);
            bottom = bottom.max(slot.place.y + (slot.height - trailing).max(0.0));
        }
        if !left.is_finite() || !top.is_finite() {
            return Rect::default();
        }
        Rect::new(left, top, right - left, (bottom - top).max(0.0))
    }
}
