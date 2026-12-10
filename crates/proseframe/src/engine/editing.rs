//! Text, structure, formatting, annotation and history commands.

use std::collections::BTreeSet;

use crate::model::{
    Annotation, Block, Enter, EnterOnEmpty, InstanceId, Mark, Payload, PositionedBlock, Range,
    Result,
};

use crate::model::builtin;

use crate::engine::blocks;
use crate::engine::command::{Command, CommandEffects, CommandStep, Granularity};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::list_keymap::ListDelete;
use crate::engine::segmentation;
use crate::engine::selection::Selection;
use crate::engine::tree::RangeDelete;

impl Editor {
    pub(crate) fn insert_text(&mut self, text: &str) -> Result<CommandStep> {
        if text.is_empty() {
            return Ok(CommandStep::done());
        }
        if let Selection::Gap { .. } = self.selection {
            let text = text.to_owned();
            return self.grouped(|ed| match ed.open_block_at_gap()? {
                Some(CommandStep::Rejected(r)) => Ok(CommandStep::Rejected(r)),
                Some(_) => ed.insert_text(&text),
                None => {
                    ed.settle_selection();
                    ed.insert_text(&text)
                }
            });
        }
        if self.selected_block_node() {
            let text = text.to_owned();
            return self.grouped(|ed| {
                if !ed.replace_selected_block_node()? {
                    return Ok(CommandStep::done());
                }
                ed.insert_text(&text)
            });
        }
        if let Some(cells) = self.cell_selection().cloned() {
            let text = text.to_owned();
            return self.grouped(|ed| {
                ed.clear_selected_cells()?;
                ed.caret_into_cell(&cells.table, &cells.head);
                ed.insert_text(&text)
            });
        }
        if !self.selection.is_collapsed()
            && (self.range_reaches_a_table(self.selection.range())
                || self.select_all_from_an_atom()
                || self.deletion_keeps_inline_tokens(self.selection.range())?)
        {
            let text = text.to_owned();
            return self.grouped(|ed| {
                let replaced = ed.doc.text_elements(ed.selection.range());
                ed.delete_selection_replacing()?;
                ed.doc.expect_replacement(ed.selection.head(), replaced);
                ed.insert_text(&text)
            });
        }
        let range = self.selected_range();
        let start = range.start;
        let n = text.chars().count();
        let inserted = Range::new(start, start + n);

        if self.config.input_rules && self.depth <= 1 && n == 1 && !self.drawn_stored {
            let typed = text.chars().next().expect("one char");
            if let Some(undoable) = self.apply_input_rules(typed, range)? {
                self.last_input_rule = Some(undoable);
                return Ok(CommandStep::scroll());
            }
        }

        let wanted = self.insertion_marks(range);
        let ws = trailing_whitespace(text);
        let may_unlink = ws > 0 && wanted.iter().any(|m| m.name == builtin::LINK);
        let store_agrees = self.stored_marks.is_none()
            && range.is_empty()
            && !may_unlink
            && self.store_settles_marks_at(start)
            && self.expansion_marks(start) == wanted;
        self.stored_marks = None;

        if store_agrees {
            self.doc.insert(start, text)?;
        } else {
            self.grouped(|ed| {
                if range.is_empty() {
                    ed.doc.insert(start, text)?;
                } else {
                    let touched = ed.blocks_touched(range);
                    let crosses_blocks = touched.len() > 1;
                    let joins = ed.instances_joined_by(&touched);
                    ed.doc.replace(range, text)?;
                    if crosses_blocks {
                        ed.doc.adopt_orphans(range.start)?;
                        ed.join_instances(&joins, touched[0].index)?;
                    }
                }
                ed.reconcile_marks(inserted, &wanted)?;
                ed.unlink_trailing_whitespace(inserted, ws)
            })?;
        }
        if ws > 0 {
            let index = self.caret_block(inserted.start).index;
            self.autolink_last_word(index, inserted.end)?;
        }
        self.move_selection(Selection::caret(inserted.end));
        Ok(CommandStep::scroll())
    }

