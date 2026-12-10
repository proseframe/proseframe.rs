//! The gap cursor: a port of prosemirror-gapcursor.
//!
//! # Attribution
//!
//! A port of `GapCursor.valid`, `closedBefore`, `closedAfter`, `needsGap`,
//! `GapCursor.findGapCursorFrom` and `GapBookmark.resolve` from
//! `src/gapcursor.ts`, and of the plugin's `arrow`, `handleClick` and the
//! `beforeinput` textblock-opening from `src/index.ts`, of
//! [prosemirror-gapcursor](https://github.com/ProseMirror/prosemirror-gapcursor)
//! (MIT, Copyright (C) 2015-2017 by Marijn Haverbeke
//! <marijn@haverbeke.berlin> and others). Same branches, same order; each
//! function names the one it came from. TipTap's StarterKit installs the
//! plugin unchanged (`@tiptap/extensions` `Gapcursor`), and no node of
//! its schema sets `allowGapCursor` (only `Details`, which is not here).
//!
//! # Where a gap position lives in the flat model
//!
//! The reference's gap cursor is a `ResolvedPos` **between blocks**: a
//! position whose parent is not a textblock, at some depth of the tree.
//! Here a block boundary is one position -- the marker of the block after
//! it, or `len()` after the last block -- and that one number also names
//! the text caret at the end of the block before (`selection.rs`, "Legal
//! positions"). The **kind** tells them apart: `Selection::Gap` at a
//! marker is the gap before that block, `Selection::Text` at the same
//! number is the caret at the end of the block before. The gap before the
//! first block is position 0, which no text caret may hold.
//!
//! One flat boundary stands for **several** tree positions, one per
//! depth: between `hr` and `blockquote(hr)` the reference has "after the
//! rule at the document's level" and "inside the quote before its rule",
//! and `findGapCursorFrom` visits them in order, so the two are two gaps
//! that a paragraph typed into lands in different parents. A gap here
//! therefore carries the **depth** of its tree position beside the
//! boundary (`positions_at` lists a boundary's positions in the
//! reference's forward order: after the block before, level by level
//! outwards to the deepest common ancestor, then inwards to before the
//! block after). Every position is read on `Tree` as a
//! `PmPos::Between`: the path of nodes down to the parent, and the
//! index of the child the position stands before.
//!
//! # `closedBefore` / `closedAfter` on the chain model
//!
//! Both walk up from the position's depth. At a depth where the position
//! is at its parent's start (end), the parent counts as closed when it is
//! `isolating` (a table, a cell), else the walk goes on up; otherwise the
//! sibling before (after) is followed down its last-child (first-child)
//! spine: an atom block or an isolating node closes, a textblock does
//! not. Reaching the document's start (end) closes. The tree's node kinds
//! are the reference's: a quote and a list item descend, a list descends
//! to its item, a table and a cell are isolating, a rule or an image
//! block is an atom (`needsGap`), a textblock has inline content. Then
//! `valid` asks the parent's `contentMatchAt(index).defaultType`: a
//! paragraph for the document, a quote, a cell and an item (`paragraph
//! block*`), so those are the parents that can hold a gap; a list
//! (`listItem+`) and a table (`table_row+`) cannot. The row level the
//! tree leaves out is never valid either (`(table_cell |
//! table_header)*`), so skipping it changes no answer.

use crate::model::tablemap::Axis;
use crate::model::{Block, Result};

use crate::engine::blocks;
use crate::engine::capture_keys::apply;
use crate::engine::command::{CommandStep, Direction};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;
use crate::engine::tree::{Kind, Node, PmPos, Tree};

/// Where a gap cursor stands, for a caller outside the engine (the view's
/// geometry, the reference notation), for a valid gap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GapContext {
    /// The block boundary: the index of the block after the gap, or the
    /// block count for the gap after the last block.
    pub boundary: usize,
    /// The tree depth of the gap's position (0 at the document's level).
    pub depth: usize,
    /// The parent chain a paragraph opened at the gap would carry.
    pub parents: Vec<String>,
    /// A block inside the gap's parent, for the parent's geometry: the
    /// parent's first block.
    pub inside: usize,
    /// One past the parent's last block: the boundary of a gap that ends
    /// its parent.
    pub end: usize,
}

fn needs_gap(node: &Node) -> bool {
    node.kind == Kind::Atom || node.isolating()
}

