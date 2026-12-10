//! Moving a node to another place between blocks:
//! [`crate::engine::Command::MoveNode`], and the places a node may go.
//!
//! # Attribution
//!
//! What a move does is what prosemirror-view's `drop` handler does with
//! a dragged node selection that is moved, not copied (`input.ts`,
//! `handlers.drop` with `dragging.move`): the node is deleted where it
//! stood (`tr.deleteSelection()`), put in at the drop position mapped
//! through that deletion, and selected there (a `NodeSelection` of a
//! selectable node, otherwise the dropped range). The node goes in
//! whole, as `tr.replaceRange` puts a closed slice of one node between
//! two blocks, so its own content and attributes are untouched (MIT,
//! Copyright (C) 2015-2017 by Marijn Haverbeke <marijn@haverbeke.berlin>
//! and others). The drop *position* is the host's: TipTap's DragHandle
//! extension and prosemirror-dropcursor decide where a drag lands, and
//! here a host decides with
//! [`crate::extension::layout::DocumentLayout::boundary_at`].
//!
//! # A place on the flat model
//!
//! A block boundary is one position in the flat sequence and several
//! positions in the tree, one per depth: between an aside's last block
//! and the paragraph after it a node can go at the aside's end or after
//! the aside. A [`Boundary`] names one of them as a gap cursor does
//! ([`crate::engine::Selection::Gap`]): the boundary and the tree depth
//! of the parent the node lands in. The places a node may go are those
//! whose parent holds blocks: the document, a container that is not a
//! table, a list item past its own paragraph, and a list between two of
//! its items. An item put between two items joins their list; anything
//! else put there splits the list in two, as the flat model has no list
//! node to refuse it (a list is the run of its items). A table holds
//! rows, so it is not one.
//!
//! # What moves
//!
//! A node is a run of whole blocks: a block, a container, or a list
//! item, named by its own block ([`NodeRef::block`]), which moves with
//! everything nested under it. A **run** of sibling nodes moves as one
//! ([`crate::engine::Command::MoveNodes`]): a multi-block selection, or
//! the nodes a keyboard move steps. Moved, each
//! block keeps its type, its
//! attributes, its text with every mark on it (an inline atom and a range
//! annotation are the same instances after the move) and the part of its
//! chain inside the node, so a container keeps its id and with it its
//! attributes, and what it holds stays nested as it was. Only the part of
//! each chain above the node changes, to the new parent's. The move is
//! one undo entry of its own.
//!
//! A peer's concurrent edit inside a moved node stays where the node
//! was: the flat store has no move, so the node is written at its new
//! place and deleted at its old one, and text a peer typed into the old
//! blocks meanwhile is kept there. A block a peer added inside a moved
//! container names the container, so after the merge the container is
//! in two runs, which is read and never repaired
//! ([`crate::model::containers`]).

use crate::model::{Block, ContainerRef, Range, Result};

use crate::engine::command::{CommandEffects, CommandStep};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::gap_cursor::positions_at;
use crate::engine::selection::Selection;
use crate::engine::tree::{Kind, Node, PmPos, Tree};

/// A node to move ([`crate::engine::Command::MoveNode`]), named as a
/// node selection names one ([`crate::engine::Selection::Node`]): the
/// block whose marker is at `pos` (a textblock or a block atom), or with
/// a `level` the container at that level of that block's chain, which
/// must start there ([`Contents::container_at`](crate::model::Contents::container_at)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeRef {
    /// The marker of the node's first block.
    pub pos: usize,
    /// The container's level, or `None` for one block.
    pub level: Option<usize>,
}

impl NodeRef {
    /// The block whose marker is at `pos`.
    pub const fn block(pos: usize) -> NodeRef {
        NodeRef { pos, level: None }
    }

    /// A container where it stands.
    pub fn container(container: &ContainerRef) -> NodeRef {
        NodeRef {
            pos: container.range.start,
            level: Some(container.level),
        }
    }
}

