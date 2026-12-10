//! Tables in the engine: the cell selection and the table commands.
//!
//! # Attribution
//!
//! The commands are a port of `src/commands.ts`, `src/cellselection.ts`
//! and `src/util.ts` from
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke <marijnh@gmail.com>
//! and others). Each handler names the function it came from. The grid
//! algebra they run on is [`crate::model::tablemap`]; `SCHEMA.md` §10e
//! records what changed and why.
//!
//! # A second kind of selection
//!
//! Everything else in the engine selects a *range of positions*. A table
//! selects a **rectangle of cells**, which is not a range: the cells of
//! two columns are not contiguous in the text, and no anchor and head can
//! say "these two columns" in one integer each.
//!
//! So [`crate::engine::Selection`] has a kind for it, [`Selection::Cells`],
//! holding a [`CellSelection`]: a document's selection
//! ([`crate::document::Read::selection`]) of that kind is how a caller
//! knows it is looking at one. Its
//! anchor and head are the head cell's content, which is what
//! prosemirror-tables' `CellSelection` puts its own anchor and head
//! around, so nothing that only reads them has to know tables exist.
//! Anything that *acts* on the selection does, and asks.
//!
//! A cell selection is dropped by any command that sets another
//! selection, and by any edit that takes its table or its cells away.
//!
//! # Cell edges
//!
//! Backspace at the start of a cell never joins across the cell
//! boundary, and Delete at the end never pulls the next cell in: a table
//! and a cell are `isolating`, which stops `findCutBefore` /
//! `findCutAfter` and `liftTarget` at them (`crate::engine::tree`,
//! `crate::engine::joining`), exactly as it does in the reference.

use crate::model::tablemap::{Axis, Cell, CellRect, CellRef, TableMap};
use crate::model::{AttrValue, ModelError, Result, TableId};
use std::sync::Arc;

use crate::engine::clipboard::FragmentBlock;
use crate::engine::command::{CommandEffects, CommandStep, TableChange};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::{CellSelection, Selection};

pub(crate) struct TableRect {
    pub(crate) id: TableId,
    pub(crate) map: Arc<TableMap>,
    pub(crate) rect: CellRect,
    pub(crate) anchor: CellRef,
    pub(crate) head: CellRef,
}

impl Editor {
    /// The cell selection, if the editor is holding one
    /// ([`Selection::Cells`]).
    pub fn cell_selection(&self) -> Option<&CellSelection> {
        self.selection.cells()
    }

    /// The table the caret is in, if any.
    ///
    /// prosemirror-tables' `isInTable`, said in this model's terms: the
    /// block the caret is in is a cell's.
    pub fn table_at_caret(&self) -> Option<TableId> {
        self.cell_at_caret().map(|(id, _)| id)
    }

    fn cell_at_caret(&self) -> Option<(TableId, CellRef)> {
        let block = self.caret_block(self.selection.head());
        self.doc.schema().table_container(&block.block)?;
        Some((
            TableId::from_string(block.block.cell_table()?),
            CellRef::new(block.block.cell_row()?, block.block.cell_col()?),
        ))
    }

    pub(crate) fn cell_at(&self, pos: usize) -> Option<(TableId, CellRef)> {
        let block = self.caret_block(pos);
        self.doc.schema().table_container(&block.block)?;
        Some((
            TableId::from_string(block.block.cell_table()?),
            CellRef::new(block.block.cell_row()?, block.block.cell_col()?),
        ))
    }

    pub(crate) fn selected_rect(&self) -> Option<TableRect> {
        let (id, anchor, head) = match self.selection.cells() {
            Some(cells) => (
                cells.table.clone(),
                cells.anchor.clone(),
                cells.head.clone(),
            ),
            None => {
                let (id, cell) = self.cell_at_caret()?;
                (id, cell.clone(), cell)
            }
        };
        let map = self.doc.table(&id)?;
        let rect = map.rect_between(&anchor, &head)?;
        Some(TableRect {
            id,
            map,
            rect,
            anchor,
            head,
        })
    }

    pub(crate) fn normalize_selection(&mut self) {
        if let Some(normalized) = self.normalized_selection() {
            self.move_selection(normalized);
        }
    }