fn default_is_textblock(parent: &Node) -> bool {
    match parent.kind {
        Kind::Doc
        | Kind::Container { table: false, .. }
        | Kind::Cell { .. }
        | Kind::Item { .. } => true,
        Kind::List { .. } | Kind::Container { table: true, .. } | Kind::Textblock | Kind::Atom => {
            false
        }
    }
}

fn closed_before(tree: &Tree, path: &[Node], next: usize) -> bool {
    let depth = path.len() - 1;
    for d in (0..=depth).rev() {
        let parent = &path[d];
        let child_start = if d == depth { next } else { path[d + 1].start };
        if child_start == parent.start {
            if parent.isolating() {
                return true;
            }
            continue;
        }
        let mut before = tree.child_at(d, child_start - 1);
        let mut before_depth = d + 1;
        loop {
            if needs_gap(&before) {
                return true;
            }
            if before.kind == Kind::Textblock {
                return false;
            }
            before = tree.child_at(before_depth, before.end - 1);
            before_depth += 1;
        }
    }
    true
}

fn closed_after(tree: &Tree, path: &[Node], next: usize) -> bool {
    let depth = path.len() - 1;
    for d in (0..=depth).rev() {
        let parent = &path[d];
        let child_end = if d == depth { next } else { path[d + 1].end };
        if child_end == parent.end {
            if parent.isolating() {
                return true;
            }
            continue;
        }
        let mut after = tree.child_at(d, child_end);
        let mut after_depth = d + 1;
        loop {
            if needs_gap(&after) {
                return true;
            }
            if after.kind == Kind::Textblock {
                return false;
            }
            after = tree.child_at(after_depth, after.start);
            after_depth += 1;
        }
    }
    true
}

pub(crate) fn valid(tree: &Tree, pos: &PmPos) -> bool {
    let PmPos::Between { path, next } = pos else {
        return false;
    };
    if !closed_before(tree, path, *next) || !closed_after(tree, path, *next) {
        return false;
    }
    default_is_textblock(path.last().expect("a path holds the document"))
}

pub(crate) fn positions_at(tree: &Tree, boundary: usize) -> Vec<PmPos> {
    let count = tree.len();
    let mut out = Vec::new();
    if boundary > count {
        return out;
    }
    let before = (boundary > 0).then(|| tree.ancestors(boundary - 1));
    let after = (boundary < count).then(|| tree.ancestors(boundary));
    match (before, after) {
        (Some(a), Some(b)) => {
            let common = a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count() - 1;
            for k in (common..a.len() - 1).rev() {
                out.push(PmPos::Between {
                    path: a[..=k].to_vec(),
                    next: boundary,
                });
            }
            for k in common + 1..b.len() - 1 {
                out.push(PmPos::Between {
                    path: b[..=k].to_vec(),
                    next: boundary,
                });
            }
        }
        (Some(a), None) => {
            for k in (0..a.len() - 1).rev() {
                out.push(PmPos::Between {
                    path: a[..=k].to_vec(),
                    next: count,
                });
            }
        }
        (None, Some(b)) => {
            for k in 0..b.len() - 1 {
                out.push(PmPos::Between {
                    path: b[..=k].to_vec(),
                    next: 0,
                });
            }
        }
        (None, None) => {}
    }
    out
}

pub(crate) fn find_gap_cursor_from(
    tree: &Tree,
    start: PmPos,
    forward: bool,
    must_move: bool,
) -> Option<PmPos> {
    let pos = start;
    if !must_move && valid(tree, &pos) {
        return Some(pos);
    }
    let path = tree.path_of(&pos);
    let depth = path.len() - 1;
    let mut found: Option<(usize, Node)> = None;
    for d in (0..=depth).rev() {
        let parent = &path[d];
        let sibling_at = if d == depth {
            match &pos {
                PmPos::Text { block, offset } => {
                    let len = tree.info(*block).text_range().len();
                    let there = if forward { *offset < len } else { *offset > 0 };
                    if there {
                        return None;
                    }
                    None
                }
                PmPos::Between { next, .. } => {
                    if forward {
                        (*next < parent.end).then_some(*next)
                    } else {
                        (*next > parent.start).then(|| *next - 1)
                    }
                }
            }
        } else if forward {
            (path[d + 1].end < parent.end).then(|| path[d + 1].end)
        } else {
            (path[d + 1].start > parent.start).then(|| path[d + 1].start - 1)
        };
        if let Some(at) = sibling_at {
            found = Some((d, tree.child_at(d, at)));
            break;
        } else if d == 0 {
            return None;
        }
        let cur = PmPos::Between {
            path: path[..d].to_vec(),
            next: if forward { parent.end } else { parent.start },
        };
        if valid(tree, &cur) {
            return Some(cur);
        }
    }
    let (d, mut next) = found?;
    let mut path = path[..=d].to_vec();
    loop {
        if next.is_leaf() {
            return None;
        }
        let inside_depth = path.len();
        let inside = if forward {
            tree.child_at(inside_depth, next.start)
        } else {
            tree.child_at(inside_depth, next.end - 1)
        };
        path.push(next);
        let cur = PmPos::Between {
            path: path.clone(),
            next: if forward { inside.start } else { inside.end },
        };
        if valid(tree, &cur) {
            return Some(cur);
        }
        next = inside;
    }
}

