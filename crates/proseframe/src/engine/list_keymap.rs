//! # Attribution
//!
//! A port of TipTap's `ListKeymap` extension
//! (`packages/extension-list/src/keymap/list-keymap.ts` and its
//! `listHelpers/`: `handleBackspace`, `handleDelete`, `handleTab`,
//! `findListItemPos`, `getNextListDepth`, `hasListBefore`,
//! `nextListIsDeeper`, `nextListIsHigher`), of the list item's
//! branching-list Delete (`packages/extension-list/src/helpers/`:
//! `createBranchingListDeleteKeymap`, `getBranchingNestedListAtCursor`,
//! `hoistBranchingNestedList`), and of the core helpers and commands they
//! call (`core/src/helpers/isNodeActive.ts`, `isAtEndOfNode.ts`,
//! `getNodeAtPosition.ts`, `core/src/commands/joinItemForward.ts`,
//! `lift.ts`, `focus.ts`, `cut.ts`) (MIT, Copyright (c) 2025, Tiptap
//! GmbH), and of prosemirror-transform's `joinPoint` / `join` and
//! prosemirror-commands' `lift` (MIT, Copyright (C) 2015-2017 by Marijn
//! Haverbeke <marijn@haverbeke.berlin> and others). Each function names what it
//! came from.
use crate::model::{BackspaceAtStart, Block, PositionedBlock, Result};

use crate::engine::blocks;
use crate::engine::command::CommandStep;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;
use crate::engine::tree::{Kind, Node, NodeRange, PmPos, Tree};

pub(crate) enum ListDelete {
    Claimed(Box<CommandStep>),
    Declined,
    Changed,
}

impl Editor {
    fn is_list_item_block(&self, tree: &Tree, index: usize) -> bool {
        tree.is_item_block(index) && blocks::is_list_item(self.doc.schema(), tree.block(index))
    }

    fn pm_pos(&self, pos: usize) -> PmPos {
        let block = self.caret_block(pos);
        PmPos::Text {
            block: block.index,
            offset: pos - (block.range.start + 1),
        }
    }

    pub(crate) fn list_keymap_backspace(
        &mut self,
        tree: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        let in_item = ancestors
            .iter()
            .any(|node| matches!(node.kind, Kind::Item { .. }));
        if !in_item {
            let own = &ancestors[depth];
            if own.start == ancestors[depth - 1].start {
                return Ok(None);
            }
            let list = tree.child_at(depth - 1, own.start - 1);
            if !matches!(list.kind, Kind::List { .. }) {
                return Ok(None);
            }
            let Some(last) = (list.start..list.end)
                .rev()
                .find(|&j| self.is_list_item_block(tree, j))
            else {
                return Ok(None);
            };
            let path = tree.ancestors(last);
            let item_depth = path
                .iter()
                .rposition(|n| matches!(n.kind, Kind::Item { .. }) && n.start == last)
                .expect("an item block's own item");
            let item = &path[item_depth];
            if item.end != block.index {
                if !self.join_at(block.range.start)? {
                    return Ok(None);
                }
                self.move_selection(Selection::caret(block.range.start));
                return Ok(Some(CommandStep::scroll()));
            }
            let child = tree.child_at(item_depth, item.end - 1);
            let owner = tree.block(item.start);
            let mut inside = owner.parents.clone();
            inside.push(owner.type_name.clone());
            return match child.kind {
                Kind::Textblock => {
                    let mut cut = block.block.clone();
                    cut.parents = inside;
                    let schema = self.doc.schema();
                    let cut = blocks::not_cell_start(blocks::keep_cell(schema, owner, cut));
                    let joined = self.grouped_if(
                        |ed| {
                            let moved = if cut.is_cell() {
                                ed.doc.set_block_type(block.index, cut).map(|()| true)
                            } else {
                                ed.apply_plan(vec![(block.index, cut)])
                            }?;
                            if !moved {
                                return Ok(None);
                            }
                            let before = ed
                                .doc
                                .block(block.index - 1)
                                .expect("the item's last block");
                            ed.move_selection(Selection::caret(before.range.end));
                            let tree = ed.tree();
                            ed.join_forward(&tree, &before)
                        },
                        Option::is_some,
                    );
                    if !matches!(joined, Ok(Some(_))) {
                        self.move_selection(Selection::caret(block.range.start + 1));
                    }
                    joined
                }
                Kind::Container {
                    level,
                    table: false,
                    isolating: false,
                } => {
                    let mut moved = block.block.clone();
                    moved.parents = tree.block(child.start).parents[..=level].to_vec();
                    if !self.apply_plan(vec![(block.index, moved)])? {
                        return Ok(None);
                    }
                    self.move_selection(Selection::caret(block.range.start + 1));
                    Ok(Some(CommandStep::scroll()))
                }
                _ => Ok(None),
            };
        }
        if blocks::backspace_at_start(self.doc.schema(), &block.block) != BackspaceAtStart::Lift {
            return Ok(None);
        }
        let Some(step) = self.lift_list_item(tree, block.index)? else {
            return Ok(None);
        };
        self.move_selection(Selection::caret(block.range.start + 1));
        Ok(Some(step))
    }