/// A place between blocks: the block boundary `index` (the index of the
/// block after it, or the block count after the last block) at tree
/// depth `depth`, the depth of the parent a node put there lands in (0
/// for the document's own children), as a gap cursor is named
/// ([`crate::engine::Selection::Gap`]); see the module docs.
///
/// Where one node ends and another starts at the same depth (a section
/// and then a quote), the boundary has two places at that depth, the
/// end of the one and the start of the other: `in_next` is the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Boundary {
    /// The block boundary.
    pub index: usize,
    /// The depth of the parent.
    pub depth: usize,
    /// The parent is the node that starts at the boundary, not one that
    /// ends there or holds both sides of it.
    pub in_next: bool,
}

impl Boundary {
    /// The place at boundary `index` and depth `depth` in the node that
    /// ends there or holds both sides; where the only place at that
    /// depth is at the start of the next node, that one.
    pub const fn new(index: usize, depth: usize) -> Boundary {
        Boundary {
            index,
            depth,
            in_next: false,
        }
    }

    /// The place at boundary `index` and depth `depth` at the start of
    /// the node that starts there.
    pub const fn in_next(index: usize, depth: usize) -> Boundary {
        Boundary {
            index,
            depth,
            in_next: true,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub(crate) boundary: Boundary,
    pub(crate) path: Vec<Node>,
    pub(crate) beside: Node,
    pub(crate) chain: Vec<String>,
}

impl Place {
    pub(crate) fn parent(&self) -> &Node {
        self.path.last().expect("a path holds the document")
    }

    pub(crate) fn containers(&self) -> Vec<(usize, std::ops::Range<usize>)> {
        self.path
            .iter()
            .filter_map(|node| match node.kind {
                Kind::Container { level, .. } => Some((level, node.start..node.end)),
                _ => None,
            })
            .collect()
    }
}

fn cuts_a_table(tree: &Tree, index: usize) -> bool {
    let table = |i: usize| tree.block(i).cell_table();
    index > 0 && index < tree.len() && table(index).is_some() && table(index - 1) == table(index)
}

pub(crate) fn places_at(tree: &Tree, index: usize) -> Vec<Place> {
    if cuts_a_table(tree, index) {
        return Vec::new();
    }
    let mut out: Vec<Place> = positions_at(tree, index)
        .into_iter()
        .filter_map(|position| {
            let PmPos::Between { path, next } = position else {
                return None;
            };
            let parent = path.last()?;
            let holds_blocks = match parent.kind {
                Kind::Doc | Kind::Container { table: false, .. } => true,
                Kind::Item { .. } => next > parent.start,
                Kind::List { .. } => next > parent.start && next < parent.end,
                Kind::Container { table: true, .. }
                | Kind::Cell { .. }
                | Kind::Textblock
                | Kind::Atom => false,
            };
            let in_a_table = path.iter().any(|n| {
                matches!(
                    n.kind,
                    Kind::Container { table: true, .. } | Kind::Cell { .. }
                )
            });
            if !holds_blocks || in_a_table {
                return None;
            }
            let depth = path.len() - 1;
            let side = if next > parent.start { next - 1 } else { next };
            let beside = tree.child_at(depth, side);
            let in_next = parent.kind != Kind::Doc && parent.start == next;
            let chain = chain_in(tree, parent);
            Some(Place {
                boundary: Boundary {
                    index: next,
                    depth,
                    in_next,
                },
                path,
                beside,
                chain,
            })
        })
        .collect();
    out.sort_by_key(|place| (place.boundary.depth, place.boundary.in_next));
    out
}

pub(crate) fn find_place(places: Vec<Place>, to: Boundary) -> Option<Place> {
    let at_depth: Vec<Place> = places
        .into_iter()
        .filter(|place| place.boundary.depth == to.depth)
        .collect();
    if let Some(exact) = at_depth.iter().find(|place| place.boundary == to) {
        return Some(exact.clone());
    }
    (at_depth.len() == 1 && !to.in_next).then(|| at_depth[0].clone())
}

pub(crate) fn places_in(doc: &crate::model::Document, index: usize) -> Vec<Place> {
    if index > doc.block_count() {
        return Vec::new();
    }
    places_at(
        &Tree::new(doc.schema().clone(), doc.blocks().collect()),
        index,
    )
}

pub(crate) struct PlaceFinder<'d> {
    doc: &'d crate::model::Document,
    tree: Option<Tree>,
}

pub(crate) struct FoundPlace {
    pub(crate) boundary: Boundary,
    pub(crate) containers: Vec<(usize, std::ops::Range<usize>)>,
    pub(crate) chain: Vec<String>,
}

impl<'d> PlaceFinder<'d> {
    pub(crate) fn new(doc: &'d crate::model::Document) -> PlaceFinder<'d> {
        PlaceFinder { doc, tree: None }
    }

    pub(crate) fn find(&mut self, to: Boundary) -> (Option<FoundPlace>, std::ops::Range<usize>) {
        let (doc, index) = (self.doc, to.index);
        let count = doc.block_count();
        if index > count {
            return (None, index..index);
        }
        let before = index.checked_sub(1);
        let after = (index < count).then_some(index);
        let schema = doc.schema();
        let alone = |b: usize| {
            let block = doc.cache.block_parts(b).0;
            block.parents.is_empty() && !crate::engine::tree::is_owner(schema, &block.type_name)
        };
        if count > 0 && before.into_iter().chain(after).all(alone) {
            let found = (to.depth == 0 && !to.in_next).then(|| FoundPlace {
                boundary: to,
                containers: Vec::new(),
                chain: Vec::new(),
            });
            return (
                found,
                before.unwrap_or(index)..after.map_or(index, |a| a + 1),
            );
        }
        let tree = self
            .tree
            .get_or_insert_with(|| Tree::new(schema.clone(), doc.blocks().collect()));
        let mut reach: Option<std::ops::Range<usize>> = None;
        for b in before.into_iter().chain(after) {
            for node in tree.ancestors(b).iter().skip(1) {
                reach = Some(match reach {
                    Some(r) => r.start.min(node.start)..r.end.max(node.end),
                    None => node.start..node.end,
                });
            }
        }
        let found = find_place(places_at(tree, index), to).map(|place| FoundPlace {
            boundary: place.boundary,
            containers: place.containers(),
            chain: place.chain,
        });
        (found, reach.unwrap_or(index..index))
    }
}

fn chain_in(tree: &Tree, parent: &Node) -> Vec<String> {
    let inside = tree.block(parent.start);
    match parent.kind {
        Kind::Doc => Vec::new(),
        Kind::Container { level, .. } | Kind::Cell { level } => inside.parents[..=level].to_vec(),
        Kind::Item { level } => {
            let mut parents = inside.parents[..level].to_vec();
            parents.push(inside.type_name.clone());
            parents
        }
        Kind::List { .. } | Kind::Textblock | Kind::Atom => inside.parents.clone(),
    }
}

pub(crate) fn node_blocks(
    doc: &crate::model::Document,
    node: &NodeRef,
) -> Option<(std::ops::Range<usize>, Option<usize>)> {
    if node.pos >= doc.len() || !doc.is_block(node.pos) {
        return None;
    }
    match node.level {
        Some(level) => {
            let container = doc.container_at(node.pos, level)?;
            (container.range.start == node.pos).then_some((container.blocks, Some(level)))
        }
        None => {
            let first = doc.block_at(node.pos);
            let index = first.index;
            let owner = &first.block;
            if !crate::engine::tree::is_owner(doc.schema(), &owner.type_name) {
                return Some((index..index + 1, None));
            }
            let level = owner.parents.len();
            let mut end = index + 1;
            while let Some(info) = doc.block(end) {
                let parents = &info.block.parents;
                let nested = parents.len() > level
                    && parents[..level] == owner.parents[..]
                    && parents[level] == owner.type_name;
                if !nested {
                    break;
                }
                end += 1;
            }
            Some((index..end, None))
        }
    }
}

pub(crate) fn is_item_type(schema: &crate::model::Schema, name: &str) -> bool {
    crate::engine::tree::is_owner(schema, name)
}

#[derive(Clone, Debug)]
struct Resolved {
    node: Node,
    parent: Node,
    above: usize,
    level: Option<usize>,
}

#[derive(Clone, Debug)]
struct Run {
    nodes: Vec<Resolved>,
    blocks: std::ops::Range<usize>,
    above: usize,
}

impl Run {
    fn holds(&self, node: &Node) -> bool {
        self.nodes.iter().any(|resolved| resolved.node == *node)
    }