    pub(crate) fn normalized_selection(&self) -> Option<Selection> {
        let Selection::Text { .. } = self.selection else {
            return None;
        };
        let sel = self.selection.clone();
        if sel.is_collapsed() {
            return None;
        }
        let (from, to) = (sel.from(), sel.to());
        if self.cell_at(from) == self.cell_at(to) {
            return None;
        }
        let end = self.caret_block(to);
        if to != end.range.start + 1 {
            return None;
        }
        let start = self.caret_block(from);
        Some(Selection::new(start.range.start + 1, start.range.end))
    }

    pub(crate) fn select_the_table_of(&mut self, index: usize) -> Option<CommandStep> {
        let info = self.doc.block(index)?;
        self.doc.schema().table_container(&info.block)?;
        let table = TableId::from_string(info.block.cell_table()?);
        let map = self.doc.table(&table)?;
        let anchor = map.slot(0, 0)?.clone();
        let head = map
            .slot(map.height().checked_sub(1)?, map.width().checked_sub(1)?)?
            .clone();
        let cells = CellSelection::between(&self.doc, table, anchor, head)?;
        Some(self.set_cell_selection(cells))
    }

    fn go_to_cell(&mut self, cell: &Cell) -> bool {
        let Some(caret) = self.cell_caret(cell) else {
            return false;
        };
        self.move_selection(Selection::caret(caret));
        true
    }

    fn cell_caret(&self, cell: &Cell) -> Option<usize> {
        let &index = cell.blocks.first()?;
        let info = self.doc.block(index)?;
        Some(info.range.start + 1)
    }

    pub(crate) fn anchor_cell_caret(&self) -> Option<usize> {
        let cells = self.cell_selection()?;
        let map = self.doc.table(&cells.table)?;
        let cell = map.cell(&cells.anchor)?;
        self.cell_caret(cell)
    }

    fn hold_selection(&self) -> Option<[HeldEnd; 2]> {
        let Selection::Text { anchor, head, .. } = self.selection else {
            return None;
        };
        let hold = |pos: usize| -> Option<HeldEnd> {
            let block = self.caret_block(pos);
            let offset = pos.checked_sub(block.range.start + 1)?;
            let (Some(table), Some(row), Some(col)) = (
                block.block.cell_table(),
                block.block.cell_row(),
                block.block.cell_col(),
            ) else {
                let marker = self.doc.cursor_at(block.range.start).ok()?;
                return Some(HeldEnd::Block { marker, offset });
            };
            let table = TableId::from_string(table);
            let cell = CellRef::new(row, col);
            let nth = self
                .doc
                .table(&table)?
                .cell(&cell)?
                .blocks
                .iter()
                .position(|&index| index == block.index)?;
            Some(HeldEnd::Cell {
                table,
                cell,
                nth,
                offset,
            })
        };
        Some([hold(anchor)?, hold(head)?])
    }

    fn release_selection(&mut self, held: Option<[HeldEnd; 2]>) {
        let place = |end: &HeldEnd| -> Option<usize> {
            let (start, offset) = match end {
                HeldEnd::Cell {
                    table,
                    cell,
                    nth,
                    offset,
                } => {
                    let index = *self.doc.table(table)?.cell(cell)?.blocks.get(*nth)?;
                    (self.doc.block(index)?.range.start, *offset)
                }
                HeldEnd::Block { marker, offset } => (self.doc.position(marker).ok()?, *offset),
            };
            let block = self.doc.block_at(start);
            Some((start + 1 + offset).min(block.range.end))
        };
        if let Some([anchor, head]) = held
            && let (Some(anchor), Some(head)) = (place(&anchor), place(&head))
        {
            self.selection = Selection::new(anchor, head);
        }
        self.settle_selection();
    }

