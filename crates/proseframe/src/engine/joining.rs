//! # Attribution
//!
//! A port of `joinBackward`, `joinForward`, `deleteBarrier`,
//! `joinMaybeClear`, `selectNodeBackward`, `selectNodeForward`, `lift`
//! and `liftEmptyBlock` from prosemirror-commands' `src/commands.ts`
//! (MIT, Copyright (C) 2015-2017 by Marijn Haverbeke <marijn@haverbeke.berlin>
//! and others), and of the handlers TipTap puts in front of them
//! (MIT, Copyright (c) 2025, Tiptap GmbH): the Backspace of the list
//! keymap (`extension-list/src/keymap/listHelpers/handleBackspace.ts`),
//! of the code block (`extension-code-block/src/code-block.ts`) and of
//! the blockquote (`extension-blockquote/src/handleBackspace.ts`), the
//! core keymap's chains (`core/src/extensions/keymap.ts`), and
//! `clearNodes`, `toggleWrap` and `lift` (`core/src/commands/`). Each
//! function names what it came from. The tree those commands walk is
//! read off the flat document by [`crate::engine::tree`].
use crate::model::{Block, PositionedBlock, Result};

use crate::engine::blocks;
use crate::engine::command::CommandStep;
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;
use crate::engine::tree::{Kind, Node, NodeRange, Tree};