    fn single_level(&self) -> Option<usize> {
        match self.nodes.as_slice() {
            [only] => only.level,
            _ => None,
        }
    }
}

fn node_ref(tree: &Tree, node: &Node) -> Option<NodeRef> {
    let pos = tree.info(node.start).range.start;
    match node.kind {
        Kind::Container { level, .. } => Some(NodeRef {
            pos,
            level: Some(level),
        }),
        Kind::Item { .. } | Kind::Textblock | Kind::Atom => Some(NodeRef::block(pos)),
        Kind::List { .. } | Kind::Cell { .. } | Kind::Doc => None,
    }
}

impl Editor {
    /// The node the selection holds whole: a node selection of a block
    /// atom or of a container. What a drag handle moves
    /// ([`crate::engine::Command::MoveNode`]).
    pub fn selected_node(&self) -> Option<NodeRef> {
        let Selection::Node { pos, level, .. } = self.selection else {
            return None;
        };
        (level.is_some() || self.doc.is_block(pos)).then_some(NodeRef { pos, level })
    }

    /// Every place at block boundary `index` a node may be moved to,
    /// outermost first: the document's own level, then each container,
    /// list or list item the boundary is inside of or at the edge of
    /// ([module docs](self)). Empty past the last boundary and for a
    /// boundary inside a table or between two of a table's blocks. A move of a particular node may still be
    /// refused at one of them (into itself); [`Editor::can`] with
    /// [`crate::engine::Command::MoveNode`] answers that.
    pub fn boundaries_at(&self, index: usize) -> Vec<Boundary> {
        if index > self.doc.block_count() {
            return Vec::new();
        }
        places_at(&self.tree(), index)
            .into_iter()
            .map(|place| place.boundary)
            .collect()
    }