    pub(crate) fn insert_table(
        &mut self,
        rows: usize,
        cols: usize,
        header_row: bool,
    ) -> Result<CommandStep> {
        if let Err(reason) = self.decide_insert_table(rows, cols) {
            return Ok(CommandStep::Rejected(reason));
        }
        self.grouped(|ed| {
            if ed.selected_block_node() && !ed.replace_selected_block_node()? {
                return Ok(CommandStep::done());
            }
            let range = ed.selected_range();
            if !range.is_empty() {
                let caret = ed.delete_range(range)?;
                ed.move_selection(Selection::caret(caret));
            }
            let start = ed.selection.head();
            let cells = ed.new_table_cells(rows, cols, header_row);
            let id = ed.place_new_table(start, &cells)?;
            let map = ed
                .doc
                .table(&id)
                .ok_or(ModelError::UnknownTable(id.clone()))?;
            let first = map
                .cell_at(0, 0)
                .ok_or_else(|| ModelError::UnknownCell("the new table's first cell".into()))?
                .clone();
            ed.go_to_cell(&first);
            Ok(CommandStep::Done(table_effect(id, vec![first.cell])))
        })
    }

    fn new_table_cells(&self, rows: usize, cols: usize, header_row: bool) -> Vec<FragmentBlock> {
        let schema = self.doc.schema();
        let container = schema.blocks().find(|spec| spec.table).map_or_else(
            || crate::model::builtin::TABLE.to_owned(),
            |s| s.name.clone(),
        );
        let mut cells = Vec::with_capacity(rows * cols);
        for row in 0..rows {
            for col in 0..cols {
                let mut block = crate::model::Block::new(schema.default_block_name())
                    .within(container.as_str())
                    .with_attr(crate::model::TABLE_ATTR, "new")
                    .with_attr(crate::model::ROW_ATTR, format!("r{row}"))
                    .with_attr(crate::model::COL_ATTR, format!("c{col}"));
                if header_row && row == 0 {
                    block = block.with_attr(crate::model::HEADER_ATTR, true);
                }
                cells.push(FragmentBlock {
                    block,
                    runs: Vec::new(),
                });
            }
        }
        cells
    }

    pub(crate) fn decide_insert_table(
        &self,
        rows: usize,
        cols: usize,
    ) -> std::result::Result<(), Rejection> {
        if !self.config.tables {
            return Err(Rejection::TablesDisabled);
        }
        let in_table = match &self.selection {
            Selection::Cells(_) => true,
            selection => {
                self.cell_at(selection.from()).is_some() || self.cell_at(selection.to()).is_some()
            }
        };
        if in_table {
            return Err(Rejection::TableEdit(
                "a table cannot go inside a table".into(),
            ));
        }
        if rows == 0 || cols == 0 {
            return Err(Rejection::TableEdit(
                "a table needs at least one row and one column".into(),
            ));
        }
        if rows
            .checked_mul(cols)
            .is_none_or(|cells| cells > crate::model::MAX_TABLE_CELLS)
        {
            return Err(Rejection::TableEdit(format!(
                "a table has at most {} cells",
                crate::model::MAX_TABLE_CELLS
            )));
        }
        Ok(())
    }

    pub(crate) fn decide_table_rect(&self) -> std::result::Result<TableRect, Rejection> {
        let Some(sel) = self.selected_rect() else {
            return Err(Rejection::NotInTable);
        };
        if !self.config.tables {
            return Err(Rejection::TablesDisabled);
        }
        Ok(sel)
    }

    pub(crate) fn add_row(&mut self, after: bool) -> Result<CommandStep> {
        self.add_line(Axis::Horizontal, after)
    }

    pub(crate) fn add_column(&mut self, after: bool) -> Result<CommandStep> {
        self.add_line(Axis::Vertical, after)
    }

