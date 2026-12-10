//! # Attribution
//!
//! [`Editor::wrap_in_container`] is `wrapIn` from prosemirror-commands'
//! `src/commands.ts`, with `findWrapping` from prosemirror-transform's
//! `src/structure.ts` read on the flat model (MIT, Copyright (C)
//! 2015-2017 by Marijn Haverbeke <marijn@haverbeke.berlin> and others).
//! The rule that the part of an instance a command cut off gets a fresh
//! id is TipTap's `UniqueID` extension's `appendTransaction` (MIT,
//! Copyright (c) 2025, Tiptap GmbH): a node the transaction made whose id
//! another node already has gets a new one.

use std::collections::BTreeMap;

use crate::model::{AttrValue, Block, ContainerId, ContainerRef, Range, Result, TableId};

use crate::engine::blocks;
use crate::engine::command::{CommandEffects, CommandStep};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;
use crate::engine::tree::{Kind, Node, NodeRange, Tree};

impl Editor {
    pub(crate) fn wrap_in_container(
        &mut self,
        name: &str,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<CommandStep> {
        if let Err(error) = self
            .doc
            .schema()
            .validate_container_attrs(name, attrs, true)
        {
            return Ok(CommandStep::Rejected(Rejection::ContainerSchema(error)));
        }
        if !self.config.allows_block_name(name) {
            return Ok(CommandStep::Rejected(Rejection::CannotWrap));
        }
        let tree = self.tree();
        let range = self.selected_block_range(&tree);
        let parent = &range.from[range.depth];
        let first = &range.from[range.depth + 1];
        let level = match parent.kind {
            Kind::Doc => 0,
            Kind::Container {
                table: false,
                level,
                ..
            }
            | Kind::Cell { level } => level + 1,
            Kind::Item { level } if first.start > parent.start => level + 1,
            _ => return Ok(CommandStep::Rejected(Rejection::CannotWrap)),
        };
        let container = ContainerId::new(name);
        self.grouped(|ed| {
            ed.doc
                .wrap_in_container(range.blocks(), level, &container, attrs)
        })?;
        Ok(CommandStep::Done(CommandEffects {
            container: Some(container),
            ..CommandEffects::scroll()
        }))
    }

    pub(crate) fn set_container_attrs(
        &mut self,
        container: &ContainerId,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<CommandStep> {
        if self.doc.container_blocks(container).is_empty() {
            return Ok(CommandStep::Rejected(Rejection::UnknownContainer(
                container.clone(),
            )));
        }
        if let Err(error) =
            self.doc
                .schema()
                .validate_container_attrs(container.name(), attrs, false)
        {
            return Ok(CommandStep::Rejected(Rejection::ContainerSchema(error)));
        }
        match self.doc.set_container_attrs(container, attrs) {
            Ok(()) => Ok(CommandStep::done()),
            Err(crate::model::ModelError::UnknownField(_)) => {
                Ok(CommandStep::Rejected(Rejection::UnknownField(
                    attrs
                        .keys()
                        .map(|key| crate::model::AttrRef::container(container, key))
                        .find(|attr| !self.doc.has_text_attr(attr))
                        .unwrap_or_else(|| crate::model::AttrRef::container(container, "")),
                )))
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn edit_text_attr(
        &mut self,
        attr: &crate::model::AttrRef,
        splices: &[crate::model::Splice],
    ) -> Result<CommandStep> {
        match self.doc.edit_text_attr(attr, splices) {
            Ok(()) => Ok(CommandStep::Done(CommandEffects::default())),
            Err(crate::model::ModelError::UnknownField(_)) => {
                Ok(CommandStep::Rejected(Rejection::UnknownField(attr.clone())))
            }
            Err(crate::model::ModelError::Schema(error)) => {
                Ok(CommandStep::Rejected(Rejection::ContainerSchema(error)))
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn instance_runs_before(&self) -> Option<BTreeMap<String, usize>> {
        self.doc
            .schema()
            .has_instanced_containers()
            .then(|| self.doc.instance_runs())
    }

    pub(crate) fn separate_cut_runs(&mut self, before: &BTreeMap<String, usize>) -> Result<()> {
        let after = self.doc.instance_runs();
        for (entry, runs) in after {
            if runs < 2 || before.get(&entry).is_some_and(|&was| was > 1) {
                continue;
            }
            let Some((name, _)) = self.doc.schema().container_instance(&entry) else {
                continue;
            };
            let name = name.to_owned();
            for run in self.doc.runs_of(&entry).into_iter().skip(1) {
                let fresh = ContainerId::new(name.clone()).entry();
                self.doc.rename_container_run(run, &entry, &fresh, true)?;
            }
        }
        Ok(())
    }
}

impl Editor {
    pub(crate) fn selected_container(&self) -> Option<ContainerRef> {
        self.container_selected_by(&self.selection)
    }

    pub(crate) fn container_selected_by(&self, selection: &Selection) -> Option<ContainerRef> {
        let Selection::Node {
            pos,
            level: Some(level),
            ..
        } = *selection
        else {
            return None;
        };
        self.selectable_container(pos, level)
    }

    pub(crate) fn held_container(&self) -> Option<(usize, usize, String)> {
        let container = self.selected_container()?;
        Some((container.range.start, container.level, container.entry))
    }

    pub(crate) fn follow_held_container(&mut self, (pos, level, entry): (usize, usize, String)) {
        let Selection::Node {
            pos: now,
            level: Some(now_level),
            ..
        } = self.selection
        else {
            return;
        };
        if now != pos || now_level != level || pos >= self.doc.len() || !self.doc.is_block(pos) {
            return;
        }
        let block = self.doc.block_at(pos).block;
        if block.parents.get(level) == Some(&entry) {
            return;
        }
        let moved = block
            .parents
            .iter()
            .enumerate()
            .filter(|(_, e)| **e == entry)
            .map(|(l, _)| l)
            .min_by_key(|l| l.abs_diff(level));
        if let Some(container) = moved.and_then(|l| self.selectable_container(pos, l)) {
            self.selection = Selection::container(&container);
        }
    }

    fn container_and_parent(&self, tree: &Tree, container: &ContainerRef) -> (Node, Node) {
        let path = tree.ancestors(container.blocks.start);
        let depth = container_depth(&path, container.level);
        (path[depth].clone(), path[depth - 1].clone())
    }

    pub(crate) fn selected_block_range(&self, tree: &Tree) -> NodeRange {
        if let Some(container) = self.selected_container() {
            let from = tree.ancestors(container.blocks.start);
            let depth = container_depth(&from, container.level);
            return NodeRange {
                depth: depth - 1,
                from,
                to: tree.ancestors(container.blocks.end - 1),
            };
        }
        let (from, to) = self.selected_blocks();
        tree.block_range(from, to)
    }

    fn default_beside(&self, container: &ContainerRef) -> Option<Block> {
        let first = self.doc.block(container.blocks.start)?;
        let schema = self.doc.schema();
        let outer = &first.block.parents[..container.level];
        let plain = blocks::default_block(schema).with_parents(outer.to_vec());
        let in_a_cell = outer
            .iter()
            .any(|entry| schema.parent_spec(entry).is_some_and(|spec| spec.table));
        Some(if in_a_cell {
            blocks::keep_cell(schema, &first.block, plain)
        } else {
            plain
        })
    }

    pub(crate) fn empty_selected_container(&mut self) -> Result<bool> {
        let Some(container) = self.selected_container() else {
            return Ok(false);
        };
        let Some(plain) = self.default_beside(&container) else {
            return Ok(false);
        };
        if !self.config.allows_block(&plain) {
            return Ok(false);
        }
        let start = container.range.start;
        self.grouped(|ed| {
            ed.empty_blocks(container.blocks.clone(), plain)?;
            ed.move_selection(Selection::caret(start + 1));
            Ok(true)
        })
    }

    pub(crate) fn empty_blocks(
        &mut self,
        blocks: std::ops::Range<usize>,
        plain: Block,
    ) -> Result<()> {
        let mut tables: Vec<TableId> = blocks
            .clone()
            .filter_map(|index| self.doc.block(index))
            .filter_map(|info| info.block.cell_table().map(TableId::from_string))
            .collect();
        tables.dedup();
        self.grouped(|ed| {
            let first = ed.doc.block(blocks.start).expect("the first block");
            let last = ed.doc.block(blocks.end - 1).expect("the last block");
            if blocks.len() > 1 {
                ed.delete_range(Range::new(first.range.end, last.range.end))?;
            }
            let text = ed
                .doc
                .block(blocks.start)
                .expect("the first block")
                .text_range();
            if !text.is_empty() {
                ed.doc.delete(text)?;
            }
            ed.doc.set_block_type(blocks.start, plain)?;
            for id in &tables {
                if ed.doc.table(id).is_some() {
                    ed.doc.fix_table(id)?;
                }
            }
            Ok(())
        })
    }

    pub(crate) fn delete_selected_container(&mut self) -> Result<Option<CommandStep>> {
        let Some(container) = self.selected_container() else {
            return Ok(None);
        };
        let tree = self.tree();
        let (node, parent) = self.container_and_parent(&tree, &container);
        if parent.start == node.start && parent.end == node.end {
            if self.empty_selected_container()? {
                return Ok(Some(CommandStep::scroll()));
            }
            return Ok(Some(CommandStep::done()));
        }
        self.delete_whole_blocks(node.start, node.end)?;
        let near = self.near_boundary(node.start, true);
        self.move_selection(near);
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn paragraph_near_selected_container(&mut self) -> Result<Option<CommandStep>> {
        let Some(container) = self.selected_container() else {
            return Ok(None);
        };
        let Some(paragraph) = self.default_beside(&container) else {
            return Ok(None);
        };
        if !self.config.allows_block(&paragraph) {
            return Ok(Some(CommandStep::Rejected(Rejection::BlockTypeNotAllowed(
                paragraph,
            ))));
        }
        let tree = self.tree();
        let (node, parent) = self.container_and_parent(&tree, &container);
        let before = node.start == parent.start && node.end < parent.end;
        let first = self.doc.block(node.start).expect("the first block");
        let last = self.doc.block(node.end - 1).expect("the last block");
        self.grouped(|ed| {
            if before {
                let opens = blocks::not_cell_start(first.block.clone());
                if opens != first.block {
                    ed.doc.set_block_type(node.start, opens)?;
                }
                ed.doc.open_block_at(first.range.start, paragraph.clone())?;
                ed.move_selection(Selection::caret(first.range.start + 1));
            } else {
                ed.doc
                    .split_block(last.range.end, blocks::not_cell_start(paragraph.clone()))?;
                ed.move_selection(Selection::caret(last.range.end + 1));
            }
            Ok(Some(CommandStep::scroll()))
        })
    }
}

fn container_depth(path: &[Node], level: usize) -> usize {
    path.iter()
        .position(|n| matches!(n.kind, Kind::Container { level: l, .. } if l == level))
        .expect("the container is on its blocks' path")
}