    /// The run of sibling nodes that holds blocks `first..=last`, at the
    /// deepest parent that holds both: what a block handle moves for a
    /// selection over several blocks, and what a keyboard move moves. A
    /// list's items stand for the list (a list is not a node of its own),
    /// so a paragraph and the list after it are the paragraph and the
    /// list's items. Empty when the blocks are inside a table, or `first`
    /// is after `last` or past the end.
    pub fn nodes_covering(&self, first: usize, last: usize) -> Vec<NodeRef> {
        let count = self.doc.block_count();
        if first > last || last >= count {
            return Vec::new();
        }
        let tree = self.tree();
        let a = tree.ancestors(first);
        let b = tree.ancestors(last);
        let table = |path: &[Node]| {
            path.iter()
                .position(|n| matches!(n.kind, Kind::Container { table: true, .. }))
                .unwrap_or(path.len())
        };
        let shared = a
            .iter()
            .zip(b.iter())
            .take_while(|(x, y)| x == y)
            .count()
            .min(table(&a))
            .min(table(&b));
        let Some(depth) = (0..shared).rev().find(|&d| {
            let p = &a[d];
            match p.kind {
                Kind::Doc => true,
                Kind::Container { table: false, .. } => !(p.start == first && p.end == last + 1),
                Kind::Item { .. } => first > p.start,
                _ => false,
            }
        }) else {
            return Vec::new();
        };
        let (start, end) = (first, last + 1);
        let mut out = Vec::new();
        for child in tree.children(depth, start..end) {
            if let Kind::List { .. } = child.kind {
                let items = tree.children(depth + 1, start.max(child.start)..end.min(child.end));
                out.extend(items.iter().filter_map(|item| node_ref(&tree, item)));
                continue;
            }
            out.extend(node_ref(&tree, &child));
        }
        out
    }

    /// The run of nodes the selection is in, for a keyboard move or a
    /// handle pressed on a selected block: the node the selection holds
    /// (a node selection), the innermost node holding the caret (its
    /// block, or its item for an item's own paragraph), or the run of
    /// sibling nodes a range covers ([`Editor::nodes_covering`]). Empty
    /// for a selection of everything, of table cells, a gap cursor, or
    /// inside a table.
    pub fn selected_nodes(&self) -> Vec<NodeRef> {
        if let Some(node) = self.selected_node() {
            return vec![node];
        }
        let (from, to) = match self.selection {
            Selection::Text { anchor, head, .. } => (anchor.min(head), anchor.max(head)),
            _ => return Vec::new(),
        };
        let first = self.doc.block_at(from).index;
        let last_info = self.doc.block_at(to);
        let last = if to > from && last_info.index > first && to <= last_info.text_range().start {
            last_info.index - 1
        } else {
            last_info.index
        };
        self.nodes_covering(first, last)
    }

