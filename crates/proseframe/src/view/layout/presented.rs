use std::ops::Range;
use std::rc::Rc;

use crate::engine::{Boundary, NodeRef};
use crate::model::{Block, Document, Schema};
use crate::view::extension::{MeasureText, ShaperText};
use crate::view::node::{Insets, NodeInfo};
use crate::view::presentation::{GapHeight, NodeLook, Presentation};
use crate::view::shaper::Shaper;

use super::{
    DocumentLayout, InsetsKey, KeptInsets, NodeSlot, Rect, Resynced, SameAttrs, Slot, is_list_entry,
};
use crate::engine::moving::PlaceFinder;

#[cfg(test)]
mod follow_tests;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct PresentedNode {
    first_key: u64,
    pub(super) level: Option<usize>,
    pub(super) blocks: Range<usize>,
    pub(super) look: NodeLook,
}

pub(super) type RoomKey = (u64, Option<usize>, Vec<String>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GapAnchor {
    Block(u64),
    End,
    Gone,
}

#[derive(Clone, Debug)]
pub(super) struct PlacedGap {
    index: usize,
    boundary: Boundary,
    anchor: GapAnchor,
    reach: Option<Range<usize>>,
    pub(super) boundary_block: Option<usize>,
    around: Vec<(usize, Range<usize>)>,
    chain: Vec<String>,
    height: GapHeight,
    node: Option<PresentedNode>,
    measured: Option<(f32, f32)>,
    pub(super) room: (f32, f32),
    x: f32,
    width: f32,
    pub(super) top: f32,
}

impl PlacedGap {
    pub(super) fn holds(&self, node: &NodeSlot) -> bool {
        node.entry.is_some()
            && self
                .around
                .iter()
                .any(|(level, blocks)| *level == node.level && *blocks == node.blocks)
    }
}

#[derive(Default)]
struct StretchKeys {
    index: Option<std::collections::HashMap<u64, usize>>,
}

impl StretchKeys {
    fn find(&mut self, slots: &[Slot], stretch: Range<usize>, key: u64) -> Option<usize> {
        const SHORT: usize = 32;
        if stretch.len() <= SHORT {
            return stretch.clone().find(|&i| slots[i].key == key);
        }
        self.index
            .get_or_insert_with(|| stretch.clone().map(|i| (slots[i].key, i)).collect())
            .get(&key)
            .copied()
    }
}

pub(super) fn find(doc: &Document, node: &NodeRef) -> Option<(Range<usize>, Option<usize>)> {
    crate::engine::moving::node_blocks(doc, node)
}

fn placement(presentation: &Presentation) -> (Vec<NodeRef>, Vec<crate::view::presentation::Gap>) {
    (
        presentation
            .nodes
            .iter()
            .filter(|(_, look)| look.collapsed)
            .map(|(node, _)| *node)
            .collect(),
        presentation.gaps.clone(),
    )
}

/// The presentation ([`crate::view::presentation`]).
impl DocumentLayout {
    /// Show the document as `presentation` says, from the next placement
    /// on ([`crate::view::presentation`]): the nodes it names dimmed or
    /// collapsed, and its gaps open. The layout takes in `doc`'s changes
    /// first ([`Self::sync`]), finds the nodes and the places in it, and
    /// follows them through later edits until the next call. A change of
    /// what is collapsed or of the gaps counts as a presentation change
    /// ([`Self::presentation_changes`]), which a motion animates; one of
    /// the opacities alone is paint and does not.
    pub fn set_presentation(&mut self, doc: &Document, presentation: Presentation) {
        self.sync(doc);
        if presentation == self.presentation {
            return;
        }
        let moves = placement(&self.presentation) != placement(&presentation);
        #[cfg(feature = "reflow")]
        let snapshot = (moves && self.wants_reflow_snapshot()).then(|| self.reflow_snapshot_now());
        self.presentation = presentation;
        self.present(doc);
        if moves {
            self.presentation_changes += 1;
            self.reflow_changes += 1;
            #[cfg(feature = "reflow")]
            if self.reflow.snapshots {
                self.keep_reflow_snapshot(snapshot);
            }
        }
        if self.nodes_dirty {
            self.rebuild_nodes(doc, None);
        }
    }

    /// The presentation as last set ([`Self::set_presentation`]).
    pub fn presentation(&self) -> &Presentation {
        &self.presentation
    }

    /// How many changes of the presentation moved something (what is
    /// collapsed, the gaps): the seam a view that animates them watches,
    /// beside [`Self::hiding_changes`].
    pub fn presentation_changes(&self) -> u64 {
        self.presentation_changes
    }

    /// Every change a motion of the page animates: of what is hidden
    /// ([`Self::hiding_changes`]) and of the presentation
    /// ([`Self::presentation_changes`]), counted together.
    pub fn reflow_changes(&self) -> u64 {
        self.reflow_changes
    }

    /// Whether block `index` is in a node the presentation collapses: it
    /// takes no room and is not painted.
    pub fn is_collapsed(&self, index: usize) -> bool {
        self.slots.get(index).is_some_and(|slot| slot.collapsed)
    }

    /// Whether table `t` ([`Self::tables`]) is held whole by a node the
    /// presentation collapses: it takes no room and is not painted.
    pub fn table_is_collapsed(&mut self, t: usize) -> bool {
        self.ensure_places();
        self.table_collapsed.get(t).copied().unwrap_or(false)
    }

    /// The opacity the presentation paints block `index` at: 1 but in a
    /// node it dims (the opacities of nested nodes multiply).
    pub fn block_opacity(&self, index: usize) -> f32 {
        self.slots.get(index).map_or(1.0, |slot| slot.fade)
    }

    /// The gaps open, as placed: each one's index in the presentation's
    /// gaps and its frame in document space, from the top of the room it
    /// keeps to the top of the gap the room leaves after itself, as wide
    /// as what it holds room for would be there. For a gap sized by a node
    /// the frame is the node's own frame on the page after the move, where
    /// an image of it lands ([`crate::view::presentation`], "The landing is
    /// exact"). A gap whose place is not found is left out.
    pub fn gap_frames(&mut self) -> Vec<(usize, Rect)> {
        self.ensure_places();
        self.gap
            .placed
            .iter()
            .filter(|gap| gap.boundary_block.is_some())
            .map(|gap| {
                (
                    gap.index,
                    Rect::new(gap.x, gap.top, gap.width, gap.room.0.max(0.0)),
                )
            })
            .collect()
    }

    /// The room `node` takes in the flow where it stands: its frame (its
    /// view's insets included) and the gap it leaves after itself, so the
    /// distance from its frame's top to where what follows it begins. A
    /// node-sized gap at the node's own place ([`GapHeight::Node`]) opens
    /// exactly this much.
    ///
    /// For a host that moves a gap of its own ([`GapHeight::Px`]) to or
    /// from a node's room on its own clock: a node arriving, collapsed while
    /// its gap opens, or one leaving, its room taken before it is removed
    /// and closed after. Its blocks are laid out with `shaper` first, so the
    /// room is measured, never an estimate; what the presentation does to
    /// the node (collapsed or not) does not change it. `None` when the node
    /// is not found.
    pub fn node_room(&mut self, doc: &Document, node: NodeRef, shaper: &dyn Shaper) -> Option<f32> {
        self.sync(doc);
        self.ensure_nodes(doc, shaper);
        let (blocks, level) = find(doc, &node)?;
        for index in blocks.clone() {
            self.ensure_block(doc, index, shaper);
        }
        let node = PresentedNode {
            first_key: self.slots[blocks.start].key,
            level,
            blocks,
            look: NodeLook::PLAIN,
        };
        let (frame, after) = self.room_here(&node);
        Some(frame + after)
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn gap_frames_between(
        &mut self,
    ) -> Vec<(usize, Rect, Option<usize>, Option<usize>)> {
        self.ensure_places();
        let takes_room =
            |slot: &Slot| !slot.collapsed && !(slot.hiding.whole && slot.hiding.band.is_none());
        self.gap
            .placed
            .iter()
            .filter_map(|gap| {
                let at = gap.boundary_block?.min(self.slots.len());
                let frame = Rect::new(gap.x, gap.top, gap.width, gap.room.0.max(0.0));
                let above = (0..at).rev().find(|&b| takes_room(&self.slots[b]));
                let below = (at..self.slots.len()).find(|&b| takes_room(&self.slots[b]));
                Some((gap.index, frame, above, below))
            })
            .collect()
    }

    pub(super) fn gap_rooms_placed(&self) -> Vec<(Boundary, f32, f32, f32, f32)> {
        self.gap
            .placed
            .iter()
            .filter(|gap| gap.boundary_block.is_some())
            .map(|gap| {
                (
                    gap.boundary,
                    gap.top,
                    gap.room.0 + gap.room.1,
                    gap.x,
                    gap.width,
                )
            })
            .collect()
    }

    pub(crate) fn with_collapsed(
        &self,
        blocks: &[(usize, (f32, f32), Rc<super::BlockLayout>)],
    ) -> Vec<(usize, (f32, f32), Rc<super::BlockLayout>)> {
        let mut out = blocks.to_vec();
        if !self.presented.iter().any(|node| node.look.collapsed) || blocks.is_empty() {
            return out;
        }
        let lo = blocks.iter().map(|(i, _, _)| *i).min().unwrap_or(0);
        let hi = blocks.iter().map(|(i, _, _)| *i).max().unwrap_or(0);
        for (index, slot) in self
            .slots
            .iter()
            .enumerate()
            .take(hi + 2)
            .skip(lo.saturating_sub(1))
        {
            let Some(layout) = slot.layout.clone().filter(|_| slot.collapsed) else {
                continue;
            };
            if slot.cell.is_some() || layout.hiding.whole {
                continue;
            }
            let at = out
                .iter()
                .rposition(|(i, _, _)| *i < index)
                .map_or(0, |p| p + 1);
            out.insert(at, (index, (slot.place.x, slot.place.y), layout));
        }
        out
    }

    pub(super) fn presenting(&self) -> bool {
        !self.presented.is_empty() || !self.gap.placed.is_empty()
    }

    pub(super) fn present(&mut self, doc: &Document) {
        let mut presented: Vec<PresentedNode> = Vec::new();
        for (node, look) in &self.presentation.nodes {
            let Some((blocks, level)) = find(doc, node) else {
                continue;
            };
            let first_key = self.slots[blocks.start].key;
            presented.retain(|p| !(p.first_key == first_key && p.level == level));
            presented.push(PresentedNode {
                first_key,
                level,
                blocks,
                look: *look,
            });
        }
        self.presented = presented;
        let gaps: Vec<PlacedGap> = self
            .presentation
            .gaps
            .iter()
            .enumerate()
            .map(|(index, gap)| PlacedGap {
                index,
                boundary: gap.at,
                anchor: self
                    .slots
                    .get(gap.at.index)
                    .map_or(GapAnchor::End, |slot| GapAnchor::Block(slot.key)),
                reach: None,
                boundary_block: None,
                around: Vec::new(),
                chain: Vec::new(),
                height: gap.height,
                node: None,
                measured: None,
                room: (0.0, 0.0),
                x: 0.0,
                width: 0.0,
                top: 0.0,
            })
            .collect();
        self.gap.placed = gaps;
        #[cfg(test)]
        if follow_tests::reference() {
            self.locate_gaps_reference(doc);
            self.look();
            return;
        }
        self.locate_gaps(doc);
        self.look();
    }

    pub(super) fn follow_presentation(&mut self, doc: &Document) {
        #[cfg(test)]
        if follow_tests::reference() {
            self.follow_presentation_reference(doc);
            return;
        }
        let resynced = self.resynced;
        let mut keys = StretchKeys::default();
        let mut presented = std::mem::take(&mut self.presented);
        presented.retain_mut(|node| {
            let Some(index) = self.follow_key(node.first_key, node.blocks.start, &mut keys) else {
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
        let schema = doc.schema();
        let mut finder = PlaceFinder::new(doc);
        for g in 0..self.gap.placed.len() {
            let before = self.gap.placed[g].boundary.index;
            let placed = self.gap.placed[g].boundary_block.is_some();
            let index = match self.gap.placed[g].anchor {
                GapAnchor::Block(key) => {
                    let index = self.follow_key(key, before, &mut keys);
                    if index.is_none() {
                        self.gap.placed[g].anchor = GapAnchor::Gone;
                    }
                    index
                }
                GapAnchor::End => Some(self.slots.len()),
                GapAnchor::Gone => None,
            };
            match index {
                Some(index) => self.gap.placed[g].boundary.index = index,
                None => self.gap.placed[g].boundary_block = None,
            }
            if let Some(node) = self.gap.placed[g].node.clone() {
                let followed = self
                    .follow_key(node.first_key, node.blocks.start, &mut keys)
                    .and_then(|index| {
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
            let after = self.gap.placed[g].boundary.index;
            let kept = match (&self.gap.placed[g].height, &self.gap.placed[g].reach) {
                (GapHeight::Px(_), Some(reach)) => resynced.kept(reach, before, after),
                _ => None,
            };
            let Some(delta) = kept else {
                self.locate_gap(doc, g, &mut finder);
                continue;
            };
            let moved = |r: &Range<usize>| {
                let start = r
                    .start
                    .checked_add_signed(delta)
                    .expect("kept in the document");
                start..start + r.len()
            };
            let box_now = placed.then(|| self.gap_box(schema, &self.gap.placed[g].chain));
            let gap = &mut self.gap.placed[g];
            gap.measured = None;
            gap.reach = gap.reach.as_ref().map(moved);
            if let Some((x, width)) = box_now {
                for (_, blocks) in &mut gap.around {
                    *blocks = moved(blocks);
                }
                gap.boundary_block = Some(after);
                gap.x = x;
                gap.width = width;
            }
        }
        self.gaps_located();
        self.look();
    }

    fn follow_key(&self, key: u64, before: usize, keys: &mut StretchKeys) -> Option<usize> {
        let resynced = self.resynced;
        match resynced.followed(before) {
            Some(at) if self.slots.get(at).is_some_and(|slot| slot.key == key) => Some(at),
            None if resynced == Resynced::Everything => None,
            None => {
                let Resynced::Stretch { start, end, .. } = resynced else {
                    unreachable!("only a stretch leaves a slot unfollowed");
                };
                keys.find(&self.slots, start..end, key)
            }
            Some(_) => self.slots.iter().position(|slot| slot.key == key),
        }
    }

    fn locate_gaps(&mut self, doc: &Document) {
        let mut finder = PlaceFinder::new(doc);
        for g in 0..self.gap.placed.len() {
            self.locate_gap(doc, g, &mut finder);
        }
        self.gaps_located();
    }

    fn locate_gap(&mut self, doc: &Document, g: usize, finder: &mut PlaceFinder<'_>) {
        let schema = doc.schema();
        let to = self.gap.placed[g].boundary;
        self.gap.placed[g].boundary_block = None;
        self.gap.placed[g].measured = None;
        self.gap.placed[g].reach = None;
        if to.index > self.slots.len() {
            return;
        }
        let (place, reach) = finder.find(to);
        self.gap.placed[g].reach = Some(reach);
        let Some(place) = place else {
            return;
        };
        let around = place.containers;
        let chain = place.chain;
        let node = match self.gap.placed[g].height {
            GapHeight::Px(_) => None,
            GapHeight::Node(node) => {
                let Some((blocks, level)) = find(doc, &node) else {
                    return;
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
            None => self.gap_box(schema, &chain),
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

    pub(super) fn rebox_gaps(&mut self, schema: &Schema) {
        for g in 0..self.gap.placed.len() {
            if self.gap.placed[g].boundary_block.is_none() {
                continue;
            }
            let chain = &self.gap.placed[g].chain;
            let (x, width) = match &self.gap.placed[g].node {
                Some(node) => self.node_box_at(schema, node, chain),
                None => self.gap_box(schema, chain),
            };
            let gap = &mut self.gap.placed[g];
            gap.x = x;
            gap.width = width;
        }
    }

    fn gaps_located(&mut self) {
        self.gap.unmeasured = self
            .gap
            .placed
            .iter()
            .any(|gap| gap.node.is_some() && gap.boundary_block.is_some());
        self.places_dirty = true;
    }

    fn gap_box(&self, schema: &Schema, chain: &[String]) -> (f32, f32) {
        let (left, right) =
            self.host_padding_parts(schema, schema.default_block_name(), chain, None);
        (left, (self.width - left - right).max(0.0))
    }

    fn node_box_at(&self, schema: &Schema, node: &PresentedNode, chain: &[String]) -> (f32, f32) {
        let first = &self.slots[node.blocks.start];
        let viewed = match node.level {
            Some(level) => first
                .block
                .parents
                .get(level)
                .is_some_and(|entry| self.container_view(schema, entry).is_some()),
            None => {
                self.may_have_block_views
                    && self.block_view(schema, &first.block.type_name).is_some()
            }
        };
        if viewed {
            let (mut left, mut right) = (0.0, 0.0);
            for (level, entry) in chain.iter().enumerate() {
                if is_list_entry(schema, entry) {
                    left += self.typography.list_indent;
                } else if self.container_view(schema, entry).is_some() {
                    let insets = self.cached_insets(&self.container_key(entry, level));
                    left += insets.left;
                    right += insets.right;
                }
            }
            return (left, (self.width - left - right).max(0.0));
        }
        let moved = self.moved_block(node, chain, node.blocks.start);
        let (left, right) = self.host_padding(schema, &moved, Some(first.key));
        (left, (self.width - left - right).max(1.0))
    }

    fn moved_block(&self, node: &PresentedNode, chain: &[String], index: usize) -> Block {
        let block = &self.slots[index].block;
        let above = self.above(node);
        let mut parents = chain.to_vec();
        parents.extend(block.parents.iter().skip(above).cloned());
        Block {
            parents,
            ..block.clone()
        }
    }

    fn above(&self, node: &PresentedNode) -> usize {
        let first = &self.slots[node.blocks.start].block;
        node.level.unwrap_or(first.parents.len())
    }

    fn inside(&self, n: usize, node: &PresentedNode) -> bool {
        let slot = &self.nodes[n];
        let within = slot.blocks.start >= node.blocks.start && slot.blocks.end <= node.blocks.end;
        within
            && slot.cell.is_none()
            && match node.level {
                Some(level) => slot.entry.is_none() || slot.level >= level,
                None => slot.entry.is_none(),
            }
    }

    fn room_of(
        &self,
        node: &PresentedNode,
        height_of: &dyn Fn(usize) -> f32,
        trailing_of: &dyn Fn(usize) -> Option<f32>,
        insets_of: &dyn Fn(usize) -> Insets,
    ) -> (f32, f32) {
        let mut opens: Vec<(usize, usize)> = Vec::new();
        let mut closes: Vec<(usize, usize)> = Vec::new();
        for n in 0..self.nodes.len() {
            if !self.inside(n, node) {
                continue;
            }
            if let Some((first, last)) = self.nodes[n].own {
                opens.push((first, n));
                closes.push((last, n));
            }
        }
        opens.sort_by_key(|&(block, n)| (block, self.nodes[n].level));
        closes.sort_by_key(|&(block, n)| (block, std::cmp::Reverse(self.nodes[n].level)));
        let (mut y, mut last_trailing) = (0.0_f32, 0.0_f32);
        let mut seen_tables: Vec<usize> = Vec::new();
        let mut index = node.blocks.start;
        while index < node.blocks.end {
            let (items, height, trailing) = match self.slots[index].cell {
                Some(cell) => {
                    if seen_tables.contains(&cell.table) {
                        index += 1;
                        continue;
                    }
                    seen_tables.push(cell.table);
                    let table = &self.tables[cell.table];
                    let blocks: Vec<usize> = table
                        .cells
                        .iter()
                        .flat_map(|cell| cell.blocks.iter().copied())
                        .collect();
                    let trailing = (!table.hidden).then_some(table.gap_after);
                    (blocks, table.stack_height(), trailing)
                }
                None => (vec![index], height_of(index), trailing_of(index)),
            };
            for &(block, n) in &opens {
                if items.contains(&block) {
                    y += insets_of(n).top;
                }
            }
            y += height;
            let t = trailing.unwrap_or(0.0).clamp(0.0, height.max(0.0));
            let ending: Vec<usize> = closes
                .iter()
                .filter(|(block, _)| items.contains(block))
                .map(|&(_, n)| n)
                .collect();
            if !ending.is_empty() {
                let mut bottom = y - t;
                for n in ending {
                    bottom += insets_of(n).bottom;
                }
                y = bottom + t;
            }
            if trailing.is_some() {
                last_trailing = t;
            }
            index += 1;
        }
        (y - last_trailing, last_trailing)
    }

    fn room_here(&self, node: &PresentedNode) -> (f32, f32) {
        self.room_of(
            node,
            &|index| self.slots[index].height,
            &|index| self.own_trailing(super::StackItem::Block(index)),
            &|n| self.nodes[n].insets,
        )
    }

    pub(super) fn size_gaps(&mut self) {
        for g in 0..self.gap.placed.len() {
            let room = match (&self.gap.placed[g].height, &self.gap.placed[g].node) {
                (GapHeight::Px(px), _) => {
                    let px = if px.is_nan() { 0.0 } else { px.max(0.0) };
                    (px, 0.0)
                }
                (GapHeight::Node(_), Some(node)) => match self.gap.placed[g].measured {
                    Some(room) => room,
                    None => self.room_here(node),
                },
                (GapHeight::Node(_), None) => (0.0, 0.0),
            };
            self.gap.placed[g].room = room;
        }
    }

    pub(super) fn ensure_gaps(&mut self, doc: &Document, shaper: &dyn Shaper) {
        if self.gap.placed.iter().all(|gap| gap.node.is_none())
            || (!self.gap.unmeasured && self.gap.rooms_stamp == Some(self.tally.invalidations))
        {
            return;
        }
        self.gap.unmeasured = false;
        if self.gap.rooms_stamp != Some(self.tally.invalidations) {
            self.gap.rooms.clear();
        }
        self.gap.rooms_stamp = Some(self.tally.invalidations);
        let schema = doc.schema().clone();
        for g in 0..self.gap.placed.len() {
            let Some(node) = self.gap.placed[g].node.clone() else {
                continue;
            };
            if self.gap.placed[g].boundary_block.is_none() {
                continue;
            }
            for index in node.blocks.clone() {
                self.ensure_block(doc, index, shaper);
            }
            let chain = self.gap.placed[g].chain.clone();
            let above = self.above(&node);
            let first = &self.slots[node.blocks.start].block;
            if first.parents.get(..above) == Some(chain.as_slice()) {
                self.gap.placed[g].measured = None;
                continue;
            }
            let key: RoomKey = (node.first_key, node.level, chain.clone());
            if let Some(&room) = self.gap.rooms.get(&key) {
                self.gap.placed[g].measured = Some(room);
                continue;
            }
            let room = self.room_moved(doc, &schema, &node, &chain, shaper);
            self.gap.rooms.insert(key, room);
            self.gap.placed[g].measured = Some(room);
        }
        self.places_dirty = true;
    }

    fn room_moved(
        &mut self,
        doc: &Document,
        schema: &Schema,
        node: &PresentedNode,
        chain: &[String],
        shaper: &dyn Shaper,
    ) -> (f32, f32) {
        let above = self.above(node);
        let shift = |level: usize| level.saturating_sub(above) + chain.len();
        let inside: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| self.inside(n, node))
            .collect();
        let mut insets_at: Vec<(usize, Insets)> = Vec::new();
        for &n in &inside {
            let slot = &self.nodes[n];
            let Some(entry) = slot.entry.clone() else {
                insets_at.push((n, slot.insets));
                continue;
            };
            let level = shift(slot.level);
            let key = InsetsKey::Container(entry, level, slot.attrs.clone().map(SameAttrs));
            let insets = match self.node_cache.insets.get(&key) {
                Some(kept) if kept.measured => kept.insets,
                _ => {
                    let insets = self.ask_insets_at(n, level, &ShaperText(shaper));
                    self.node_cache.insets.insert(
                        key,
                        KeptInsets {
                            insets,
                            measured: true,
                        },
                    );
                    insets
                }
            };
            insets_at.push((n, insets));
        }
        let mut heights: Vec<(usize, f32, Option<f32>)> = Vec::new();
        for index in node.blocks.clone() {
            if self.slots[index].cell.is_some() {
                continue;
            }
            let moved = self.moved_block(node, chain, index);
            let (left, right) = self.host_padding(schema, &moved, Some(self.slots[index].key));
            let width = (self.width - left - right).max(1.0);
            let layout = self.layout_block_as(doc, index, moved, width, shaper);
            let trailing = if layout.hiding.whole {
                layout.hiding.band.is_some().then_some(0.0)
            } else if layout.background.is_some() {
                Some(layout.style.gap_after - layout.style.gap_before)
            } else {
                Some(layout.style.gap_after)
            };
            heights.push((index, layout.height, trailing));
        }
        let find = |index: usize| heights.iter().find(|(i, _, _)| *i == index);
        self.room_of(
            node,
            &|index| find(index).map_or(self.slots[index].height, |(_, h, _)| *h),
            &|index| find(index).and_then(|(_, _, t)| *t),
            &|n| {
                insets_at
                    .iter()
                    .find(|(m, _)| *m == n)
                    .map_or(self.nodes[n].insets, |(_, insets)| *insets)
            },
        )
    }

    fn ask_insets_at(&self, n: usize, level: usize, text: &dyn MeasureText) -> Insets {
        let node = &self.nodes[n];
        let first = &self.slots[node.blocks.start];
        let info = NodeInfo {
            type_name: &node.type_name,
            node: self.node_ref(node),
            entry: node.entry.as_deref(),
            attrs: node.attrs.as_deref(),
            level,
            block: node.entry.is_none().then_some(&first.block),
            blocks: node.blocks.clone(),
            selected: false,
            opacity: 1.0,
            collapsed: false,
            frame: Rect::default(),
            text_frame: Rect::default(),
            insets: Insets::ZERO,
            first_row: None,
            last_row: None,
            typography: &self.typography,
        };
        node.view.insets(&info, text).sanitized()
    }

    fn look(&mut self) {
        let before: Vec<bool> = self.slots.iter().map(|slot| slot.collapsed).collect();
        for slot in &mut self.slots {
            slot.collapsed = false;
            slot.fade = 1.0;
        }
        for node in &self.presented {
            let opacity = node.look.sanitized_opacity();
            let in_part_of_a_table = {
                let table_of = |index: usize| {
                    self.slots
                        .get(index)
                        .and_then(|slot| slot.cell.map(|cell| cell.table))
                };
                let first = table_of(node.blocks.start);
                let last = table_of(node.blocks.end.saturating_sub(1));
                (first.is_some()
                    && node.blocks.start > 0
                    && table_of(node.blocks.start - 1) == first)
                    || (last.is_some() && table_of(node.blocks.end) == last)
            };
            for index in node.blocks.clone() {
                let slot = &mut self.slots[index];
                slot.fade *= opacity;
                if node.look.collapsed && !in_part_of_a_table {
                    slot.collapsed = true;
                }
            }
        }
        let changed = self
            .slots
            .iter()
            .zip(&before)
            .any(|(slot, before)| slot.collapsed != *before);
        if changed {
            self.places_dirty = true;
            self.nodes_dirty = true;
        }
        self.fade_nodes();
    }

    pub(super) fn fade_nodes(&mut self) {
        for n in 0..self.nodes.len() {
            let mut fade = 1.0;
            for node in &self.presented {
                if self.inside(n, node) {
                    fade *= node.look.sanitized_opacity();
                }
            }
            self.nodes[n].fade = fade;
        }
    }
}