    fn add_line(&mut self, axis: Axis, after: bool) -> Result<CommandStep> {
        let sel = match self.decide_table_rect() {
            Ok(sel) => sel,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let rows = axis == Axis::Horizontal;
        let at = match (rows, after) {
            (true, true) => sel.rect.bottom,
            (true, false) => sel.rect.top,
            (false, true) => sel.rect.right,
            (false, false) => sel.rect.left,
        };
        let id = sel.id.clone();
        let extend = self.cell_selection().is_some()
            && if rows {
                sel.map.is_col_selection(sel.rect)
            } else {
                sel.map.is_row_selection(sel.rect)
            };
        let held = self.hold_selection();
        self.grouped(|ed| {
            let line = if rows {
                ed.doc.insert_row(&id, at)?
            } else {
                ed.doc.insert_column(&id, at)?
            };
            let cells = match ed.doc.table(&id) {
                Some(map) => map
                    .grid_cells()
                    .into_iter()
                    .filter(|c| {
                        if rows {
                            c.cell.row == line
                        } else {
                            c.cell.col == line
                        }
                    })
                    .map(|c| c.cell.clone())
                    .collect(),
                None => Vec::new(),
            };
            ed.release_selection(held);
            if extend {
                ed.extend_cell_selection(rows);
            }
            Ok(CommandStep::Done(table_effect(id.clone(), cells)))
        })
    }

    fn extend_cell_selection(&mut self, vertical: bool) {
        let Some(cells) = self.cell_selection().cloned() else {
            return;
        };
        let Some(map) = self.doc.table(&cells.table) else {
            return;
        };
        let (Some(anchor), Some(head)) = (map.find_cell(&cells.anchor), map.find_cell(&cells.head))
        else {
            return;
        };
        let grown = if vertical {
            map.col_selection(&cells.anchor, &cells.head)
        } else {
            map.row_selection(&cells.anchor, &cells.head)
        };
        let (Some(grown), Some(far_row), Some(far_col)) = (
            grown,
            map.height().checked_sub(1),
            map.width().checked_sub(1),
        ) else {
            return;
        };
        let (far_row, far_col) = (
            grown.bottom.saturating_sub(1).min(far_row),
            grown.right.saturating_sub(1).min(far_col),
        );
        let (a, h) = if vertical {
            let (a_row, h_row) = if anchor.top <= head.top {
                (grown.top, far_row)
            } else {
                (far_row, grown.top)
            };
            (map.slot(a_row, anchor.left), map.slot(h_row, head.left))
        } else {
            let (a_col, h_col) = if anchor.left <= head.left {
                (grown.left, far_col)
            } else {
                (far_col, grown.left)
            };
            (map.slot(anchor.top, a_col), map.slot(head.top, h_col))
        };
        if let (Some(a), Some(h)) = (a, h)
            && let Some(grown) =
                CellSelection::between(&self.doc, cells.table, a.clone(), h.clone())
        {
            self.selection = Selection::Cells(grown);
        }
    }

    pub(crate) fn delete_row(&mut self) -> Result<CommandStep> {
        let sel = match self.decide_delete_row() {
            Ok(sel) => sel,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let id = sel.id.clone();
        let rows: Vec<String> = sel.map.rows()[sel.rect.top..sel.rect.bottom].to_vec();
        let touched: Vec<CellRef> = sel.map.cells_in_rect(sel.rect);
        self.grouped(|ed| {
            for row in rows.iter().rev() {
                ed.doc.remove_row(&id, row)?;
            }
            ed.settle_caret(&id);
            Ok(CommandStep::Done(table_effect(id.clone(), touched)))
        })
    }

    pub(crate) fn decide_delete_row(&self) -> std::result::Result<TableRect, Rejection> {
        let sel = self.decide_table_rect()?;
        if sel.rect.top == 0 && sel.rect.bottom == sel.map.height() {
            return Err(Rejection::TableEdit(
                "that is every row of the table".into(),
            ));
        }
        Ok(sel)
    }

    pub(crate) fn decide_delete_column(&self) -> std::result::Result<TableRect, Rejection> {
        let sel = self.decide_table_rect()?;
        if sel.rect.left == 0 && sel.rect.right == sel.map.width() {
            return Err(Rejection::TableEdit(
                "that is every column of the table".into(),
            ));
        }
        Ok(sel)
    }

    pub(crate) fn delete_column(&mut self) -> Result<CommandStep> {
        let sel = match self.decide_delete_column() {
            Ok(sel) => sel,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let id = sel.id.clone();
        let cols: Vec<String> = sel.map.cols()[sel.rect.left..sel.rect.right].to_vec();
        let touched: Vec<CellRef> = sel.map.cells_in_rect(sel.rect);
        self.grouped(|ed| {
            for col in cols.iter().rev() {
                ed.doc.remove_column(&id, col)?;
            }
            ed.settle_caret(&id);
            Ok(CommandStep::Done(table_effect(id.clone(), touched)))
        })
    }

    pub(crate) fn delete_table(&mut self) -> Result<CommandStep> {
        let id = match self.decide_delete_table() {
            Ok(id) => id,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let at = self
            .doc
            .table(&id)
            .and_then(|m| m.block_span())
            .and_then(|(first, _)| self.doc.block(first))
            .map(|info| info.range.start);
        self.grouped(|ed| {
            ed.doc.remove_table(&id)?;
            if let Some(at) = at {
                let forward = at < ed.doc.len();
                ed.move_selection(Selection::caret(if forward { at + 1 } else { at }));
            }
            Ok(CommandStep::Done(table_effect(id.clone(), Vec::new())))
        })
    }

    pub(crate) fn decide_delete_table(&self) -> std::result::Result<TableId, Rejection> {
        let Some(id) = self
            .table_at_caret()
            .or_else(|| self.cell_selection().map(|c| c.table.clone()))
        else {
            return Err(Rejection::NotInTable);
        };
        if !self.config.tables {
            return Err(Rejection::TablesDisabled);
        }
        Ok(id)
    }

    pub(crate) fn decide_merge_cells(
        &self,
    ) -> std::result::Result<(CellSelection, Vec<CellRef>), Rejection> {
        if !self.config.tables {
            return Err(Rejection::TablesDisabled);
        }
        let Some(cells) = self.cell_selection().cloned() else {
            return Err(Rejection::NoCellSelection);
        };
        if cells.is_single() {
            return Err(Rejection::NoCellSelection);
        }
        let Some(map) = self.doc.table(&cells.table) else {
            return Err(Rejection::NotInTable);
        };
        let Some(rect) = map.rect_between(&cells.anchor, &cells.head) else {
            return Err(Rejection::TableEdit(format!(
                "no such cell: {} or {}",
                cells.anchor, cells.head
            )));
        };
        if !map.rect_is_clean(rect) {
            return Err(Rejection::TableEdit(
                "the selection cuts across a merged cell".into(),
            ));
        }
        if map.cells_in_rect(rect).len() < 2 {
            return Err(Rejection::TableEdit(
                "a merge needs more than one cell".into(),
            ));
        }
        let touched = cells.cells(&map);
        Ok((cells, touched))
    }

    pub(crate) fn merge_cells(&mut self) -> Result<CommandStep> {
        let (cells, touched) = match self.decide_merge_cells() {
            Ok(plan) => plan,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let id = cells.table.clone();
        self.grouped(|ed| {
            let survivor = ed.doc.merge_cells(&id, &cells.anchor, &cells.head)?;
            if let Some(cells) = CellSelection::cell(&ed.doc, id.clone(), survivor) {
                ed.move_selection(Selection::Cells(cells));
            }
            Ok(CommandStep::Done(table_effect(id.clone(), touched)))
        })
    }

    pub(crate) fn decide_split_cell(&self) -> std::result::Result<TableRect, Rejection> {
        if !self.config.tables {
            return Err(Rejection::TablesDisabled);
        }
        let Some(sel) = self.selected_rect() else {
            return Err(Rejection::NotInTable);
        };
        if self.cell_selection().is_some_and(|c| !c.is_single()) {
            return Err(Rejection::TableEdit("a split takes one cell".into()));
        }
        match sel.map.cell(&sel.anchor) {
            None => Err(Rejection::TableEdit(format!(
                "no such cell: {}",
                sel.anchor
            ))),
            Some(cell) if !cell.is_merged() => Err(Rejection::TableEdit(
                "this cell spans one slot already".into(),
            )),
            Some(_) => Ok(sel),
        }
    }

    pub(crate) fn split_cell(&mut self) -> Result<CommandStep> {
        let sel = match self.decide_split_cell() {
            Ok(sel) => sel,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let id = sel.id.clone();
        let cell = sel.anchor.clone();
        let held = self.hold_selection();
        self.grouped(|ed| {
            ed.doc.split_cell(&id, &cell)?;
            let cells = match ed.doc.table(&id) {
                Some(map) => map.cells_in_rect(sel.rect),
                None => vec![cell.clone()],
            };
            ed.release_selection(held);
            Ok(CommandStep::Done(table_effect(id.clone(), cells)))
        })
    }

    pub(crate) fn toggle_header(&mut self, what: HeaderScope) -> Result<CommandStep> {
        let (sel, cells, wanted) = match self.decide_toggle_header(what) {
            Ok(plan) => plan,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        let id = sel.id.clone();
        let touched = cells.clone();
        self.grouped(|ed| {
            for key in &cells {
                ed.doc
                    .set_cell_attr(&id, key, crate::model::HEADER_ATTR, wanted)?;
            }
            Ok(CommandStep::Done(table_effect(id.clone(), touched)))
        })
    }

    pub(crate) fn decide_toggle_header(
        &self,
        what: HeaderScope,
    ) -> std::result::Result<(TableRect, Vec<CellRef>, bool), Rejection> {
        if !self.config.tables {
            return Err(Rejection::TablesDisabled);
        }
        let Some(sel) = self.selected_rect() else {
            return Err(Rejection::NotInTable);
        };
        let map = &sel.map;
        let is_header = |key: &CellRef| map.cell(key).is_some_and(|c| c.header);
        let stored = |keys: Vec<CellRef>| -> Vec<CellRef> {
            keys.into_iter()
                .filter(|key| map.cell(key).is_some_and(|c| !c.phantom))
                .collect()
        };
        let (cells, wanted) = match what {
            HeaderScope::Row | HeaderScope::Column => {
                let row_on = header_enabled(map, HeaderScope::Row);
                let column_on = header_enabled(map, HeaderScope::Column);
                let (other_on, on) = if what == HeaderScope::Column {
                    (row_on, column_on)
                } else {
                    (column_on, row_on)
                };
                let starts_at = usize::from(other_on);
                let rect = if what == HeaderScope::Column {
                    CellRect::new(0, starts_at, 1, map.height())
                } else {
                    CellRect::new(starts_at, 0, map.width(), 1)
                };
                (stored(map.cells_in_rect(rect)), !on)
            }
            HeaderScope::Cell => {
                let all = map.cells_in_rect(sel.rect);
                let any_header = all.iter().any(is_header);
                (stored(all), !any_header)
            }
        };
        Ok((sel, cells, wanted))
    }

    pub(crate) fn go_to_next_cell(&mut self, forward: bool) -> Result<CommandStep> {
        let (id, next, caret) = match self.decide_go_to_next_cell(forward) {
            Ok(plan) => plan,
            Err(reason) => return Ok(CommandStep::Rejected(reason)),
        };
        self.move_selection(Selection::caret(caret));
        Ok(CommandStep::Done(CommandEffects {
            scroll: true,
            ..table_effect(id, vec![next])
        }))
    }

    pub(crate) fn decide_go_to_next_cell(
        &self,
        forward: bool,
    ) -> std::result::Result<(TableId, CellRef, usize), Rejection> {
        let Some(sel) = self.selected_rect() else {
            return Err(Rejection::NotInTable);
        };
        let mut from = if forward { &sel.head } else { &sel.anchor }.clone();
        loop {
            let Some(next) = sel.map.cell_after(&from, forward) else {
                return Err(Rejection::TableEdit("no cell that way".into()));
            };
            let Some(cell) = sel.map.cell(&next) else {
                return Err(Rejection::NotInTable);
            };
            if let Some(caret) = self.cell_caret(cell) {
                return Ok((sel.id.clone(), next, caret));
            }
            from = next;
        }
    }

    pub(crate) fn set_cell_attr(&mut self, key: &str, value: AttrValue) -> Result<CommandStep> {
        if !self.config.tables {
            return Ok(CommandStep::Rejected(Rejection::TablesDisabled));
        }
        let Some(sel) = self.selected_rect() else {
            return Ok(CommandStep::Rejected(Rejection::NotInTable));
        };
        let cells = sel.map.cells_in_rect(sel.rect);
        let changes: Vec<CellRef> = cells
            .iter()
            .filter(|key_ref| {
                sel.map
                    .cell(key_ref)
                    .and_then(|c| c.blocks.first().copied())
                    .and_then(|i| self.doc.block(i))
                    .is_some_and(|info| {
                        info.block.attr(key) != Some(&value)
                            && !(info.block.attr(key).is_none()
                                && crate::model::tables::cell_attr_default(key).as_ref()
                                    == Some(&value))
                    })
            })
            .cloned()
            .collect();
        if changes.is_empty() {
            return Ok(CommandStep::Rejected(Rejection::TableEdit(format!(
                "every selected cell already has {key}={value}"
            ))));
        }
        let id = sel.id.clone();
        let touched = changes.clone();
        let key = key.to_owned();
        let held = self.hold_selection();
        self.grouped(|ed| {
            for cell in &changes {
                ed.doc.set_cell_attr(&id, cell, &key, value.clone())?;
            }
            ed.release_selection(held);
            Ok(CommandStep::Done(table_effect(id.clone(), touched)))
        })
    }

    pub(crate) fn select_cells(&mut self, anchor: usize, head: usize) -> CommandStep {
        let (Some((table, anchor_cell)), Some((head_table, head_cell))) =
            (self.cell_at(anchor), self.cell_at(head))
        else {
            return CommandStep::Rejected(Rejection::NotInTable);
        };
        if table != head_table {
            return CommandStep::Rejected(Rejection::NotInTable);
        }
        match CellSelection::between(&self.doc, table, anchor_cell, head_cell) {
            Some(cells) => self.set_cell_selection(cells),
            None => CommandStep::Rejected(Rejection::NotInTable),
        }
    }

    pub(crate) fn set_cell_selection(&mut self, cells: CellSelection) -> CommandStep {
        let Some(map) = self.doc.table(&cells.table) else {
            return CommandStep::Rejected(Rejection::NotInTable);
        };
        let Some(cell) = map.cell(&cells.head).cloned() else {
            return CommandStep::Rejected(Rejection::NotInTable);
        };
        let touched = map.cells_in_rect(
            map.rect_between(&cells.anchor, &cells.head)
                .unwrap_or(cell.rect),
        );
        let table = cells.table.clone();
        self.move_selection(Selection::Cells(cells));
        CommandStep::Done(CommandEffects {
            scroll: true,
            ..table_effect(table, touched)
        })
    }

    pub(crate) fn selected_cell_ranges(&self) -> Vec<crate::model::Range> {
        let Some(cells) = self.cell_selection() else {
            return Vec::new();
        };
        let Some(map) = self.doc.table(&cells.table) else {
            return Vec::new();
        };
        let mut out: Vec<crate::model::Range> = cells
            .cells(&map)
            .iter()
            .filter_map(|key| map.cell(key))
            .flat_map(|cell| cell.blocks.iter().copied())
            .filter_map(|index| self.doc.block(index))
            .map(|info| info.text_range())
            .collect();
        out.sort_by_key(|r| r.start);
        out
    }

    pub(crate) fn clear_selected_cells(&mut self) -> Result<bool> {
        let Some(cells) = self.cell_selection().cloned() else {
            return Ok(false);
        };
        let Some(map) = self.doc.table(&cells.table) else {
            return Ok(false);
        };
        let mut work: Vec<(usize, bool)> = Vec::new();
        for key in cells.cells(&map) {
            let Some(cell) = map.cell(&key) else { continue };
            for (n, &index) in cell.blocks.iter().enumerate() {
                work.push((index, n == 0));
            }
        }
        work.sort_unstable_by_key(|(index, _)| std::cmp::Reverse(*index));
        let default = crate::engine::blocks::default_block(self.doc.schema());
        let mut changed = false;
        self.grouped(|ed| {
            for (index, first) in work {
                let Some(info) = ed.doc.block(index) else {
                    continue;
                };
                if !first {
                    ed.doc.delete(info.range)?;
                    changed = true;
                    continue;
                }
                if !info.text_range().is_empty() {
                    ed.doc.delete(info.text_range())?;
                    changed = true;
                }
                let wanted = default.clone().with_parents(info.block.parents.clone());
                if info.block.type_name != wanted.type_name {
                    ed.retype_block(index, wanted)?;
                    changed = true;
                }
            }
            Ok(())
        })?;
        self.selection = self.resolve_selection(Selection::Cells(cells));
        Ok(changed)
    }

    fn table_of_a_selection_of_every_cell(&self) -> Option<TableId> {
        let cells = self.cell_selection()?;
        let map = self.doc.table(&cells.table)?;
        let stored = map.grid_cells().iter().filter(|c| !c.phantom).count();
        let selected = cells
            .cells(&map)
            .iter()
            .filter(|key| map.cell(key).is_some_and(|c| !c.phantom))
            .count();
        (stored > 0 && stored == selected).then(|| cells.table.clone())
    }

    pub(crate) fn delete_cell_selection(&mut self) -> Result<CommandStep> {
        if self.table_of_a_selection_of_every_cell().is_some() {
            return self.table_command(|ed| ed.delete_table());
        }
        self.clear_selected_cells()?;
        Ok(CommandStep::scroll())
    }

    pub(crate) fn caret_into_cell(&mut self, table: &TableId, cell: &CellRef) -> bool {
        let Some(map) = self.doc.table(table) else {
            return false;
        };
        let Some(cell) = map.cell(cell).cloned() else {
            return false;
        };
        self.go_to_cell(&cell)
    }

    pub(crate) fn collapse_cell_selection(&mut self) -> bool {
        let Some(cells) = self.cell_selection().cloned() else {
            return false;
        };
        self.caret_into_cell(&cells.table, &cells.anchor);
        true
    }

    fn settle_caret(&mut self, id: &TableId) {
        let target = self
            .doc
            .table(id)
            .and_then(|map| map.cell_at(0, 0).and_then(|c| c.blocks.first().copied()))
            .and_then(|index| self.doc.block(index))
            .map(|info| info.range.start + 1);
        if let Some(pos) = target {
            self.move_selection(Selection::caret(pos));
        } else {
            self.settle_selection();
        }
    }
}

enum HeldEnd {
    Cell {
        table: TableId,
        cell: CellRef,
        nth: usize,
        offset: usize,
    },
    Block {
        marker: crate::model::Cursor,
        offset: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeaderScope {
    Row,
    Column,
    Cell,
}

fn header_enabled(map: &TableMap, what: HeaderScope) -> bool {
    let rect = match what {
        HeaderScope::Column => CellRect::new(0, 0, 1, map.height()),
        _ => CellRect::new(0, 0, map.width(), 1),
    };
    map.cells_in_rect(rect)
        .iter()
        .all(|key| map.cell(key).is_none_or(|c| c.header))
}

fn table_effect(id: TableId, cells: Vec<CellRef>) -> CommandEffects {
    CommandEffects {
        scroll: true,
        table: Some(Box::new(TableChange { table: id, cells })),
        ..CommandEffects::default()
    }
}

pub(crate) fn keeps_cell_selection(cmd: &crate::engine::Command) -> bool {
    use crate::engine::Command::*;
    matches!(
        cmd,
        InsertText(_)
            | DeleteBackward(_)
            | DeleteForward(_)
            | ToggleFormat(_)
            | SetAlignment(_)
            | SetTextDirection(_)
            | Copy
            | Cut
            | Paste(_)
            | MoveTo { .. }
            | MoveToEnd { .. }
            | SelectNode { .. }
            | ClickGap { .. }
            | MoveBy { .. }
            | SelectAll
            | SelectUnit { .. }
            | SelectUnitAt { .. }
            | SelectParentBlock
            | SelectTextblockStart
            | SelectTextblockEnd
            | Undo
            | Redo
            | Custom { .. }
            | EditTextAttr { .. }
            | InsertTable { .. }
            | AddRowBefore
            | AddRowAfter
            | AddColumnBefore
            | AddColumnAfter
            | DeleteRow
            | DeleteColumn
            | DeleteTable
            | MergeCells
            | SplitCell
            | ToggleHeaderRow
            | ToggleHeaderColumn
            | ToggleHeaderCell
            | GoToNextCell
            | GoToPreviousCell
            | SetCellAttr { .. }
            | SelectCells { .. }
            | TableArrow { .. }
            | CodeBlockArrow { .. }
            | GapArrow { .. }
    )
}

fn rejection_for(error: &ModelError) -> Option<Rejection> {
    match error {
        ModelError::BadTableEdit(why) => Some(Rejection::TableEdit(why.clone())),
        ModelError::UnknownCell(what) => {
            Some(Rejection::TableEdit(format!("no such cell: {what}")))
        }
        ModelError::UnknownTable(_) => Some(Rejection::NotInTable),
        _ => None,
    }
}

impl Editor {
    pub(crate) fn table_command(
        &mut self,
        run: impl FnOnce(&mut Editor) -> Result<CommandStep>,
    ) -> Result<CommandStep> {
        match run(self) {
            Err(e) => match rejection_for(&e) {
                Some(reason) => Ok(CommandStep::Rejected(reason)),
                None => Err(e),
            },
            done => done,
        }
    }
}