    /// Where a keyboard move of the run `nodes` goes one step `up` (or
    /// down), as BlockNote's `moveBlocksUp` / `moveBlocksDown` decide it
    /// (`getMovePlacement`, MPL-2.0; reimplemented here from its behavior,
    /// not its code), without entering what it passes: past the sibling
    /// before it (after it, moving down), whole; at the edge of its parent,
    /// out of the parent to its far side (before it, moving up). A list
    /// is passed through: at a list's edge an item steps past the
    /// list's sibling. `None` at the document's edge, for nodes that are
    /// not a run, or when the move would be refused there.
    pub fn step_place(&self, nodes: &[NodeRef], up: bool) -> Option<Boundary> {
        let tree = self.tree();
        let run = self.resolve_run(&tree, nodes)?;
        let first = &run.nodes[0];
        let path = tree.ancestors(run.blocks.start);
        let parent_depth = path.iter().position(|n| *n == first.parent)?;
        let mut depth = parent_depth;
        if matches!(path[depth].kind, Kind::List { .. }) {
            let list = &path[depth];
            let at_edge = if up {
                run.blocks.start == list.start
            } else {
                run.blocks.end == list.end
            };
            if at_edge {
                depth -= 1;
            }
        }
        let parent = path[depth].clone();
        let (index, place_depth) = if up {
            let edge = run.blocks.start == parent.start
                || (matches!(parent.kind, Kind::Item { .. })
                    && run.blocks.start == parent.start + 1);
            if edge {
                if depth == 0 {
                    return None;
                }
                (parent.start, depth - 1)
            } else {
                let sibling = tree.child_at(depth, run.blocks.start - 1);
                match sibling.kind {
                    Kind::List { .. } => {
                        let item = tree.child_at(depth + 1, run.blocks.start - 1);
                        if item.start == sibling.start {
                            (sibling.start, depth)
                        } else {
                            (item.start, depth + 1)
                        }
                    }
                    _ => (sibling.start, depth),
                }
            }
        } else if run.blocks.end == parent.end {
            if depth == 0 {
                return None;
            }
            (parent.end, depth - 1)
        } else {
            let sibling = tree.child_at(depth, run.blocks.end);
            match sibling.kind {
                Kind::List { .. } => {
                    let item = tree.child_at(depth + 1, run.blocks.end);
                    if item.end == sibling.end {
                        (sibling.end, depth)
                    } else {
                        (item.end, depth + 1)
                    }
                }
                _ => (sibling.end, depth),
            }
        };
        let holder = if place_depth < path.len() && place_depth <= depth {
            path[place_depth].clone()
        } else {
            let near = if up { index } else { index - 1 };
            tree.ancestors(near)[place_depth].clone()
        };
        let chain = chain_in(&tree, &holder);
        let places = places_at(&tree, index);
        let place = places
            .iter()
            .find(|p| p.boundary.depth == place_depth && p.chain == chain)
            .or_else(|| places.iter().find(|p| p.chain == chain))?;
        let to = place.boundary;
        self.run_fits(&run, place, to).then_some(to)
    }

    /// Whether moving the run `nodes` to `to` would be applied
    /// ([`crate::engine::Command::MoveNodes`]), decided without copying the
    /// document: what a drag asks of every place under the pointer, and
    /// what [`Editor::can`] answers for a move. A move that leaves the run
    /// where it stands is applied (it changes nothing).
    ///
    /// # Panics
    ///
    /// This function does not panic: a resolved run's blocks are in the
    /// document.
    pub fn can_move(&self, nodes: &[NodeRef], to: Boundary) -> bool {
        let tree = self.tree();
        let Some(run) = self.resolve_run(&tree, nodes) else {
            return false;
        };
        if to.index > self.doc.block_count() {
            return false;
        }
        let Some(place) = find_place(places_at(&tree, to.index), to) else {
            return false;
        };
        if !self.run_fits(&run, &place, place.boundary) {
            return false;
        }
        let first = self
            .doc
            .block(run.blocks.start)
            .expect("the run's first block");
        let last = self
            .doc
            .block(run.blocks.end - 1)
            .expect("the run's last block");
        let at = self
            .doc
            .block(to.index)
            .map_or(self.doc.len(), |info| info.range.start);
        let hidden = self.hidden();
        !(hidden.intersects(Range::new(first.range.start, last.range.end))
            || (at > 0 && hidden.hides(at - 1) && hidden.hides(at)))
    }