fn valid_position(tree: &Tree, boundary: usize, depth: usize) -> Option<PmPos> {
    positions_at(tree, boundary)
        .into_iter()
        .find(|p| matches!(p, PmPos::Between { path, .. } if path.len() - 1 == depth))
        .filter(|p| valid(tree, p))
}

impl Editor {
    pub(crate) fn gap_boundary(&self, pos: usize) -> Option<usize> {
        if pos == self.doc.len() {
            return Some(self.doc.block_count());
        }
        self.doc.is_block(pos).then(|| self.doc.block_at(pos).index)
    }

    pub(crate) fn boundary_pos(&self, boundary: usize) -> usize {
        self.doc
            .block(boundary)
            .map_or(self.doc.len(), |b| b.range.start)
    }

    pub(crate) fn gap_at(&self, pos: &PmPos) -> Option<Selection> {
        let PmPos::Between { path, next } = pos else {
            return None;
        };
        Some(Selection::Gap {
            pos: self.boundary_pos(*next),
            depth: path.len() - 1,
        })
    }

    pub(crate) fn gap_position(&self, tree: &Tree, pos: usize, depth: usize) -> Option<PmPos> {
        let boundary = self.gap_boundary(pos)?;
        valid_position(tree, boundary, depth)
    }

    /// Where the gap cursor stands, when the selection is one and it is
    /// still a valid gap ([`GapContext`]); `None` otherwise.
    pub fn gap_cursor_context(&self) -> Option<GapContext> {
        let Selection::Gap { pos, depth } = self.selection else {
            return None;
        };
        let tree = self.tree();
        let at = self.gap_position(&tree, pos, depth)?;
        let PmPos::Between { path, next } = &at else {
            return None;
        };
        let parent = path.last()?;
        Some(GapContext {
            boundary: *next,
            depth,
            parents: gap_block(&tree, parent).parents,
            inside: parent.start,
            end: parent.end,
        })
    }

    pub(crate) fn gap_arrow(
        &mut self,
        axis: Axis,
        direction: Direction,
        end_of_textblock: bool,
    ) -> Option<CommandStep> {
        let forward = direction == Direction::Forward;
        if let Selection::Text { anchor, head, .. } = self.selection
            && axis == Axis::Horizontal
        {
            let side = if forward {
                anchor.max(head)
            } else {
                anchor.min(head)
            };
            if !self.end_of_textblock_horizontal(side, forward) {
                return None;
            }
        }
        let tree = self.tree();
        let (start, must_move) = match self.selection.clone() {
            Selection::Text { anchor, head, .. } => {
                let side = if forward {
                    anchor.max(head)
                } else {
                    anchor.min(head)
                };
                let at_edge = match axis {
                    Axis::Horizontal => self.end_of_textblock_horizontal(side, forward),
                    Axis::Vertical => end_of_textblock,
                };
                if !at_edge {
                    return None;
                }
                let block = self.caret_block(side).index;
                (beside(&tree, block, forward), false)
            }
            Selection::Node { pos, level, end } => {
                if let (Some(level), Some(run)) = (level, self.node_selection_blocks()) {
                    let mut path = tree.ancestors(run.start);
                    let depth = path
                        .iter()
                        .position(
                            |n| matches!(n.kind, Kind::Container { level: l, .. } if l == level),
                        )
                        .expect("the container is on its first block's path");
                    path.truncate(depth);
                    let next = if forward { run.end } else { run.start };
                    (PmPos::Between { path, next }, false)
                } else if self.doc.is_block(pos) {
                    (beside(&tree, self.doc.block_at(pos).index, forward), false)
                } else {
                    let block = self.doc.block_at(pos);
                    let side = if forward { end } else { pos };
                    let offset = side - block.text_range().start;
                    (
                        PmPos::Text {
                            block: block.index,
                            offset,
                        },
                        false,
                    )
                }
            }
            Selection::Cells(cells) => {
                let map = self.doc.table(&cells.table)?;
                let cell = map.cell(&cells.head)?;
                let first = *cell.blocks.first()?;
                let ancestors = tree.ancestors(first);
                let depth = ancestors
                    .iter()
                    .position(|n| matches!(n.kind, Kind::Cell { .. }))?;
                let node = &ancestors[depth];
                (
                    PmPos::Between {
                        path: ancestors[..=depth].to_vec(),
                        next: if forward { node.end } else { node.start },
                    },
                    false,
                )
            }
            Selection::All { .. } => (
                PmPos::Between {
                    path: tree.ancestors(0)[..1].to_vec(),
                    next: if forward { tree.len() } else { 0 },
                },
                false,
            ),
            Selection::Gap { pos, depth } => (self.gap_position(&tree, pos, depth)?, true),
        };
        let found = find_gap_cursor_from(&tree, start, forward, must_move)?;
        let gap = self.gap_at(&found)?;
        Some(apply(self, gap))
    }