    pub(crate) fn reconcile_marks(&mut self, range: Range, wanted: &BTreeSet<Mark>) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let actual = self.doc.marks_at(range.start);
        for mark in actual.difference(wanted) {
            self.doc.set_mark(range, mark, false)?;
        }
        for mark in wanted.difference(&actual) {
            self.doc.set_mark(range, mark, true)?;
        }
        Ok(())
    }

    fn unlink_trailing_whitespace(&mut self, inserted: Range, ws: usize) -> Result<()> {
        if ws == 0 {
            return Ok(());
        }
        let ws = Range::new(inserted.end - ws, inserted.end);
        let links: BTreeSet<Mark> = self
            .clipped_runs(ws)
            .iter()
            .flat_map(|(_, run)| run.formatting.iter().cloned())
            .filter(|mark| mark.name == builtin::LINK)
            .collect();
        if links.is_empty() {
            return Ok(());
        }
        if let Some(after) = self.marks_after(inserted.end)
            && links.iter().any(|mark| after.contains(mark))
        {
            return Ok(());
        }
        for mark in &links {
            self.doc.set_mark(ws, mark, false)?;
        }
        Ok(())
    }

    pub(crate) fn delete_backward(
        &mut self,
        granularity: Granularity,
        input_rule: Option<crate::engine::input_rules::InputRuleUndo>,
    ) -> Result<CommandStep> {
        if self.cell_selection().is_some() {
            return self.delete_cell_selection();
        }
        if self.reaches_across_drawn(false) {
            return Ok(CommandStep::Rejected(Rejection::DrawnText));
        }
        if let Selection::Gap { .. } = self.selection {
            return self.gap_select_node(false);
        }
        let sel = self.selection.clone();
        if let Some(rule) = input_rule
            && sel.is_collapsed()
            && rule.caret == sel.head()
            && self.doc.invert_last_transaction()?
        {
            let marks = self.marks_at_caret(rule.from);
            let end = rule.from + rule.text.chars().count();
            if rule.from < rule.to {
                self.doc.replace(rule.from..rule.to, &rule.text)?;
            } else {
                self.doc.insert(rule.from, &rule.text)?;
            }
            self.reconcile_marks(Range::new(rule.from, end), &marks)?;
            self.move_selection(Selection::caret(end));
            return Ok(CommandStep::scroll());
        }
        if !sel.is_collapsed() {
            return self.delete_selection();
        }
        let p = sel.head();
        let block = self.caret_block(p);
        let text_start = block.range.start + 1;
        if let Some(step) = self.delete_beside_hidden(&block, p, granularity, false)? {
            return Ok(step);
        }
        if let Some(step) = self.delete_beside_inline(&block, p, granularity, false)? {
            return Ok(step);
        }
        if p == text_start {
            return self.backspace_at_block_start(&block);
        }
        let text = self.doc.block_text(block.index).unwrap_or_default();
        let off = p - text_start;
        let from = match granularity {
            Granularity::Grapheme => segmentation::prev_grapheme(&text, off).unwrap_or(0),
            Granularity::Word => segmentation::prev_word_start(&text, off).unwrap_or(0),
        };
        let range = self.doc.fit_inline_deletion(text_start + from..p)?;
        let across = self.marks_across(range);
        self.doc.delete(range)?;
        self.move_selection(Selection::caret(range.start));
        self.store_marks_across(across);
        Ok(CommandStep::scroll())
    }

    fn delete_current_node(&mut self, block: &PositionedBlock) -> Result<bool> {
        if self.doc.block_count() == 1 {
            return Ok(false);
        }
        let tree = self.tree();
        let ancestors = tree.ancestors(block.index);
        let depth = ancestors.len() - 1;
        if !tree.can_lose(&ancestors[depth - 1], &ancestors[depth]) {
            let near = self.near_boundary(block.index + 1, true);
            self.move_selection(near);
            return Ok(true);
        }
        let index = block.index;
        let deleted = self.grouped_if(
            |ed| {
                if !ed.subtree_stays_owned_without(index)
                    && !(ed.retype_block(index + 1, block.block.clone())?
                        && ed.subtree_stays_owned_without(index))
                {
                    return Ok(false);
                }
                ed.hand_on_cell_start(index, index + 1)?;
                ed.doc.delete_block(index)?;
                Ok(true)
            },
            |deleted| *deleted,
        )?;
        if !deleted {
            return Ok(false);
        }
        let near = self.near_boundary(index, true);
        self.move_selection(near);
        Ok(true)
    }

    fn store_marks_across(&mut self, across: BTreeSet<Mark>) {
        self.ensure_marks(across);
    }

    pub(crate) fn ensure_marks(&mut self, marks: BTreeSet<Mark>) {
        let current = match &self.stored_marks {
            Some(stored) => stored.clone(),
            None => self.marks_at_caret(self.selection.head()),
        };
        if current != marks {
            self.stored_marks = Some(marks);
        }
    }

    pub(crate) fn delete_forward(&mut self, granularity: Granularity) -> Result<CommandStep> {
        if self.cell_selection().is_some() {
            return self.delete_cell_selection();
        }
        if self.reaches_across_drawn(true) {
            return Ok(CommandStep::Rejected(Rejection::DrawnText));
        }
        if let Selection::Gap { .. } = self.selection {
            return self.gap_select_node(true);
        }
        let anchor = self.selection.anchor();
        if self.selection.node_pos().is_none() && anchor == self.caret_block(anchor).range.end {
            let tree = self.tree();
            if let Some(step) = self.hoist_branching_nested_list(&tree)? {
                return Ok(step);
            }
            return self.grouped(|ed| {
                ed.list_keymap_delete(&tree).and_then(|done| match done {
                    ListDelete::Claimed(step) => Ok(*step),
                    ListDelete::Declined => ed.core_delete(granularity),
                    ListDelete::Changed => {
                        ed.settle_selection();
                        ed.core_delete(granularity)
                    }
                })
            });
        }
        self.core_delete(granularity)
    }

    fn core_delete(&mut self, granularity: Granularity) -> Result<CommandStep> {
        let sel = self.selection.clone();
        if !sel.is_collapsed() {
            return self.delete_selection();
        }
        let p = sel.head();
        let block = self.caret_block(p);
        let text_start = block.range.start + 1;
        if let Some(step) = self.delete_beside_hidden(&block, p, granularity, true)? {
            return Ok(step);
        }
        if let Some(step) = self.delete_beside_inline(&block, p, granularity, true)? {
            return Ok(step);
        }
        if p == block.range.end {
            if block.text_range().is_empty() && self.delete_current_node(&block)? {
                return Ok(CommandStep::scroll());
            }
            return self.delete_at_block_end(&block);
        }
        let text = self.doc.block_text(block.index).unwrap_or_default();
        let off = p - text_start;
        let text_len = text.chars().count();
        let to = match granularity {
            Granularity::Grapheme => segmentation::next_grapheme(&text, off).unwrap_or(text_len),
            Granularity::Word => segmentation::next_word_end(&text, off).unwrap_or(text_len),
        };
        let range = self.doc.fit_inline_deletion(p..text_start + to)?;
        let across = self.marks_across(range);
        self.doc.delete(range)?;
        self.move_selection(Selection::caret(range.start));
        self.store_marks_across(across);
        Ok(CommandStep::scroll())
    }

    fn delete_beside_hidden(
        &mut self,
        block: &PositionedBlock,
        p: usize,
        granularity: Granularity,
        forward: bool,
    ) -> Result<Option<CommandStep>> {
        let hidden = self.hidden_around(block.range.start, block.range.end);
        if hidden.is_empty() {
            return Ok(None);
        }
        let text_start = block.range.start + 1;
        let hiding = hidden.block_hiding_in(&self.doc, block.index);
        let beyond = if forward {
            Some(block.index + 1).filter(|&index| index < self.doc.block_count())
        } else {
            block.index.checked_sub(1)
        };
        let joins_hidden = beyond.is_some_and(|index| hidden.hides_block(index));
        if hiding.is_empty() {
            let at_edge = if forward {
                p == block.range.end
            } else {
                p == text_start
            };
            return Ok(
                (at_edge && joins_hidden).then_some(CommandStep::Rejected(Rejection::HiddenText))
            );
        }
        let text = self.doc.block_text(block.index).unwrap_or_default();
        let visible = hiding.visible(&text, false);
        let at = visible.visible_offset(p - text_start);
        let at_edge = if forward {
            at == visible.len()
        } else {
            at == 0
        };
        if at_edge {
            if joins_hidden {
                return Ok(Some(CommandStep::Rejected(Rejection::HiddenText)));
            }
            let edge = if forward { block.range.end } else { text_start };
            if p == edge {
                return Ok(None);
            }
            let before = self.doc.change_mark();
            self.selection = Selection::caret(edge);
            let step = if forward {
                self.core_delete(granularity)?
            } else {
                self.backspace_at_block_start(block)?
            };
            if self.doc.change_mark() == before && self.selection == Selection::caret(edge) {
                self.selection = Selection::caret(p);
            }
            return Ok(Some(step));
        }
        if hiding.is_empty() {
            return Ok(None);
        }
        let reach = match (granularity, forward) {
            (Granularity::Grapheme, false) => segmentation::prev_grapheme(&visible.text, at),
            (Granularity::Word, false) => {
                Some(segmentation::prev_word_start(&visible.text, at).unwrap_or(0))
            }
            (Granularity::Grapheme, true) => segmentation::next_grapheme(&visible.text, at),
            (Granularity::Word, true) => {
                Some(segmentation::next_word_end(&visible.text, at).unwrap_or(visible.len()))
            }
        }
        .unwrap_or(at);
        let units = if forward { at..reach } else { reach..at };
        let pieces = merged_units(&visible.units[units]);
        let Some(first) = pieces.first().cloned() else {
            return Ok(Some(CommandStep::done()));
        };
        let across =
            self.marks_across(Range::new(text_start + first.start, text_start + first.end));
        for piece in pieces.iter().rev() {
            self.doc
                .delete(text_start + piece.start..text_start + piece.end)?;
        }
        let caret = if forward { p } else { text_start + first.start };
        self.move_selection(Selection::caret(caret));
        self.store_marks_across(across);
        Ok(Some(CommandStep::scroll()))
    }

    pub(crate) fn delete_visible_text(&mut self, range: Range) -> Result<CommandStep> {
        let len = self.doc.len();
        let range = Range::new(range.start.min(len), range.end.min(len));
        let (from, to) = (range.start.min(range.end), range.start.max(range.end));
        if from >= to {
            return Ok(CommandStep::done());
        }
        let hidden = self.hidden_around(from, to);
        if !hidden.intersects(Range::new(from, to)) {
            self.move_selection(Selection::new(from, to));
            return self.delete_selection();
        }
        let mut pieces: Vec<Range> = Vec::new();
        for block in self.blocks_touched(Range::new(from, to)) {
            let text = block.text_range();
            let Some(clipped) = text.intersection(Range::new(from, to)) else {
                continue;
            };
            let hiding = hidden.block_hiding_in(&self.doc, block.index);
            if hiding.whole {
                continue;
            }
            let text_str = self.doc.block_text(block.index).unwrap_or_default();
            let visible = hiding.visible(&text_str, false);
            let local = clipped.start - text.start..clipped.end - text.start;
            let units: Vec<std::ops::Range<usize>> = visible
                .units
                .iter()
                .filter(|unit| unit.start >= local.start && unit.end <= local.end)
                .cloned()
                .collect();
            pieces.extend(
                merged_units(&units)
                    .into_iter()
                    .map(|piece| Range::new(text.start + piece.start, text.start + piece.end)),
            );
        }
        let Some(first) = pieces.first().copied() else {
            return Ok(CommandStep::done());
        };
        for piece in pieces.iter().rev() {
            self.doc.delete(*piece)?;
        }
        self.move_selection(Selection::caret(first.start));
        Ok(CommandStep::scroll())
    }

    fn hand_on_cell_start(&mut self, gone: usize, next: usize) -> Result<()> {
        let (Some(gone), Some(next)) = (self.doc.block(gone), self.doc.block(next)) else {
            return Ok(());
        };
        let (gone, index, next) = (gone.block, next.index, next.block);
        let same_cell = gone.cell_table() == next.cell_table()
            && gone.cell_row() == next.cell_row()
            && gone.cell_col() == next.cell_col();
        if !gone.is_cell() || !same_cell {
            return Ok(());
        }
        let mut starts = next.clone();
        for key in [
            crate::model::ROWSPAN_ATTR,
            crate::model::COLSPAN_ATTR,
            crate::model::HEADER_ATTR,
        ] {
            match gone.attr(key) {
                Some(value) => starts.attrs.insert(key.to_owned(), value.clone()),
                None => starts.attrs.remove(key),
            };
        }
        if starts != next {
            self.doc.set_block_type(index, starts)?;
        }
        Ok(())
    }

    pub(crate) fn delete_block_keeping_its_cell(&mut self, index: usize) -> Result<()> {
        self.grouped(|ed| {
            ed.hand_on_cell_start(index, index + 1)?;
            ed.doc.delete_block(index)
        })
    }

    pub(crate) fn remove_empty_block(
        &mut self,
        empty: &PositionedBlock,
        keep: &PositionedBlock,
    ) -> Result<()> {
        let (empty, keep) = (empty.index, keep.index);
        self.grouped(|ed| {
            if !ed.subtree_stays_owned_without(empty) {
                let info = ed.doc.block(empty).expect("the empty block");
                let plain = blocks::default_block(ed.doc.schema()).with_parents(info.block.parents);
                if !ed.retype_block(empty, plain)? {
                    return Ok(());
                }
            }
            if empty < keep {
                ed.hand_on_cell_start(empty, keep)?;
            }
            let keep = ed.doc.block(keep).expect("the block kept");
            if empty == 0 {
                ed.retype_block(0, keep.block.clone())?;
                ed.doc.join_block(keep.range.start)
            } else {
                let marker = ed.doc.block(empty).expect("the empty block").range.start;
                ed.doc.join_block(marker)
            }
        })
    }

    pub(crate) fn delete_selection(&mut self) -> Result<CommandStep> {
        self.delete_selected_range(true)
    }

    pub(crate) fn delete_selection_replacing(&mut self) -> Result<CommandStep> {
        self.delete_selected_range(false)
    }

    fn delete_selected_range(&mut self, clear_nodes: bool) -> Result<CommandStep> {
        if let Some(step) = self.delete_selected_container()? {
            return Ok(step);
        }
        if let Some(atom) = self.selected_block_atom() {
            let alone_in_its_cell = || {
                let (table, row, col) = (
                    atom.block.cell_table()?,
                    atom.block.cell_row()?,
                    atom.block.cell_col()?,
                );
                let map = self.doc.table(&crate::model::TableId::from_string(table))?;
                let cell = map.cell(&crate::model::CellRef::new(row, col))?;
                Some(cell.blocks.len() == 1)
            };
            if self.doc.block_count() == 1 || alone_in_its_cell().unwrap_or(false) {
                return self.grouped(|ed| {
                    ed.retype_selected_block_atom()?;
                    Ok(CommandStep::scroll())
                });
            }
            self.delete_block_keeping_its_cell(atom.index)?;
            let near = self.near_boundary(atom.index, true);
            self.move_selection(near);
            return Ok(CommandStep::scroll());
        }
        let range = self.selected_range();
        let everything = matches!(self.selection, Selection::All { .. })
            || (!range.is_empty() && self.covers_the_whole_document(range));
        if everything {
            self.delete_everything(clear_nodes)?;
            let start = self.at_start();
            self.move_selection(start);
            return Ok(CommandStep::scroll());
        }
        if range.is_empty() {
            return Ok(CommandStep::done());
        }
        if clear_nodes {
            match self.tree().delete_range(range.start, range.end) {
                RangeDelete::Node(node) => {
                    self.delete_whole_blocks(node.start, node.end)?;
                    let near = self.near_boundary(node.start, true);
                    self.move_selection(near);
                    return Ok(CommandStep::scroll());
                }
                RangeDelete::UpToBlock { first, last } => {
                    let caret = self.delete_up_to_block(first, last, range.end)?;
                    self.move_selection(Selection::caret(caret));
                    return Ok(CommandStep::scroll());
                }
                RangeDelete::Plain => {}
            }
        }
        let range = self.doc.fit_inline_deletion(range)?;
        let caret = self.delete_range(range)?;
        self.move_selection(Selection::caret(caret));
        Ok(CommandStep::scroll())
    }

    fn delete_up_to_block(&mut self, first: usize, last: usize, to: usize) -> Result<usize> {
        let cuts = self.tree().up_to_block_cuts(first, last, to);
        let caret = self.doc.cursor_at(to)?;
        let mut tables: Vec<crate::model::TableId> = (first..=last)
            .filter_map(|j| self.doc.block(j))
            .filter_map(|info| info.block.cell_table().map(String::from))
            .map(crate::model::TableId::from_string)
            .collect();
        tables.dedup();
        let start = self.doc.block(first).expect("the first block").range.start;
        self.grouped(|ed| {
            for cut in cuts.iter().rev() {
                if cut.start == 0 {
                    ed.doc.delete_leading(cut.end)?;
                } else {
                    ed.doc.delete(*cut)?;
                }
            }
            ed.doc.adopt_orphans(start)?;
            for id in &tables {
                if ed.doc.table(id).is_some() {
                    ed.doc.fix_table(id)?;
                }
            }
            Ok(ed.doc.position(&caret).unwrap_or(start))
        })
    }

    pub(crate) fn delete_whole_blocks(&mut self, start: usize, end: usize) -> Result<()> {
        let first = self.doc.block(start).expect("the first block");
        let last = self.doc.block(end - 1).expect("the last block");
        if self.is_a_whole_cell(&first, start, end) {
            let schema = self.doc.schema();
            let refill = blocks::keep_cell(schema, &first.block, blocks::default_block(schema));
            return self.grouped(|ed| {
                if end - start > 1 {
                    ed.doc.delete(Range::new(first.range.end, last.range.end))?;
                }
                let text = ed.doc.block(start).expect("the cell's block").text_range();
                if !text.is_empty() {
                    ed.doc.delete(text)?;
                }
                ed.doc.set_block_type(start, refill)
            });
        }
        if start > 0 {
            self.delete_range(Range::new(first.range.start, last.range.end))?;
            return Ok(());
        }
        let after = self.doc.block(end).expect("a block after the deleted ones");
        let mut tables: Vec<crate::model::TableId> = (start..end)
            .filter_map(|index| self.doc.block(index))
            .filter_map(|info| {
                info.block
                    .cell_table()
                    .map(crate::model::TableId::from_string)
            })
            .collect();
        tables.dedup();
        self.grouped(|ed| {
            ed.doc.delete_leading(after.range.start)?;
            for id in &tables {
                if ed.doc.table(id).is_some() {
                    ed.doc.fix_table(id)?;
                }
            }
            Ok(())
        })
    }

    fn is_a_whole_cell(&self, first: &PositionedBlock, start: usize, end: usize) -> bool {
        let (Some(table), Some(row), Some(col)) = (
            first.block.cell_table(),
            first.block.cell_row(),
            first.block.cell_col(),
        ) else {
            return false;
        };
        self.doc
            .table(&crate::model::TableId::from_string(table))
            .and_then(|map| {
                map.cell(&crate::model::CellRef::new(row, col))
                    .map(|cell| cell.blocks.iter().copied().eq(start..end))
            })
            .unwrap_or(false)
    }

    pub(crate) fn covers_the_whole_document(&self, range: Range) -> bool {
        range.start <= 1 && range.end >= self.doc.len()
    }

    pub(crate) fn select_all_from_an_atom(&self) -> bool {
        matches!(self.selection, Selection::All { .. })
            && self
                .doc
                .block(0)
                .is_some_and(|first| blocks::is_atom(self.doc.schema(), &first.block))
    }

    pub(crate) fn delete_everything(&mut self, clear_nodes: bool) -> Result<()> {
        let tables = self.doc.tables();
        self.grouped(|ed| {
            for id in tables {
                ed.doc.remove_table(&id)?;
            }
            if ed.doc.len() > 1 {
                ed.doc.delete_leading(ed.doc.len())?;
            }
            if !clear_nodes {
                let first = ed.doc.block(0).expect("a document holds a block").block;
                if blocks::is_atom(ed.doc.schema(), &first) {
                    let plain = blocks::default_block(ed.doc.schema()).with_parents(first.parents);
                    ed.retype_block(0, plain)?;
                }
                return Ok(());
            }
            let plain = blocks::default_block(ed.doc.schema());
            ed.doc.set_block_type(0, plain)
        })
    }

    fn range_reaches_a_table(&self, range: Range) -> bool {
        self.blocks_touched(range)
            .iter()
            .any(|info| info.block.cell_table().is_some())
    }

    fn marks_kept_on_split(&self) -> Option<BTreeSet<Mark>> {
        let range = self.selection.range();
        let source = match &self.stored_marks {
            Some(stored) => stored.clone(),
            None => {
                let end_block = self.caret_block(range.end);
                if range.end == end_block.range.start + 1 {
                    return None;
                }
                self.marks_at_caret(range.start)
            }
        };
        let schema = self.doc.schema();
        Some(
            source
                .into_iter()
                .filter(|mark| schema.keep_on_split_for(&mark.name))
                .collect(),
        )
    }

    pub(crate) fn split_block(&mut self) -> Result<CommandStep> {
        if let Selection::Gap { .. } = self.selection {
            return self.grouped(|ed| Ok(ed.open_block_at_gap()?.unwrap_or(CommandStep::done())));
        }
        if let Some(step) = self.paragraph_near_selected_container()? {
            return Ok(step);
        }
        if let Some(atom) = self.selected_block_atom() {
            let schema = self.doc.schema();
            let paragraph = blocks::keep_cell(
                schema,
                &atom.block,
                blocks::default_block(schema).with_parents(atom.block.parents.clone()),
            );
            if !self.config.allows_block(&paragraph) {
                return Ok(CommandStep::Rejected(Rejection::BlockTypeNotAllowed(
                    paragraph,
                )));
            }
            let cell = |block: &crate::model::Block| {
                Some((block.cell_table()?, block.cell_row()?, block.cell_col()?))
                    .map(|(t, r, c)| (t.to_owned(), r.to_owned(), c.to_owned()))
            };
            let starts_parent = self.starts_its_parent(&atom)
                || (atom.block.is_cell()
                    && atom
                        .index
                        .checked_sub(1)
                        .and_then(|i| self.doc.block(i))
                        .is_none_or(|before| cell(&before.block) != cell(&atom.block)));
            let followed = self.doc.block(atom.index + 1).is_some_and(|next| {
                next.block.parents == atom.block.parents && cell(&next.block) == cell(&atom.block)
            });
            let (paragraph, atom_after) = if starts_parent && followed {
                (paragraph, blocks::not_cell_start(atom.block.clone()))
            } else {
                (blocks::not_cell_start(paragraph), atom.block.clone())
            };
            return self.grouped(|ed| {
                if starts_parent && followed {
                    if atom_after != atom.block {
                        ed.doc.set_block_type(atom.index, atom_after.clone())?;
                    }
                    ed.doc.open_block_at(atom.range.start, paragraph.clone())?;
                    let inserted = ed.doc.block(atom.index).expect("the paragraph");
                    ed.move_selection(Selection::caret(inserted.range.start + 1));
                } else {
                    ed.doc.split_block(atom.range.end, paragraph.clone())?;
                    ed.move_selection(Selection::caret(atom.range.end + 1));
                }
                Ok(CommandStep::scroll())
            });
        }
        let head_block = self.caret_block(self.selection.head());
        let in_code = blocks::enter(self.doc.schema(), &head_block.block) == Enter::Newline;
        if in_code && self.selection.is_collapsed() {
            let text = self.doc.block_text(head_block.index).unwrap_or_default();
            let at_end = self.selection.head() == head_block.range.end;
            if at_end && text.ends_with("\n\n") {
                return self.grouped(|ed| {
                    let end = ed.selection.head();
                    ed.doc.delete(end - 2..end)?;
                    ed.move_selection(Selection::caret(end - 2));
                    ed.exit_code()
                });
            }
        }
        if in_code && self.caret_block(self.selection.anchor()).index == head_block.index {
            return self.insert_text("\n");
        }
        let keep = self.marks_kept_on_split();
        let held_inline = self.selected_inline_node();
        self.grouped(|ed| {
            let range = ed.selection.range();
            let crossed_blocks = ed.blocks_touched(range).len() > 1;
            let at_end = range.end == ed.caret_block(range.end).range.end;
            if !range.is_empty() && held_inline.is_none() {
                let caret = ed.delete_range(range)?;
                ed.move_selection(Selection::caret(caret));
            }
            let p = match &held_inline {
                Some(node) => node.open,
                None => ed.selection.head(),
            };
            let inline_split = ed.inline_split_point(p)?;
            let (p, at_end) = match &inline_split {
                Some(split) if split.at != p => {
                    (split.at, split.at == ed.caret_block(split.at).range.end)
                }
                _ => (p, at_end),
            };
            let block = ed.caret_block(p);
            let text_start = block.range.start + 1;
            let empty = block.text_range().is_empty();
            let schema = ed.doc.schema();
            let lift_when_empty =
                blocks::enter_on_empty(schema, &block.block) == EnterOnEmpty::Lift;
            let childless = ed.doc.subtree(block.index).is_empty();
            if empty && lift_when_empty && childless {
                let after = ed.doc.block(ed.doc.subtree(block.index).end);
                let nested = block
                    .block
                    .parents
                    .last()
                    .is_some_and(|name| blocks::is_list_item_name(schema, name));
                let has_next_item = after.is_some_and(|b| {
                    b.block.parents == block.block.parents
                        && b.block.type_name == block.block.type_name
                });
                let next = if nested && has_next_item {
                    blocks::default_block(schema).with_parents(block.block.parents.clone())
                } else {
                    blocks::lifted(schema, &block.block)
                };
                let before = ed.tree();
                if ed.retype_block(block.index, next)? {
                    if nested && !has_next_item {
                        ed.split_outer_item_after(&before, block.index)?;
                    }
                    ed.move_selection(Selection::caret(p));
                    return Ok(CommandStep::scroll());
                }
            }
            let schema = ed.doc.schema();
            let chain = &block.block.parents;
            let in_item = empty
                && chain
                    .last()
                    .is_some_and(|name| blocks::is_list_item_name(schema, name))
                && !blocks::is_list_item(schema, &block.block)
                && block.block.type_name == schema.default_block_name();
            if in_item {
                let after = ed.doc.block(block.index + 1).map(|b| b.block);
                let more_of_the_item = after.as_ref().is_some_and(|b| b.parents.starts_with(chain));
                let owner = chain[chain.len() - 1].clone();
                let outer = chain[..chain.len() - 1].to_vec();
                let allowed = |ed: &Editor, name: &str| ed.config.allows_block(&Block::new(name));
                if more_of_the_item {
                    let item = Block::new(owner.clone()).with_parents(outer);
                    let item = blocks::keep_cell(schema, &blocks::continuation(&block.block), item);
                    if allowed(ed, &owner) {
                        ed.doc.split_block(p, item)?;
                        ed.move_selection(Selection::caret(p + 1));
                        if let Some(keep) = keep {
                            ed.ensure_marks(keep);
                        }
                        return Ok(CommandStep::scroll());
                    }
                } else {
                    let last_of_nested = outer
                        .last()
                        .is_some_and(|name| blocks::is_list_item_name(schema, name))
                        && !after
                            .as_ref()
                            .is_some_and(|b| b.parents == outer && b.type_name == owner);
                    let next = if last_of_nested {
                        Block::new(outer[outer.len() - 1].clone())
                            .with_parents(outer[..outer.len() - 1].to_vec())
                    } else {
                        blocks::lifted(schema, &block.block)
                    };
                    let before = ed.tree();
                    if allowed(ed, &next.type_name) && ed.retype_block(block.index, next)? {
                        if last_of_nested {
                            ed.split_outer_item_after(&before, block.index)?;
                        }
                        ed.move_selection(Selection::caret(p));
                        return Ok(CommandStep::scroll());
                    }
                }
            }
            if range.is_empty()
                && empty
                && let Some(step) = ed.lift_empty_block(&block)?
            {
                return Ok(step);
            }
            let schema = ed.doc.schema();
            let is_atom = blocks::is_atom(schema, &block.block);
            let next = match blocks::enter(schema, &block.block) {
                Enter::Default if at_end || is_atom => {
                    let after =
                        blocks::default_block(schema).with_parents(block.block.parents.clone());
                    blocks::retyped(schema, &blocks::continuation(&block.block), after)
                }
                Enter::Continue if crossed_blocks && blocks::is_list_item(schema, &block.block) => {
                    let mut inside = block.block.parents.clone();
                    inside.push(block.block.type_name.clone());
                    let paragraph = blocks::default_block(schema).with_parents(inside);
                    blocks::keep_cell(schema, &blocks::continuation(&block.block), paragraph)
                }
                Enter::Continue | Enter::Newline | Enter::Default => {
                    blocks::continuation(&block.block)
                }
            };
            let is_paragraph = block.block.type_name == schema.default_block_name()
                || blocks::is_list_item(schema, &block.block);
            let first = (!at_end && p == text_start && !is_paragraph && !is_atom).then(|| {
                let first = blocks::default_block(schema).with_parents(block.block.parents.clone());
                blocks::keep_cell(schema, &block.block, first)
            });
            ed.doc.split_block(p, next)?;
            if let Some(first) = first {
                ed.retype_block(block.index, first)?;
            }
            let caret = match &inline_split {
                Some(split) => {
                    ed.doc.separate_split_inline(&split.nodes)?;
                    split.caret()
                }
                None => p + 1,
            };
            ed.autolink_last_word(block.index, p)?;
            match held_inline
                .as_ref()
                .and_then(|node| ed.doc.inline(&node.id))
            {
                Some(node) => ed.move_selection(Selection::inline(&node)),
                None => ed.move_selection(Selection::caret(caret)),
            }
            if let Some(keep) = keep {
                ed.ensure_marks(keep);
            }
            Ok(CommandStep::scroll())
        })
    }

    fn split_outer_item_after(
        &mut self,
        before: &crate::engine::tree::Tree,
        index: usize,
    ) -> Result<()> {
        use crate::engine::tree::Kind;
        let path = before.ancestors(index);
        let items: Vec<usize> = (0..path.len())
            .filter(|&d| matches!(path[d].kind, Kind::Item { .. }))
            .collect();
        let [.., outer_d, nested_d] = items[..] else {
            return Ok(());
        };
        let (outer, item, list) = (&path[outer_d], &path[nested_d], &path[nested_d - 1]);
        if list.end >= outer.end {
            return Ok(());
        }
        let index_in_item = {
            let mut n = 0;
            let mut j = item.start;
            while j < index {
                j = before.child_at(nested_d, j).end;
                n += 1;
            }
            n
        };
        let mut list_len = 0;
        let mut j = list.start;
        while j < list.end {
            j = before.child_at(nested_d - 1, j).end;
            list_len += 1;
        }
        let depth_after = if index_in_item + 1 < list_len { 1 } else { 2 };
        let owner = before.block(outer.start);
        let schema = self.doc.schema().clone();
        let fill = |name: &str, parents: Vec<String>| {
            let block = Block::new(name).with_parents(parents);
            blocks::keep_cell(&schema, &blocks::continuation(before.block(index)), block)
        };
        let first = before.child_at(outer_d, list.end);
        let lifted_end = self.doc.block(index).expect("the lifted block").range.end;
        if depth_after == 2 && before.is_paragraph(&first) && !before.is_item_block(first.start) {
            let mut opened = before.block(first.start).clone();
            opened.type_name = owner.type_name.clone();
            opened.parents = owner.parents.clone();
            opened
                .attrs
                .retain(|key, _| crate::model::tables::is_cell_attr(key));
            self.retype_block(first.start, opened)?;
            return Ok(());
        }
        let mut inside = owner.parents.clone();
        inside.push(owner.type_name.clone());
        let opened = fill(&owner.type_name, owner.parents.clone());
        self.doc.split_block(lifted_end, opened)?;
        if depth_after == 1 {
            let nested = fill(&before.block(list.start).type_name, inside);
            self.doc.split_block(lifted_end + 1, nested)?;
        }
        Ok(())
    }

    pub(crate) fn set_block_type(&mut self, wanted: Block) -> Result<CommandStep> {
        if let Err(reason) = self.block_type_gate(&wanted) {
            return Ok(CommandStep::Rejected(reason));
        }
        let touched = self.touched_indices();
        self.grouped(|ed| {
            ed.retype_each(&touched, false, |ed, info| {
                Some(blocks::applied(ed.doc.schema(), &info.block, &wanted))
            })?;
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn set_alignment(
        &mut self,
        alignment: crate::model::Alignment,
    ) -> Result<CommandStep> {
        let targets = match self.decide_set_alignment() {
            Ok(targets) => targets,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        self.grouped(|ed| {
            for index in targets {
                let Some(info) = ed.doc.block(index) else {
                    continue;
                };
                let next = blocks::aligned(&info.block, alignment);
                if next != info.block {
                    ed.doc.set_block_type(index, next)?;
                }
            }
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn decide_set_alignment(&self) -> std::result::Result<Vec<usize>, Rejection> {
        if !self.config.formatting {
            return Err(Rejection::FormattingDisabled);
        }
        self.blocks_taking(blocks::takes_alignment)
    }

    pub(crate) fn set_direction(
        &mut self,
        direction: crate::model::TextDirection,
    ) -> Result<CommandStep> {
        let targets = match self.decide_set_direction() {
            Ok(targets) => targets,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        self.grouped(|ed| {
            for index in targets {
                let Some(info) = ed.doc.block(index) else {
                    continue;
                };
                let next = blocks::directed(&info.block, direction);
                if next != info.block {
                    ed.doc.set_block_type(index, next)?;
                }
            }
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn decide_set_direction(&self) -> std::result::Result<Vec<usize>, Rejection> {
        self.blocks_taking(blocks::takes_direction)
    }

    fn blocks_taking(
        &self,
        takes: fn(&crate::model::Schema, &Block) -> bool,
    ) -> std::result::Result<Vec<usize>, Rejection> {
        let ranges = match self.cell_selection() {
            Some(_) => self.selected_cell_ranges(),
            None => vec![self.selection.range()],
        };
        let schema = self.doc.schema();
        let mut targets: Vec<usize> = ranges
            .into_iter()
            .flat_map(|range| self.blocks_touched(range))
            .filter(|b| takes(schema, &b.block))
            .map(|b| b.index)
            .collect();
        targets.sort_unstable();
        targets.dedup();
        if targets.is_empty() {
            return Err(Rejection::NotThisHandler);
        }
        Ok(targets)
    }

    pub(crate) fn touched_indices(&self) -> Vec<usize> {
        self.blocks_touched(self.selection.range())
            .iter()
            .map(|b| b.index)
            .collect()
    }

    pub(crate) fn indent_list_item(&mut self) -> Result<CommandStep> {
        match self.decide_indent()? {
            Err(reason) => Ok(CommandStep::Rejected(reason)),
            Ok(IndentPlan::IntoList {
                index,
                moved,
                caret,
            }) => {
                let applied = self.apply_plan(vec![(index, moved)])?;
                debug_assert!(applied, "decide_indent read the same verdict");
                self.move_selection(Selection::caret(caret));
                Ok(CommandStep::scroll())
            }
            Ok(IndentPlan::Sink(indices)) => self.grouped(|ed| {
                ed.retype_each(&indices, true, sunk)?;
                Ok(CommandStep::done())
            }),
        }
    }

    pub(crate) fn indent_or_tab(&self) -> Command {
        let schema = self.doc.schema();
        let in_item = self
            .blocks_touched(self.selection.range())
            .iter()
            .any(|b| blocks::is_list_item(schema, &b.block));
        if self.selection.is_collapsed() && !in_item {
            Command::InsertText("\t".to_owned())
        } else {
            Command::IndentListItem
        }
    }

    pub(crate) fn decide_indent(&self) -> Result<std::result::Result<IndentPlan, Rejection>> {
        if let Some((index, moved, caret)) = self.list_keymap_tab_plan() {
            let into = self
                .doc
                .block(index)
                .map(|info| blocks::keep_cell(self.doc.schema(), &info.block, moved.clone()));
            let goes = match (into, self.doc.block(index)) {
                (Some(into), Some(info)) if into == info.block => true,
                (Some(into), Some(_)) => self.retype_verdict(index, into)?.is_some(),
                _ => true,
            };
            if goes {
                return Ok(Ok(IndentPlan::IntoList {
                    index,
                    moved,
                    caret,
                }));
            }
        }
        let touched = self.blocks_touched(self.selection.range());
        let schema = self.doc.schema();
        if !touched
            .iter()
            .any(|b| blocks::is_list_item(schema, &b.block))
        {
            return Ok(Err(Rejection::NotAListItem));
        }
        let indices: Vec<usize> = touched.iter().map(|b| b.index).collect();
        if !self.would_retype_any(&indices, sunk)? {
            return Ok(Err(Rejection::NothingToIndent));
        }
        Ok(Ok(IndentPlan::Sink(indices)))
    }

    pub(crate) fn outdent_list_item(&mut self) -> Result<CommandStep> {
        let indices = match self.decide_outdent()? {
            Ok(indices) => indices,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        self.grouped(|ed| {
            ed.lift_items(&indices)?;
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn decide_outdent(&self) -> Result<std::result::Result<Vec<usize>, Rejection>> {
        let touched = self.blocks_touched(self.selection.range());
        let schema = self.doc.schema();
        if !touched
            .iter()
            .any(|b| blocks::is_list_item(schema, &b.block))
        {
            return Ok(Err(Rejection::NotAListItem));
        }
        let indices: Vec<usize> = touched.iter().map(|b| b.index).collect();
        if !self.would_retype_any(&indices, lifted_item)? {
            return Ok(Err(Rejection::NothingToLift));
        }
        Ok(Ok(indices))
    }

    pub(crate) fn lift_items(&mut self, indices: &[usize]) -> Result<usize> {
        self.retype_each(indices, true, lifted_item)
    }

    pub(crate) fn toggle_list(&mut self, item_type: &str) -> Result<CommandStep> {
        match self.toggle_list_branch(item_type) {
            Err(reason) => Ok(CommandStep::Rejected(reason)),
            Ok(ListBranch::Lift) => Ok(self
                .lift_list_items()?
                .unwrap_or(CommandStep::Rejected(Rejection::NothingToLift))),
            Ok(ListBranch::Retype(items)) => {
                let item_type = item_type.to_owned();
                self.grouped(|ed| {
                    ed.retype_each(&items, false, |_, info| {
                        let mut next = info.block.clone();
                        next.type_name = item_type.clone();
                        Some(next)
                    })?;
                    Ok(CommandStep::done())
                })
            }
            Ok(ListBranch::Wrap) => self.grouped(|ed| {
                if ed.wrap_in_list(item_type)? {
                    return Ok(CommandStep::done());
                }
                let before: Vec<Block> = ed.doc.blocks().map(|b| b.block).collect();
                let (from, to) = ed.selected_blocks();
                for index in from..=to {
                    ed.clear_nodes(index)?;
                }
                if ed.wrap_in_list(item_type)? {
                    return Ok(CommandStep::done());
                }
                if ed.doc.blocks().map(|b| b.block).ne(before) {
                    return Ok(CommandStep::done());
                }
                Ok(CommandStep::Rejected(Rejection::NothingToLift))
            }),
        }
    }

    pub(crate) fn toggle_list_branch(
        &self,
        item_type: &str,
    ) -> std::result::Result<ListBranch, Rejection> {
        let touched = self.blocks_touched(self.selection.range());
        let all_already = touched.iter().all(|b| b.block.type_name == item_type);
        let item = Block::new(item_type);
        if !all_already && !self.config.allows_block(&item) {
            return Err(Rejection::BlockTypeNotAllowed(item));
        }
        let tree = self.tree();
        let range = self.selected_block_range(&tree);
        let path = &range.from;
        let parent_list = (1..path.len())
            .rev()
            .find(|&d| matches!(path[d].kind, crate::engine::tree::Kind::List { .. }));
        let whole = self.covers_the_whole_document(self.selection.range())
            && matches!(
                tree.child_at(0, 0).kind,
                crate::engine::tree::Kind::List { .. }
            )
            && tree.child_at(0, 0).end == tree.len();
        let inside =
            parent_list.is_some_and(|d| range.depth >= 1 && range.depth as isize - d as isize <= 1);
        let current = match parent_list {
            Some(d) => Some(path[d].clone()),
            None if whole => Some(tree.child_at(0, 0)),
            None => None,
        };
        if let Some(list) = current.filter(|_| inside || whole) {
            let kind = tree.block(list.start).type_name.clone();
            if kind == item_type {
                return Ok(ListBranch::Lift);
            }
            let level = tree.block(list.start).parents.len();
            let items: Vec<usize> = (list.start..list.end)
                .filter(|&j| tree.block(j).parents.len() == level && tree.is_item_block(j))
                .collect();
            return Ok(ListBranch::Retype(items));
        }
        Ok(ListBranch::Wrap)
    }

    pub(crate) fn selected_blocks(&self) -> (usize, usize) {
        if let Some(run) = self.node_selection_blocks() {
            return (run.start, run.end - 1);
        }
        let range = self.selection.range();
        (
            self.caret_block(range.start).index,
            self.caret_block(range.end).index,
        )
    }

    pub(crate) fn wrap_in_list(&mut self, item_type: &str) -> Result<bool> {
        use crate::engine::tree::Kind;
        let tree = self.tree();
        let range = self.selected_block_range(&tree);
        let parent = &range.from[range.depth];
        let first = &range.from[range.depth + 1];
        let holds_a_list = match parent.kind {
            Kind::Doc | Kind::Container { table: false, .. } | Kind::Cell { .. } => true,
            Kind::Item { .. } => first.start > parent.start,
            _ => false,
        };
        if !holds_a_list || !tree.is_paragraph(first) || tree.is_item_block(first.start) {
            return Ok(false);
        }
        let level = tree.block(first.start).parents.len();
        let mut plan = Vec::new();
        let mut j = first.start;
        while j < range.to[range.depth + 1].end {
            let child = tree.child_at(range.depth, j);
            if tree.is_paragraph(&child) {
                let mut opened = tree.block(child.start).clone();
                opened.type_name = item_type.to_owned();
                opened
                    .attrs
                    .retain(|key, _| crate::model::tables::is_cell_attr(key));
                plan.push((child.start, opened));
            } else {
                for k in child.start..child.end {
                    let mut moved = tree.block(k).clone();
                    moved.parents.insert(level, item_type.to_owned());
                    plan.push((k, moved));
                }
            }
            j = child.end;
        }
        self.apply_plan(plan)
    }

    fn extends_empty_mark_range(&self, mark: &Mark) -> bool {
        self.doc
            .schema()
            .mark_for_stored_name(&mark.name)
            .is_some_and(|spec| spec.toggle_extends_empty_range)
    }

    fn mark_range_around(&self, pos: usize, mark: &Mark) -> Option<Range> {
        let block = self.caret_block(pos);
        let text = block.text_range();
        let has = |p: usize| self.doc.marks_at(p).contains(mark);
        if !(pos < text.end && has(pos)) && !(pos > text.start && has(pos - 1)) {
            return None;
        }
        let mut from = pos;
        while from > text.start && has(from - 1) {
            from -= 1;
        }
        let mut to = pos;
        while to < text.end && has(to) {
            to += 1;
        }
        (from < to).then(|| Range::new(from, to))
    }

    pub(crate) fn decide_toggle_format(&self, mark: &Mark) -> std::result::Result<(), Rejection> {
        if !self.config.formatting {
            return Err(Rejection::FormattingDisabled);
        }
        if self.document().schema().mark(&mark.name).is_none() {
            return Err(Rejection::UnknownMark(mark.name.clone()));
        }
        if !crate::engine::paste_rules::is_allowed_mark(mark, self.document().schema()) {
            return Err(Rejection::LinkTargetNotAllowed);
        }
        Ok(())
    }

    pub(crate) fn toggle_format(&mut self, mark: Mark) -> Result<CommandStep> {
        let mark = self.doc.schema().normalize_mark(&mark);
        if let Err(reason) = self.decide_toggle_format(&mark) {
            return Ok(CommandStep::Rejected(reason));
        }
        if self.cell_selection().is_some() {
            return self.toggle_format_over_cells(mark);
        }
        let range = self.selection.range();
        if range.is_empty() {
            let active = self.is_mark_active(&mark);
            let mut marks = self.caret_marks();
            if !active {
                let mut added = mark;
                if let Some(old) = marks.iter().find(|m| m.name == added.name) {
                    for (key, value) in &old.attrs {
                        added
                            .attrs
                            .entry(key.clone())
                            .or_insert_with(|| value.clone());
                    }
                }
                self.stored_marks = Some(self.add_to_set(marks, added));
                return Ok(CommandStep::done());
            }
            let found = self
                .marks_at_caret(range.start)
                .into_iter()
                .find(|m| m.name == mark.name)
                .unwrap_or(mark);
            marks.retain(|m| m.name != found.name);
            if self.extends_empty_mark_range(&found)
                && let Some(around) = self.mark_range_around(range.start, &found)
            {
                return self.grouped(|ed| {
                    ed.doc.set_mark(around, &found, false)?;
                    ed.stored_marks = Some(marks);
                    Ok(CommandStep::done())
                });
            }
            self.stored_marks = Some(marks);
            return Ok(CommandStep::done());
        }
        let runs = self.clipped_runs(range);
        if runs.is_empty() {
            return Ok(CommandStep::done());
        }
        let ranges = self.toggle_ranges(range);
        let active = self.mark_active_over(&ranges, &mark);
        if let [only] = ranges[..] {
            self.doc.set_mark(only, &mark, !active)?;
            return Ok(CommandStep::done());
        }
        self.grouped(|ed| {
            for range in &ranges {
                ed.doc.set_mark(*range, &mark, !active)?;
            }
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn toggle_ranges(&self, range: Range) -> Vec<Range> {
        let schema = self.doc.schema();
        if !schema.has_inlines() {
            return vec![range];
        }
        let mut out = Vec::new();
        let mut from = range.start;
        for node in self.doc.inline_nodes() {
            if node.open < from || node.close >= range.end {
                continue;
            }
            let skips = schema
                .inline(node.family())
                .is_some_and(|spec| spec.atom && !spec.enter_on_toggle);
            if !skips || node.content().is_empty() {
                continue;
            }
            out.push(Range::new(from, node.open + 1));
            from = node.close;
        }
        if from < range.end {
            out.push(Range::new(from, range.end));
        }
        out
    }

    fn add_to_set(&self, set: BTreeSet<Mark>, mark: Mark) -> BTreeSet<Mark> {
        let schema = self.doc.schema();
        let excludes = |a: &Mark, b: &Mark| {
            a.name == b.name
                || schema
                    .mark_for_stored_name(&a.name)
                    .is_some_and(|spec| spec.excludes.contains(&b.name))
        };
        if set.contains(&mark) {
            return set;
        }
        if set
            .iter()
            .any(|other| !excludes(&mark, other) && excludes(other, &mark))
        {
            return set;
        }
        let mut out: BTreeSet<Mark> = set
            .into_iter()
            .filter(|other| !excludes(&mark, other))
            .collect();
        out.insert(mark);
        out
    }

    fn toggle_format_over_cells(&mut self, mark: Mark) -> Result<CommandStep> {
        let ranges = self.selected_cell_ranges();
        let runs: Vec<_> = ranges.iter().flat_map(|r| self.clipped_runs(*r)).collect();
        if runs.is_empty() {
            return Ok(CommandStep::done());
        }
        let ranges: Vec<Range> = ranges
            .into_iter()
            .flat_map(|r| self.toggle_ranges(r))
            .collect();
        let active = self.mark_active_over(&ranges, &mark);
        self.grouped(|ed| {
            for range in &ranges {
                if !range.is_empty() {
                    ed.doc.set_mark(*range, &mark, !active)?;
                }
            }
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn decide_clear_formatting(&self) -> std::result::Result<(), Rejection> {
        if !self.config.formatting {
            return Err(Rejection::FormattingDisabled);
        }
        Ok(())
    }

    pub(crate) fn clear_formatting(&mut self) -> Result<CommandStep> {
        if let Err(reason) = self.decide_clear_formatting() {
            return Ok(CommandStep::Rejected(reason));
        }
        let range = self.selection.range();
        if range.is_empty() {
            self.stored_marks = Some(BTreeSet::new());
            return Ok(CommandStep::done());
        }
        let runs = self.clipped_runs(range);
        self.grouped(|ed| {
            for (r, run) in &runs {
                for mark in &run.formatting {
                    ed.doc.set_mark(*r, mark, false)?;
                }
            }
            Ok(CommandStep::done())
        })
    }

    pub(crate) fn clear_incompatible(&mut self, range: Range) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let runs = self.clipped_runs(range);
        self.grouped(|ed| {
            for (r, run) in &runs {
                for mark in &run.formatting {
                    ed.doc.set_mark(*r, mark, false)?;
                }
            }
            let atoms: Vec<InstanceId> = (range.start..range.end)
                .filter(|&p| ed.doc.is_atom_at(p))
                .flat_map(|p| ed.doc.atoms_at(p))
                .collect();
            for id in atoms {
                let Some(pos) = ed.doc.atom(&id).and_then(|atom| atom.position()) else {
                    continue;
                };
                ed.doc.remove_atom(&id)?;
                let shift = |p: usize| if p > pos { p - 1 } else { p };
                let mapped = match ed.selection.clone() {
                    Selection::Text {
                        anchor,
                        head,
                        anchor_inner,
                        head_inner,
                    } => Selection::Text {
                        anchor: shift(anchor),
                        head: shift(head),
                        anchor_inner,
                        head_inner,
                    },
                    Selection::Node {
                        pos: node,
                        level: None,
                        ..
                    } if node == pos => Selection::caret(pos),
                    Selection::Node {
                        pos: node,
                        level,
                        end,
                    } => Selection::Node {
                        pos: shift(node),
                        level,
                        end: shift(end),
                    },
                    other => other,
                };
                ed.move_selection(mapped);
            }
            Ok(())
        })
    }

    pub(crate) fn annotate(
        &mut self,
        range: Option<Range>,
        annotation: &Annotation,
    ) -> Result<CommandStep> {
        if !self.config.allows_annotation(&annotation.kind) {
            return Ok(CommandStep::Rejected(Rejection::AnnotationsDisabled(
                annotation.kind.clone(),
            )));
        }
        if self
            .doc
            .schema()
            .annotation_mark(&annotation.kind)
            .is_none()
        {
            return Ok(CommandStep::Rejected(Rejection::UnknownAnnotationKind(
                annotation.kind.clone(),
            )));
        }
        let range = range.unwrap_or_else(|| self.selection.range());
        if range.is_empty() {
            return Ok(CommandStep::Rejected(Rejection::NothingSelected));
        }
        if self.clipped_runs(range).is_empty() {
            return Ok(CommandStep::done());
        }
        let id = self.doc.annotate(range, annotation)?;
        Ok(CommandStep::Done(CommandEffects {
            instance: Some(id),
            ..CommandEffects::default()
        }))
    }

    pub(crate) fn remove_annotation(&mut self, id: &InstanceId) -> Result<CommandStep> {
        if !self.config.allows_annotation(id.family()) {
            return Ok(CommandStep::Rejected(Rejection::AnnotationsDisabled(
                id.family().to_owned(),
            )));
        }
        if self.doc.annotation(id).is_none() {
            return Ok(CommandStep::Rejected(Rejection::UnknownAnnotation(
                id.clone(),
            )));
        }
        self.doc.remove_annotation(id)?;
        Ok(CommandStep::done())
    }

    pub(crate) fn insert_atom(&mut self, family: &str, meta: &Payload) -> Result<CommandStep> {
        if !self.config.atoms {
            return Ok(CommandStep::Rejected(Rejection::AtomsDisabled));
        }
        if self.doc.schema().atomic_mark(family).is_none() {
            return Ok(CommandStep::Rejected(Rejection::UnknownAtomFamily(
                family.to_owned(),
            )));
        }
        let family = family.to_owned();
        let meta = meta.clone();
        let id = self.grouped(|ed| {
            if let Some(atom) = ed.selected_block_atom()
                && !ed.replace_selected_block_node()?
            {
                return Err(crate::model::ModelError::AtomBlock(atom.range.start));
            }
            let range = ed.selected_range();
            let at = if range.is_empty() {
                range.start
            } else {
                ed.delete_range(range)?
            };
            let id = ed.doc.insert_atom(at, &family, &meta)?;
            ed.move_selection(Selection::caret(at + 1));
            Ok(id)
        })?;
        Ok(CommandStep::Done(CommandEffects {
            scroll: true,
            instance: Some(id),
            ..CommandEffects::default()
        }))
    }

    pub(crate) fn remove_atom(&mut self, id: &InstanceId) -> Result<CommandStep> {
        let Some(atom) = self.doc.atom(id) else {
            return Ok(CommandStep::Rejected(Rejection::UnknownAtom(id.clone())));
        };
        let sentinel = atom.position();
        self.grouped(|ed| ed.doc.remove_atom(id))?;
        if let Some(pos) = sentinel {
            let shift = |p: usize| if p > pos { p - 1 } else { p };
            let mapped = match self.selection.clone() {
                Selection::Text {
                    anchor,
                    head,
                    anchor_inner,
                    head_inner,
                } => Selection::Text {
                    anchor: shift(anchor),
                    head: shift(head),
                    anchor_inner,
                    head_inner,
                },
                Selection::Node {
                    pos: node,
                    level: None,
                    ..
                } if node == pos => Selection::caret(pos),
                Selection::Node {
                    pos: node,
                    level,
                    end,
                } => Selection::Node {
                    pos: shift(node),
                    level,
                    end: shift(end),
                },
                other => other,
            };
            self.move_selection(mapped);
        }
        Ok(CommandStep::scroll())
    }

    pub(crate) fn repair_inline(
        &mut self,
        id: &InstanceId,
        how: crate::model::InlineRepair,
    ) -> Result<CommandStep> {
        self.sync_doc_selection();
        match self.grouped(|ed| ed.doc.repair_inline(id, how)) {
            Ok(()) => {}
            Err(crate::model::ModelError::UnknownInline(id)) => {
                return Ok(CommandStep::Rejected(Rejection::UnknownInline(id)));
            }
            Err(crate::model::ModelError::BadInlineEdit(why)) => {
                return Ok(CommandStep::Rejected(Rejection::InlineEdit(why)));
            }
            Err(e) => return Err(e),
        }
        self.restore_recorded_selection();
        Ok(CommandStep::scroll())
    }

    pub(crate) fn starts_its_parent(&self, block: &PositionedBlock) -> bool {
        let Some(before) = block.index.checked_sub(1).and_then(|i| self.doc.block(i)) else {
            return true;
        };
        !before.block.parents.starts_with(&block.block.parents)
    }

    pub(crate) fn selected_range(&self) -> Range {
        self.selection.range()
    }

    pub(crate) fn selected_block_atom(&self) -> Option<PositionedBlock> {
        let pos = self.selection.node_pos()?;
        if !self.doc.is_block(pos) || self.selection.node_level().is_some() {
            return None;
        }
        let info = self.doc.block_at(pos);
        blocks::is_atom(self.doc.schema(), &info.block).then_some(info)
    }

    pub(crate) fn selected_block_node(&self) -> bool {
        self.selected_block_atom().is_some() || self.selected_container().is_some()
    }

    pub(crate) fn replace_selected_block_node(&mut self) -> Result<bool> {
        if self.selected_container().is_some() {
            return self.empty_selected_container();
        }
        self.retype_selected_block_atom()
    }

    pub(crate) fn retype_selected_block_atom(&mut self) -> Result<bool> {
        let Some(atom) = self.selected_block_atom() else {
            return Ok(false);
        };
        let schema = self.doc.schema();
        let plain = blocks::keep_cell(
            schema,
            &atom.block,
            blocks::default_block(schema).with_parents(atom.block.parents.clone()),
        );
        if !self.retype_block(atom.index, plain)? {
            return Ok(false);
        }
        let block = self
            .doc
            .block(atom.index)
            .expect("the block was retyped in place");
        self.move_selection(Selection::caret(block.text_range().start));
        Ok(true)
    }

    pub(crate) fn undo(&mut self) -> Result<CommandStep> {
        if !self.doc.undo()? {
            return Ok(CommandStep::Rejected(Rejection::NothingToUndo));
        }
        self.restore_recorded_selection();
        Ok(CommandStep::scroll())
    }

    pub(crate) fn redo(&mut self) -> Result<CommandStep> {
        if !self.doc.redo()? {
            return Ok(CommandStep::Rejected(Rejection::NothingToRedo));
        }
        self.restore_recorded_selection();
        Ok(CommandStep::scroll())
    }

    pub(crate) fn restore_recorded_selection(&mut self) {
        let sel = match self.doc.recorded_selection() {
            Some(record) => self.selection_from_record(record),
            None => self.selection.clone(),
        };
        self.move_selection(sel);
    }
}

fn merged_units(units: &[std::ops::Range<usize>]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for unit in units {
        match out.last_mut() {
            Some(last) if last.end == unit.start => last.end = unit.end,
            _ => out.push(unit.clone()),
        }
    }
    out
}

fn trailing_whitespace(text: &str) -> usize {
    text.chars()
        .rev()
        .take_while(|c| crate::engine::paste_rules::is_unicode_whitespace(*c))
        .count()
}

pub(crate) enum ListBranch {
    Lift,
    Retype(Vec<usize>),
    Wrap,
}

pub(crate) enum IndentPlan {
    IntoList {
        index: usize,
        moved: Block,
        caret: usize,
    },
    Sink(Vec<usize>),
}

fn sunk(ed: &Editor, info: &PositionedBlock) -> Option<Block> {
    let schema = ed.doc.schema();
    if !blocks::is_list_item(schema, &info.block) {
        return None;
    }
    let prev = ed.doc.block(info.index.checked_sub(1)?)?;
    let mut above = prev.block.parents.clone();
    above.push(prev.block.type_name.clone());
    let own = info.block.parents.len();
    if !above.starts_with(&info.block.parents) {
        return None;
    }
    let gained = above.get(own)?;
    if !blocks::is_list_item_name(schema, gained) {
        return None;
    }
    let mut next = info.block.clone();
    next.parents = above[..own + 1].to_vec();
    Some(next)
}

pub(crate) fn lifted_item(ed: &Editor, info: &PositionedBlock) -> Option<Block> {
    let schema = ed.doc.schema();
    blocks::is_list_item(schema, &info.block).then(|| blocks::lifted(schema, &info.block))
}

#[cfg(test)]
mod tests {
    use crate::engine::joining::TREES_READ;
    use crate::engine::{Command, Editor, Platform, SurfaceConfig};
    use crate::model::spans::BLOCKS_VISITED_BY_ID;
    use crate::model::{Block, builtin, testing};

    fn long_list(n: usize) -> Editor {
        let mut d = testing::fresh();
        d.set_block_type(0, Block::new(builtin::BULLET_ITEM))
            .unwrap();
        d.insert(1, "item").unwrap();
        for _ in 1..n {
            let end = d.len();
            d.split_block(end, Block::new(builtin::BULLET_ITEM))
                .unwrap();
            d.insert(end + 1, "item").unwrap();
        }
        let mut ed = Editor::with_document(
            testing::without_history(&mut d),
            SurfaceConfig::rich_text_for(Platform::Mac),
        );
        ed.execute(Command::SelectAll).unwrap();
        ed
    }

    fn work(n: usize, command: &Command) -> (usize, usize) {
        let mut ed = long_list(n);
        let trees = TREES_READ.with(|count| count.get());
        let visited = BLOCKS_VISITED_BY_ID.with(|count| count.get());
        assert!(ed.can(command));
        assert!(ed.execute(command.clone()).unwrap().is_applied());
        (
            TREES_READ.with(|count| count.get()) - trees,
            BLOCKS_VISITED_BY_ID.with(|count| count.get()) - visited,
        )
    }

    #[test]
    fn toggle_list_over_a_long_list_works_in_proportion_to_its_length() {
        for name in [builtin::ORDERED_ITEM, builtin::BULLET_ITEM] {
            let command = Command::ToggleList(name.into());
            let (trees, visited) = work(200, &command);
            let (trees_twice, visited_twice) = work(400, &command);
            assert_eq!(trees_twice, trees, "{name}: trees read");
            assert!(
                visited_twice <= 2 * visited + 100,
                "{name}: {visited} blocks visited for 200 items, {visited_twice} for 400"
            );
        }
    }
}