    fn run_fits(&self, run: &Run, place: &Place, to: Boundary) -> bool {
        if place.path.iter().any(|node| run.holds(node)) {
            return false;
        }
        if to.index > run.blocks.start && to.index < run.blocks.end {
            return false;
        }
        let chain = chain_in(&self.tree(), place.parent());
        run.blocks.clone().all(|index| {
            let info = self.doc.block(index).expect("a block of the run");
            let mut wanted = info.block.clone();
            let mut parents = chain.clone();
            parents.extend(info.block.parents[run.above..].iter().cloned());
            wanted.parents = parents;
            self.doc.schema().validate_block(&wanted).is_ok()
        })
    }

    fn resolve_node(&self, tree: &Tree, node: NodeRef) -> Option<Resolved> {
        if node.pos >= self.doc.len() || !self.doc.is_block(node.pos) {
            return None;
        }
        let first = self.doc.block_at(node.pos);
        let index = first.index;
        let path = tree.ancestors(index);
        let n = path.len();
        let resolved = match node.level {
            Some(level) => {
                let container = self.doc.container_at(node.pos, level)?;
                if container.range.start != node.pos {
                    return None;
                }
                let depth = path.iter().position(
                    |n| matches!(n.kind, Kind::Container { level: l, .. } if l == level),
                )?;
                Resolved {
                    node: path[depth].clone(),
                    parent: path[depth - 1].clone(),
                    above: level,
                    level: Some(level),
                }
            }
            None if tree.is_item_block(index) => {
                if n < 3 {
                    return None;
                }
                Resolved {
                    node: path[n - 2].clone(),
                    parent: path[n - 3].clone(),
                    above: first.block.parents.len(),
                    level: None,
                }
            }
            None => Resolved {
                node: path.last()?.clone(),
                parent: path[n - 2].clone(),
                above: first.block.parents.len(),
                level: None,
            },
        };
        let outside = Block {
            parents: first.block.parents[..resolved.above].to_vec(),
            ..first.block.clone()
        };
        let in_a_cell = self.doc.schema().table_container(&outside).is_some();
        (!in_a_cell).then_some(resolved)
    }

    fn resolve_run(&self, tree: &Tree, nodes: &[NodeRef]) -> Option<Run> {
        let mut resolved: Vec<Resolved> = nodes
            .iter()
            .map(|node| self.resolve_node(tree, *node))
            .collect::<Option<_>>()?;
        resolved.sort_by_key(|r| r.node.start);
        resolved.dedup_by(|a, b| a.node == b.node);
        let first = resolved.first()?;
        let above = first.above;
        let outside = tree.block(first.node.start).parents[..above].to_vec();
        for pair in resolved.windows(2) {
            if pair[0].node.end != pair[1].node.start {
                return None;
            }
        }
        for r in &resolved {
            if r.above != above || tree.block(r.node.start).parents[..above] != outside[..] {
                return None;
            }
        }
        let blocks = first.node.start..resolved.last()?.node.end;
        if cuts_a_table(tree, blocks.start) || cuts_a_table(tree, blocks.end) {
            return None;
        }
        Some(Run {
            nodes: resolved,
            blocks,
            above,
        })
    }

    pub(crate) fn move_node(&mut self, node: NodeRef, to: Boundary) -> Result<CommandStep> {
        self.move_nodes(&[node], to)
    }