    pub(crate) fn click_gap(&mut self, boundary: usize) -> Option<CommandStep> {
        let tree = self.tree();
        let found = positions_at(&tree, boundary)
            .into_iter()
            .find(|p| valid(&tree, p))?;
        let gap = self.gap_at(&found)?;
        Some(apply(self, gap))
    }

    pub(crate) fn open_block_at_gap(&mut self) -> Result<Option<CommandStep>> {
        let Selection::Gap { pos, depth } = self.selection else {
            return Ok(None);
        };
        let tree = self.tree();
        let Some(PmPos::Between { path, next }) = self.gap_position(&tree, pos, depth) else {
            return Ok(None);
        };
        let parent = path.last().expect("a path holds the document");
        let block = gap_block(&tree, parent);
        if !self.config.allows_block(&block) {
            return Ok(Some(CommandStep::Rejected(Rejection::BlockTypeNotAllowed(
                block,
            ))));
        }
        let at = self.boundary_pos(next);
        self.doc.open_block_at(at, block)?;
        let opened = self.doc.block(next).expect("the block just opened");
        self.move_selection(Selection::caret(opened.text_range().start));
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn gap_select_node(&mut self, forward: bool) -> Result<CommandStep> {
        let Selection::Gap { pos, depth } = self.selection else {
            return Ok(CommandStep::done());
        };
        let tree = self.tree();
        let Some(PmPos::Between { path, next }) = self.gap_position(&tree, pos, depth) else {
            return Ok(CommandStep::done());
        };
        let depth = path.len() - 1;
        let parent = &path[depth];
        let node = if forward {
            (next < parent.end).then(|| tree.child_at(depth, next))
        } else {
            (next > parent.start).then(|| tree.child_at(depth, next - 1))
        };
        Ok(match node {
            Some(node) => self.select_tree_node(&node),
            None => CommandStep::done(),
        })
    }
}

fn beside(tree: &Tree, index: usize, forward: bool) -> PmPos {
    let mut path = tree.ancestors(index);
    path.pop();
    PmPos::Between {
        path,
        next: if forward { index + 1 } else { index },
    }
}

fn gap_block(tree: &Tree, parent: &Node) -> Block {
    let inside = tree.block(parent.start);
    let mut block = blocks::default_block(tree.schema());
    block.parents = match parent.kind {
        Kind::Doc => Vec::new(),
        Kind::Container { level, .. } | Kind::Cell { level } => inside.parents[..=level].to_vec(),
        Kind::Item { level } => {
            let mut parents = inside.parents[..level].to_vec();
            parents.push(inside.type_name.clone());
            parents
        }
        Kind::List { .. } | Kind::Textblock | Kind::Atom => inside.parents.clone(),
    };
    if tree.schema().table_container(&block).is_some() {
        for key in crate::model::tables::REQUIRED_CELL_ATTRS {
            if let Some(value) = inside.attrs.get(key) {
                block.attrs.insert(key.to_owned(), value.clone());
            }
        }
    }
    block
}