#[cfg(test)]
thread_local! {
    pub(crate) static TREES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Editor {
    pub(crate) fn tree(&self) -> Tree {
        #[cfg(test)]
        TREES_READ.with(|count| count.set(count.get() + 1));
        Tree::new(self.doc.schema().clone(), self.doc.blocks().collect())
    }

    pub(crate) fn backspace_at_block_start(
        &mut self,
        block: &PositionedBlock,
    ) -> Result<CommandStep> {
        type Handler = fn(&mut Editor, &Tree, &PositionedBlock) -> Result<Option<CommandStep>>;
        let chain: [Handler; 6] = [
            Editor::list_keymap_backspace,
            Editor::code_block_backspace,
            Editor::blockquote_backspace,
            Editor::clear_first_textblock,
            Editor::join_backward,
            Editor::select_node_backward,
        ];
        let tree = self.tree();
        for handler in chain {
            if let Some(step) = handler(self, &tree, block)? {
                return Ok(step);
            }
        }
        Ok(CommandStep::done())
    }

    fn code_block_backspace(
        &mut self,
        _: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        if !blocks::is_code_like(self.doc.schema(), &block.block) {
            return Ok(None);
        }
        let at_start = block.index == 0 && block.block.parents.is_empty();
        if !at_start && !block.text_range().is_empty() {
            return Ok(None);
        }
        self.clear_nodes(block.index)?;
        Ok(Some(CommandStep::scroll()))
    }

    fn blockquote_backspace(
        &mut self,
        tree: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        let (own, parent) = (&ancestors[depth], &ancestors[depth - 1]);
        if own.start == parent.start {
            return Ok(None);
        }
        let is_quote = |node: &Node| {
            matches!(
                node.kind,
                Kind::Container {
                    table: false,
                    isolating: false,
                    ..
                }
            ) && tree.instance_name(node).is_none()
        };
        if is_quote(parent) {
            let range = NodeRange::leaf(ancestors);
            let Some(target) = tree.lift_target(&range) else {
                return Ok(None);
            };
            if !self.apply_plan(tree.lift_plan(&range, target))? {
                return Ok(None);
            }
            return Ok(Some(CommandStep::scroll()));
        }
        let before = tree.child_at(depth - 1, own.start - 1);
        if !is_quote(&before) || tree.child_at(depth, before.end - 1).kind != Kind::Textblock {
            return Ok(None);
        }
        if !self.join_at(block.range.start)? {
            return Ok(None);
        }
        let merged = self
            .doc
            .block(block.index - 1)
            .expect("the block joined into");
        self.move_selection(Selection::caret(merged.range.end));
        Ok(Some(CommandStep::scroll()))
    }

    fn clear_first_textblock(
        &mut self,
        tree: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        if !block.text_range().is_empty() {
            return Ok(None);
        }
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        if ancestors[depth].kind != Kind::Textblock || tree.is_paragraph(&ancestors[depth]) {
            return Ok(None);
        }
        let parent = &ancestors[depth - 1];
        let at_start = if parent.isolating() && parent.end - parent.start == 1 {
            true
        } else {
            self.at_start().from() == block.range.start + 1
        };
        if !at_start {
            return Ok(None);
        }
        self.clear_nodes(block.index)?;
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn join_backward(
        &mut self,
        tree: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        let Some(cut) = tree.find_cut_before(&ancestors) else {
            let range = NodeRange::leaf(ancestors);
            let Some(target) = tree.lift_target(&range) else {
                return Ok(None);
            };
            if !self.apply_plan(tree.lift_plan(&range, target))? {
                return Ok(None);
            }
            return Ok(Some(CommandStep::scroll()));
        };
        let after = ancestors[cut + 1].clone();
        let before = tree.child_at(cut, after.start - 1);
        if let Some(step) = self.delete_barrier(tree, &ancestors, cut, &before, &after, false)? {
            return Ok(Some(step));
        }
        if block.text_range().is_empty() && self.subtree_stays_owned_without(block.index) {
            self.doc.delete_block(block.index)?;
            let sel = if tree.textblock_at(&before, false, false) {
                self.find_from(block.index, false, false)
            } else {
                None
            };
            match sel {
                Some(sel) => self.move_selection(sel),
                None => {
                    let step = self.select_tree_node(&before);
                    return Ok(Some(step));
                }
            }
            return Ok(Some(CommandStep::scroll()));
        }
        if before.kind == Kind::Atom && cut + 1 == depth {
            self.delete_block_keeping_its_cell(before.start)?;
            self.move_selection(Selection::caret(block.range.start));
            return Ok(Some(CommandStep::scroll()));
        }
        Ok(None)
    }

    fn select_node_backward(
        &mut self,
        tree: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        let ancestors = tree.ancestors(block.index);
        let Some(cut) = tree.find_cut_before(&ancestors) else {
            return Ok(None);
        };
        let before = tree.child_at(cut, ancestors[cut + 1].start - 1);
        Ok(Some(self.select_tree_node(&before)))
    }

    pub(crate) fn delete_at_block_end(&mut self, block: &PositionedBlock) -> Result<CommandStep> {
        let tree = self.tree();
        if let Some(step) = self.join_forward(&tree, block)? {
            return Ok(step);
        }
        let ancestors = tree.ancestors(block.index);
        if let Some(cut) = tree.find_cut_after(&ancestors) {
            let after = tree.child_at(cut, ancestors[cut + 1].end);
            return Ok(self.select_tree_node(&after));
        }
        Ok(CommandStep::done())
    }

    pub(crate) fn join_forward(
        &mut self,
        tree: &Tree,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        let Some(cut) = tree.find_cut_after(&ancestors) else {
            return Ok(None);
        };
        let before = ancestors[cut + 1].clone();
        let after = tree.child_at(cut, before.end);
        if let Some(step) = self.delete_barrier(tree, &ancestors, cut, &before, &after, true)? {
            return Ok(Some(step));
        }
        let own = &ancestors[depth];
        if block.text_range().is_empty()
            && tree.can_lose(&ancestors[depth - 1], own)
            && self.subtree_stays_owned_without(block.index)
        {
            self.doc.delete_block(block.index)?;
            if tree.textblock_at(&after, true, false) {
                let sel = self.near_boundary(block.index, true);
                self.move_selection(sel);
                return Ok(Some(CommandStep::scroll()));
            }
            let after = Node {
                kind: after.kind.clone(),
                start: after.start - 1,
                end: after.end - 1,
            };
            let step = self.select_tree_node(&after);
            return Ok(Some(step));
        }
        if after.kind == Kind::Atom && cut + 1 == depth {
            self.doc.delete_block(after.start)?;
            self.move_selection(Selection::caret(block.range.end));
            return Ok(Some(CommandStep::scroll()));
        }
        Ok(None)
    }

    fn delete_barrier(
        &mut self,
        tree: &Tree,
        ancestors: &[Node],
        cut: usize,
        before: &Node,
        after: &Node,
        forward: bool,
    ) -> Result<Option<CommandStep>> {
        let isolated = before.isolating() || after.isolating();
        let parent = &ancestors[cut];
        if !isolated
            && let Some(step) = self.join_maybe_clear(tree, parent, before, after, forward)?
        {
            return Ok(Some(step));
        }
        let can_del_after = !isolated && tree.can_lose(parent, after);
        if can_del_after
            && let Some(plan) = self.wrap_into(tree, before, after)
            && self.apply_plan(plan)?
        {
            return Ok(Some(CommandStep::scroll()));
        }
        if !(after.isolating() || (forward && isolated)) {
            let range = NodeRange::leaf(tree.ancestors(after.start));
            if let Some(target) = tree.lift_target(&range)
                && target >= cut
                && self.apply_plan(tree.lift_plan(&range, target))?
            {
                return Ok(Some(CommandStep::scroll()));
            }
        }
        if can_del_after
            && tree.textblock_at(after, true, true)
            && tree.textblock_at(before, false, false)
        {
            let marker = tree.info(after.start).range.start;
            if self.join_at(marker)? {
                let caret = if forward {
                    self.selection.head()
                } else {
                    marker
                };
                self.move_selection(Selection::caret(caret));
                return Ok(Some(CommandStep::scroll()));
            }
        }
        Ok(None)
    }

    fn join_maybe_clear(
        &mut self,
        tree: &Tree,
        parent: &Node,
        before: &Node,
        after: &Node,
        forward: bool,
    ) -> Result<Option<CommandStep>> {
        let p = self.selection.head();
        match (&before.kind, &after.kind) {
            (Kind::Textblock, Kind::Textblock) => {
                let empty_before = tree.info(before.start).text_range().is_empty();
                if empty_before
                    && tree.can_lose(parent, before)
                    && !tree.is_item_block(before.start)
                {
                    let (empty, keep) = (tree.info(before.start), tree.info(after.start));
                    self.remove_empty_block(empty, keep)?;
                    let caret = if forward { p } else { p - 1 };
                    self.move_selection(Selection::caret(caret));
                    return Ok(Some(CommandStep::scroll()));
                }
                if !tree.can_lose(parent, after) {
                    return Ok(None);
                }
                let marker = tree.info(after.start).range.start;
                if !self.join_at(marker)? {
                    return Ok(None);
                }
                let caret = if forward { p } else { marker };
                self.move_selection(Selection::caret(caret));
                Ok(Some(CommandStep::scroll()))
            }
            (Kind::Item { .. }, Kind::Item { .. })
            | (Kind::List { .. }, Kind::List { .. })
            | (Kind::Container { .. }, Kind::Container { .. }) => {
                if !tree.joinable(before, after) || !self.join_nodes(tree, before, after, 1)? {
                    return Ok(None);
                }
                self.move_selection(Selection::caret(p));
                Ok(Some(CommandStep::scroll()))
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn join_nodes(
        &mut self,
        tree: &Tree,
        before: &Node,
        after: &Node,
        depth: usize,
    ) -> Result<bool> {
        match (&before.kind, &after.kind) {
            (Kind::Item { .. }, Kind::Item { .. }) => {
                if depth >= 2 {
                    let d = tree
                        .ancestors(before.start)
                        .iter()
                        .position(|n| n == before)
                        .expect("the item is on its own path");
                    if tree.child_at(d, before.end - 1).kind != Kind::Textblock {
                        return Ok(false);
                    }
                    return self.join_at(tree.info(after.start).range.start);
                }
                let item = tree.block(after.start);
                let mut inside = item.parents.clone();
                inside.push(item.type_name.clone());
                let paragraph = blocks::default_block(self.doc.schema()).with_parents(inside);
                self.apply_plan(vec![(after.start, paragraph)])
            }
            (Kind::List { level }, Kind::List { .. }) => {
                let kind = tree.block(before.start).type_name.clone();
                let plan: Vec<(usize, Block)> = (after.start..after.end)
                    .filter(|&j| tree.block(j).parents.len() == *level && tree.is_item_block(j))
                    .map(|j| {
                        let mut item = tree.block(j).clone();
                        item.type_name = kind.clone();
                        (j, item)
                    })
                    .collect();
                if depth < 2 {
                    return self.apply_plan(plan);
                }
                self.grouped_if(
                    |ed| {
                        if !ed.apply_plan(plan)? {
                            return Ok(false);
                        }
                        let tree = ed.tree();
                        let path = tree.ancestors(after.start);
                        let Some(d) = path
                            .iter()
                            .position(|n| matches!(n.kind, Kind::Item { level: l } if l == *level))
                        else {
                            return Ok(false);
                        };
                        let second = path[d].clone();
                        let first = tree.child_at(d - 1, second.start - 1);
                        ed.join_nodes(&tree, &first, &second, 1)
                    },
                    |joined| *joined,
                )
            }
            (Kind::Container { .. }, Kind::Container { .. }) if tree.joinable(before, after) => {
                let (Some(first), Some(second)) =
                    (tree.container_entry(before), tree.container_entry(after))
                else {
                    return Ok(false);
                };
                let (first, second) = (first.to_owned(), second.to_owned());
                self.grouped(|ed| {
                    ed.doc
                        .rename_container_run(after.start..after.end, &second, &first, false)
                })?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn wrap_into(&self, tree: &Tree, before: &Node, after: &Node) -> Option<Vec<(usize, Block)>> {
        match before.kind {
            Kind::Container {
                level,
                table: false,
                ..
            } => {
                let name = tree.block(before.start).parents[level].clone();
                Some(
                    (after.start..after.end)
                        .map(|j| {
                            let mut moved = tree.block(j).clone();
                            moved.parents.insert(level, name.clone());
                            (j, moved)
                        })
                        .collect(),
                )
            }
            Kind::List { .. } if tree.is_paragraph(after) && !tree.is_item_block(after.start) => {
                let mut item = tree.block(after.start).clone();
                item.type_name = tree.block(before.start).type_name.clone();
                item.attrs
                    .retain(|key, _| crate::model::tables::is_cell_attr(key));
                Some(vec![(after.start, item)])
            }
            _ => None,
        }
    }

    pub(crate) fn select_tree_node(&mut self, node: &Node) -> CommandStep {
        let Some(first) = self.doc.block(node.start) else {
            return CommandStep::done();
        };
        if node.kind == Kind::Atom {
            self.move_selection(Selection::node(first.range.start));
            return CommandStep::scroll();
        }
        if let Kind::Container { level, .. } = node.kind
            && let Some(container) = self.selectable_container(first.range.start, level)
            && container.blocks == (node.start..node.end)
        {
            self.move_selection(Selection::container(&container));
            return CommandStep::scroll();
        }
        if matches!(node.kind, Kind::Container { table: true, .. })
            && let Some(step) = self.select_the_table_of(node.start)
        {
            return step;
        }
        let last = self.doc.block(node.end - 1).expect("the node's last block");
        self.move_selection(Selection::new(first.range.start, last.range.end));
        CommandStep::scroll()
    }

    pub(crate) fn apply_plan(&mut self, plan: Vec<(usize, Block)>) -> Result<bool> {
        self.grouped_if(
            |ed| {
                for (index, wanted) in plan {
                    let Some(info) = ed.doc.block(index) else {
                        continue;
                    };
                    let wanted = blocks::keep_cell(ed.doc.schema(), &info.block, wanted);
                    if wanted == info.block {
                        continue;
                    }
                    if !ed.retype_block(index, wanted)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            },
            |applied| *applied,
        )
    }

    pub(crate) fn clear_nodes(&mut self, index: usize) -> Result<()> {
        self.grouped(|ed| {
            let depth = ed.tree().ancestors(index).len() - 1;
            let mut shifted = 0;
            for old in 1..=depth {
                let d = old - shifted;
                let tree = ed.tree();
                let node = tree.ancestors(index)[d].clone();
                if node.kind == Kind::Textblock && !tree.is_item_block(index) {
                    let info = ed.doc.block(index).expect("the caret's block");
                    let plain = blocks::default_block(ed.doc.schema())
                        .with_parents(info.block.parents.clone());
                    if plain != info.block {
                        ed.retype_block(index, plain)?;
                    }
                }
                let tree = ed.tree();
                let range = NodeRange {
                    depth: d - 1,
                    from: tree.ancestors(node.start),
                    to: tree.ancestors(node.end - 1),
                };
                if let Some(target) = tree.lift_target(&range)
                    && ed.apply_plan(tree.lift_plan(&range, target))?
                {
                    shifted += (d - 1) - target;
                }
            }
            Ok(())
        })
    }

    pub(crate) fn lift_empty_block(
        &mut self,
        block: &PositionedBlock,
    ) -> Result<Option<CommandStep>> {
        let tree = self.tree();
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        if ancestors[depth].kind != Kind::Textblock {
            return Ok(None);
        }
        let parent = &ancestors[depth - 1];
        if !matches!(parent.kind, Kind::Container { table: false, .. }) {
            return Ok(None);
        }
        if parent.isolating() {
            return Ok(None);
        }
        if block.index + 1 < parent.end && block.index > parent.start {
            if let Some(entry) = tree.container_entry(parent)
                && let Some((name, _)) = self.doc.schema().container_instance(entry)
            {
                let fresh = crate::model::ContainerId::new(name).entry();
                let entry = entry.to_owned();
                self.grouped(|ed| {
                    ed.doc
                        .rename_container_run(block.index..parent.end, &entry, &fresh, true)
                })?;
            }
            return Ok(Some(CommandStep::done()));
        }
        let range = NodeRange::leaf(ancestors);
        let Some(target) = tree.lift_target(&range) else {
            return Ok(None);
        };
        if !self.apply_plan(tree.lift_plan(&range, target))? {
            return Ok(None);
        }
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn toggle_wrap(&mut self, wanted: Block) -> Result<CommandStep> {
        let wrapper = wanted
            .parents
            .last()
            .expect("a wrap names its wrapper")
            .clone();
        let (from, to) = self.selected_block_span();
        let active = self.wrap_active_over((from, to), &wrapper);
        if active {
            let tree = self.tree();
            let range = self.selected_block_range(&tree);
            let Some(target) = tree.lift_target(&range) else {
                return Ok(CommandStep::Rejected(Rejection::NothingToLift));
            };
            if !self.apply_plan(tree.lift_plan(&range, target))? {
                return Ok(CommandStep::Rejected(Rejection::NothingToLift));
            }
            return Ok(CommandStep::done());
        }
        if !self.wrap_fits_selection() {
            return Ok(CommandStep::Rejected(Rejection::CannotWrap));
        }
        let indices: Vec<usize> = (from..=to).collect();
        let around = self.selected_container().map(|c| c.level);
        self.grouped(|ed| {
            ed.retype_each(&indices, false, |ed, info| {
                Some(match around {
                    Some(level) => {
                        let mut next = info.block.clone();
                        next.parents
                            .splice(level..level, wanted.parents.iter().cloned());
                        next
                    }
                    None => blocks::toggled_on(ed.document().schema(), &info.block, &wanted),
                })
            })?;
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn wrap_fits_selection(&self) -> bool {
        if !self.selection.is_collapsed() && self.selection.from() == 0 {
            return true;
        }
        let tree = self.tree();
        let range = self.selected_block_range(&tree);
        let parent = &range.from[range.depth];
        let first = &range.from[range.depth + 1];
        match parent.kind {
            Kind::Doc | Kind::Container { table: false, .. } | Kind::Cell { .. } => true,
            Kind::Item { .. } => first.start > parent.start,
            Kind::Container { table: true, .. }
            | Kind::List { .. }
            | Kind::Textblock
            | Kind::Atom => false,
        }
    }

    fn selected_block_span(&self) -> (usize, usize) {
        self.block_span_of(self.selection.range())
    }
}