    pub(crate) fn move_nodes(&mut self, nodes: &[NodeRef], to: Boundary) -> Result<CommandStep> {
        let refused = Ok(CommandStep::Rejected(Rejection::CannotMove));
        let tree = self.tree();
        let Some(run) = self.resolve_run(&tree, nodes) else {
            return refused;
        };
        if to.index > self.doc.block_count() {
            return refused;
        }
        let Some(place) = find_place(places_at(&tree, to.index), to) else {
            return refused;
        };
        if place.path.iter().any(|node| run.holds(node))
            || (to.index > run.blocks.start && to.index < run.blocks.end)
        {
            return refused;
        }
        let blocks = run.blocks.clone();
        let first = self.doc.block(blocks.start).expect("the run's first block");
        let last = self
            .doc
            .block(blocks.end - 1)
            .expect("the run's last block");
        let range = Range::new(first.range.start, last.range.end);
        let at = self
            .doc
            .block(to.index)
            .map_or(self.doc.len(), |info| info.range.start);
        let hidden = self.hidden();
        if hidden.intersects(range) || (at > 0 && hidden.hides(at - 1) && hidden.hides(at)) {
            return Ok(CommandStep::Rejected(Rejection::HiddenText));
        }
        let chain = chain_in(&tree, place.parent());
        let above = run.above;
        let rechain = |block: &Block| {
            let mut parents = chain.clone();
            parents.extend(block.parents[above..].iter().cloned());
            parents
        };
        for index in blocks.clone() {
            let info = self.doc.block(index).expect("a block of the run");
            let mut wanted = info.block.clone();
            wanted.parents = rechain(&info.block);
            if self.doc.schema().validate_block(&wanted).is_err() {
                return refused;
            }
        }
        let n = blocks.len();
        let parent = &run.nodes[0].parent;
        let emptied = matches!(parent.kind, Kind::Container { .. })
            && parent.start == blocks.start
            && parent.end == blocks.end;
        let in_place = (to.index == blocks.start || to.index == blocks.end)
            && !(emptied && chain != first.block.parents[..above]);
        let landed = if in_place || to.index <= blocks.start {
            to.index.min(blocks.start)
        } else {
            to.index - n + usize::from(emptied)
        };
        let plain = crate::engine::blocks::default_block(self.doc.schema())
            .with_parents(chain_in(&tree, parent));
        self.doc.close_history();
        self.grouped(|ed| {
            if in_place {
                let writes = blocks
                    .clone()
                    .filter_map(|index| ed.doc.block(index))
                    .map(|info| {
                        let mut block = info.block.clone();
                        block.parents = rechain(&info.block);
                        (info.range.start, block)
                    })
                    .filter(|(pos, block)| ed.doc.block_at(*pos).block != *block)
                    .collect::<Vec<_>>();
                if !writes.is_empty() {
                    ed.doc.rewrite_markers(writes, |_| Ok(()))?;
                }
                return Ok(());
            }
            ed.doc
                .copy_blocks_to(blocks.clone(), to.index, emptied, rechain)?;
            let (start, end) = if to.index <= blocks.start {
                (blocks.start + n, blocks.end + n)
            } else {
                (blocks.start, blocks.end)
            };
            if emptied {
                ed.empty_blocks(start..end, plain)?;
            } else {
                ed.delete_whole_blocks(start, end)?;
            }
            Ok(())
        })?;
        self.doc.close_history();
        let info = self.doc.block(landed).expect("the moved run's first block");
        let end = self
            .doc
            .block(landed + n - 1)
            .map_or(info.range.end, |b| b.range.end);
        let selection = if run.nodes.len() > 1 {
            let text_end = self
                .doc
                .block(landed + n - 1)
                .map_or(end, |b| b.text_range().end);
            self.between(info.text_range().start, text_end, None)
        } else {
            match run.single_level() {
                Some(_) => {
                    let level = chain.len();
                    match self.selectable_container(info.range.start, level) {
                        Some(container) => Selection::container(&container),
                        None => self.between(info.range.start, end, None),
                    }
                }
                None if self.is_selectable_atom_at(info.range.start) => {
                    Selection::node(info.range.start)
                }
                None => {
                    let text = info.text_range();
                    Selection::new(text.start, text.end)
                }
            }
        };
        self.move_selection(selection);
        Ok(CommandStep::Done(CommandEffects::scroll()))
    }
}