    pub(crate) fn lift_list_item(
        &mut self,
        tree: &Tree,
        index: usize,
    ) -> Result<Option<CommandStep>> {
        let block = tree.block(index).clone();
        let next = blocks::lifted(self.doc.schema(), &block);
        if next == block || !self.retype_block(index, next)? {
            return Ok(None);
        }
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn lift_list_items(&mut self) -> Result<Option<CommandStep>> {
        let Some(items) = self.list_items_to_lift() else {
            return Ok(None);
        };
        let lifted = self.grouped(|ed| ed.lift_items(&items))?;
        if lifted == 0 {
            return Ok(Some(CommandStep::Rejected(
                crate::engine::config::Rejection::NothingToLift,
            )));
        }
        Ok(Some(CommandStep::done()))
    }

    pub(crate) fn list_items_to_lift(&self) -> Option<Vec<usize>> {
        if self.cell_selection().is_some() {
            return None;
        }
        let (from, to) = match self.node_selection_blocks() {
            Some(run) => (run.start, run.end - 1),
            _ => {
                let range = self.selection.range();
                (
                    self.caret_block(range.start).index,
                    self.caret_block(range.end).index,
                )
            }
        };
        let tree = self.tree();
        let (fa, ta) = (tree.ancestors(from), tree.ancestors(to));
        let depth = (0..fa.len() - 1)
            .rev()
            .find(|&d| matches!(fa[d].kind, Kind::List { .. }) && ta.get(d) == Some(&fa[d]))?;
        let mut items = Vec::new();
        let mut j = fa[depth + 1].start;
        while j < ta[depth + 1].end {
            let item = tree.child_at(depth, j);
            items.push(item.start);
            j = item.end;
        }
        Some(items)
    }

    pub(crate) fn hoist_branching_nested_list(
        &mut self,
        tree: &Tree,
    ) -> Result<Option<CommandStep>> {
        if !self.selection.is_collapsed() || self.selection.node_pos().is_some() {
            return Ok(None);
        }
        let caret = self.selection.head();
        let block = self.caret_block(caret);
        if tree.is_atom(block.index) || caret != block.range.end {
            return Ok(None);
        }
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        let Some(item_depth) = ancestors[..depth]
            .iter()
            .rposition(|n| matches!(n.kind, Kind::Item { .. }))
        else {
            return Ok(None);
        };
        let item = &ancestors[item_depth];
        let child = &ancestors[item_depth + 1];
        if child.end >= item.end {
            return Ok(None);
        }
        let next = tree.child_at(item_depth, child.end);
        if !matches!(next.kind, Kind::List { .. }) {
            return Ok(None);
        }
        let items = |list: &Node, list_depth: usize| {
            let mut out = Vec::new();
            let mut j = list.start;
            while j < list.end {
                let item = tree.child_at(list_depth, j);
                j = item.end;
                out.push(item);
            }
            out
        };
        if !items(&next, item_depth + 1)
            .iter()
            .any(|i| i.end - i.start > 1)
        {
            return Ok(None);
        }
        let parent = &ancestors[depth - 1];
        if block.index + 1 >= parent.end {
            return Ok(None);
        }
        let after = tree.child_at(depth - 1, block.index + 1);
        if !matches!(after.kind, Kind::List { .. }) {
            return Ok(None);
        }
        let hoisted = items(&after, depth);
        if hoisted.is_empty() || after.end != item.end {
            return Ok(None);
        }
        let owner = tree.block(item.start);
        let plan = hoisted
            .iter()
            .map(|i| {
                let mut moved = tree.block(i.start).clone();
                moved.parents = owner.parents.clone();
                moved.type_name = owner.type_name.clone();
                (i.start, moved)
            })
            .collect();
        if !self.apply_plan(plan)? {
            return Ok(None);
        }
        self.move_selection(Selection::caret(caret));
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn list_keymap_delete(&mut self, tree: &Tree) -> Result<ListDelete> {
        if self.selection.node_pos().is_some() || self.cell_selection().is_some() {
            return Ok(ListDelete::Declined);
        }
        let (from, to, anchor) = (
            self.selection.from(),
            self.selection.to(),
            self.selection.anchor(),
        );
        let empty = from == to;
        let from_block = self.caret_block(from);
        if tree.is_atom(from_block.index) {
            return Ok(ListDelete::Declined);
        }
        let ancestors = tree.ancestors(from_block.index);
        let depth = ancestors.len() - 1;
        let Some(item_depth) = ancestors[..depth]
            .iter()
            .rposition(|n| matches!(n.kind, Kind::Item { .. }))
        else {
            return Ok(ListDelete::Declined);
        };
        let item = ancestors[item_depth].clone();
        let at_end = tree
            .step(self.pm_pos(anchor), true)
            .is_some_and(|p| match p {
                PmPos::Between { path, next } => path.last() == Some(&item) && next == item.end,
                PmPos::Text { .. } => false,
            });
        if !at_end || (!empty && !self.items_cover(tree, from, to)) {
            return Ok(ListDelete::Declined);
        }
        if !empty && self.caret_block(to).index == from_block.index {
            return Ok(ListDelete::Declined);
        }
        let levels = (depth - item_depth) as isize;
        let next_depth = tree
            .walk(self.pm_pos(from), 4 - levels)
            .and_then(|p| {
                tree.path_of(&p)
                    .iter()
                    .rposition(|n| matches!(n.kind, Kind::Item { .. }))
            })
            .unwrap_or(0);
        if next_depth != 0 && next_depth > item_depth {
            return self.delete_into_deeper_list(tree, from);
        }
        if next_depth != 0 && next_depth < item_depth {
            return self.grouped(|ed| {
                let forward = ed.join_forward_here()?;
                let backward = ed.join_backward_here()?;
                Ok(match (forward, backward) {
                    (Some(_), Some(step)) => ListDelete::Claimed(Box::new(step)),
                    (None, None) => ListDelete::Declined,
                    _ => ListDelete::Changed,
                })
            });
        }
        Ok(match self.join_item_forward(tree, from_block.index)? {
            true => ListDelete::Claimed(Box::new(CommandStep::scroll())),
            false => ListDelete::Declined,
        })
    }

    fn delete_into_deeper_list(&mut self, tree: &Tree, from: usize) -> Result<ListDelete> {
        let Some(PmPos::Text { block, offset }) = tree.walk(self.pm_pos(from), 4) else {
            return Ok(ListDelete::Declined);
        };
        self.grouped(|ed| {
            let info = ed.doc.block(block).expect("the focused block");
            ed.move_selection(Selection::caret(info.range.start + 1 + offset));
            let tree = ed.tree();
            let ancestors = tree.ancestors(block);
            let range = NodeRange::leaf(ancestors);
            let lifted = match tree.lift_target(&range) {
                Some(target) => ed.apply_plan(tree.lift_plan(&range, target))?,
                None => false,
            };
            let joined = ed.join_backward_here()?;
            Ok(match joined {
                Some(step) if lifted => ListDelete::Claimed(Box::new(step)),
                _ => ListDelete::Changed,
            })
        })
    }

    fn join_forward_here(&mut self) -> Result<Option<CommandStep>> {
        if !self.selection.is_collapsed() || self.selection.node_pos().is_some() {
            return Ok(None);
        }
        let block = self.caret_block(self.selection.head());
        if self.selection.head() != block.range.end {
            return Ok(None);
        }
        let tree = self.tree();
        if tree.is_atom(block.index) {
            return Ok(None);
        }
        self.join_forward(&tree, &block)
    }

    fn join_backward_here(&mut self) -> Result<Option<CommandStep>> {
        if !self.selection.is_collapsed() || self.selection.node_pos().is_some() {
            return Ok(None);
        }
        let block = self.caret_block(self.selection.head());
        if self.selection.head() != block.range.start + 1 {
            return Ok(None);
        }
        let tree = self.tree();
        if tree.is_atom(block.index) {
            return Ok(None);
        }
        self.join_backward(&tree, &block)
    }

    fn join_item_forward(&mut self, tree: &Tree, block: usize) -> Result<bool> {
        let Some((_, before, after)) = tree.join_point(block, true) else {
            return Ok(false);
        };
        let marker = tree.info(after.start).range.start;
        let text_join = matches!(before.kind, Kind::Item { .. });
        let (anchor, head) = (self.selection.anchor(), self.selection.head());
        if !self.join_nodes(tree, &before, &after, 2)? {
            return Ok(false);
        }
        let map = |pos: usize| {
            if text_join && pos > marker {
                pos - 1
            } else {
                pos
            }
        };
        self.move_selection(Selection::new(map(anchor), map(head)));
        Ok(true)
    }

    fn items_cover(&self, tree: &Tree, from: usize, to: usize) -> bool {
        let items = |pos: &PmPos| {
            tree.path_of(pos)
                .iter()
                .filter(|n| matches!(n.kind, Kind::Item { .. }))
                .count()
        };
        let end = self.pm_pos(to);
        let mut pos = self.pm_pos(from);
        let (mut size, mut covered) = (0usize, 0usize);
        while pos != end {
            if let PmPos::Text { block, offset } = pos {
                let stop = match end {
                    PmPos::Text {
                        block: b,
                        offset: o,
                    } if b == block => o,
                    _ => tree.info(block).text_range().len(),
                };
                if stop > offset {
                    let n = stop - offset;
                    size += n;
                    covered += n * items(&pos);
                    pos = PmPos::Text {
                        block,
                        offset: stop,
                    };
                    continue;
                }
            }
            let Some(next) = tree.step(pos.clone(), true) else {
                break;
            };
            covered += items(&pos).max(items(&next));
            size += 1;
            pos = next;
        }
        covered >= size
    }

    pub(crate) fn list_keymap_tab_plan(&self) -> Option<(usize, Block, usize)> {
        if !self.selection.is_collapsed() || self.selection.node_pos().is_some() {
            return None;
        }
        let caret = self.selection.head();
        let block = self.caret_block(caret);
        let tree = self.tree();
        if caret != block.range.start + 1 || tree.is_atom(block.index) {
            return None;
        }
        let ancestors = tree.ancestors(block.index);
        if ancestors
            .iter()
            .any(|n| matches!(n.kind, Kind::Item { .. }))
        {
            return None;
        }
        let depth = ancestors.len() - 1;
        let own = &ancestors[depth];
        if own.start == ancestors[depth - 1].start {
            return None;
        }
        let list = tree.child_at(depth - 1, own.start - 1);
        if !matches!(list.kind, Kind::List { .. }) {
            return None;
        }
        let last = tree.child_at(depth, list.end - 1);
        let owner = tree.block(last.start);
        let mut moved = block.block.clone();
        moved.parents = owner.parents.clone();
        moved.parents.push(owner.type_name.clone());
        Some((block.index, moved, block.range.start + 1))
    }
}
