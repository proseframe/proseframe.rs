//! The arrow keys in a table: a port of prosemirror-tables' key handlers.
//!
//! # Attribution
//!
//! A port of `arrow`, `shiftArrow`, `maybeSetSelection` and `atEndOfCell`
//! from `src/input.ts` of
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke <marijnh@gmail.com>
//! and others), and of the part of prosemirror-state's `Selection.near`
//! they lean on. Same branches, same order; each function names the one
//! it came from. `nextCell` is `TableMap::next_cell`.
use crate::model::TableId;
use crate::model::tablemap::{Axis, CellRef};

use crate::engine::capture_keys::apply;
use crate::engine::command::{CommandStep, Direction};
use crate::engine::editor::Editor;
use crate::engine::selection::{CellSelection, Selection};

impl Editor {
    pub(crate) fn table_arrow(
        &mut self,
        axis: Axis,
        direction: Direction,
        shift: bool,
        end_of_textblock: bool,
    ) -> Option<CommandStep> {
        if shift {
            self.shift_arrow(axis, direction, end_of_textblock)
        } else {
            self.arrow(axis, direction, end_of_textblock)
        }
    }

    fn maybe_set_selection(&mut self, wanted: Selection) -> Option<CommandStep> {
        if wanted == self.selection {
            return None;
        }
        match wanted {
            Selection::Cells(cells) => Some(self.set_cell_selection(cells)),
            wanted => Some(apply(self, wanted)),
        }
    }

    fn arrow(
        &mut self,
        axis: Axis,
        direction: Direction,
        end_of_textblock: bool,
    ) -> Option<CommandStep> {
        let forward = direction == Direction::Forward;
        if let Some(cells) = self.cell_selection().cloned() {
            let map = self.doc.table(&cells.table)?;
            let boundary = map.cell(&cells.head)?.first_block()?;
            let near = self.near_boundary(boundary, forward);
            return self.maybe_set_selection(near);
        }
        if axis != Axis::Horizontal && !self.selection.is_collapsed() {
            return None;
        }
        let (table, cell) = self.at_end_of_cell(axis, forward, end_of_textblock)?;
        if axis == Axis::Horizontal {
            let block = self.caret_block(self.selection.head()).index;
            let boundary = if forward { block + 1 } else { block };
            let near = self.near_boundary(boundary, forward);
            self.maybe_set_selection(near)
        } else {
            let map = self.doc.table(&table)?;
            let near = if let Some(next) = map.next_cell(&cell, axis, forward) {
                let boundary = map.cell(&next)?.first_block()?;
                self.near_boundary(boundary, true)
            } else {
                let mut blocks = map.cells().flat_map(|c| c.blocks.iter().copied());
                let first = blocks.next()?;
                let (lo, hi) = blocks.fold((first, first), |(lo, hi), b| (lo.min(b), hi.max(b)));
                if !forward {
                    self.near_boundary(lo, false)
                } else {
                    self.near_boundary(hi + 1, true)
                }
            };
            self.maybe_set_selection(near)
        }
    }

    fn shift_arrow(
        &mut self,
        axis: Axis,
        direction: Direction,
        end_of_textblock: bool,
    ) -> Option<CommandStep> {
        let forward = direction == Direction::Forward;
        let cell_sel = match self.cell_selection().cloned() {
            Some(cells) => cells,
            None => {
                let (table, cell) = self.at_end_of_cell(axis, forward, end_of_textblock)?;
                CellSelection::cell(&self.doc, table, cell)?
            }
        };
        let map = self.doc.table(&cell_sel.table)?;
        let head = map.next_cell(&cell_sel.head, axis, forward)?;
        let wanted = CellSelection::between(&self.doc, cell_sel.table, cell_sel.anchor, head)?;
        self.maybe_set_selection(Selection::Cells(wanted))
    }

    fn at_end_of_cell(
        &self,
        axis: Axis,
        forward: bool,
        end_of_textblock: bool,
    ) -> Option<(TableId, CellRef)> {
        let Selection::Text { head, .. } = self.selection else {
            return None;
        };
        let (table, cell) = self.cell_at(head)?;
        let block = self.caret_block(head);
        let map = self.doc.table(&table)?;
        let blocks = &map.cell(&cell)?.blocks;
        let edge = if forward {
            blocks.last()
        } else {
            blocks.first()
        };
        if edge != Some(&block.index) {
            return None;
        }
        let at_edge = match axis {
            Axis::Horizontal => self.end_of_textblock_horizontal(head, forward),
            Axis::Vertical => end_of_textblock,
        };
        at_edge.then_some((table, cell))
    }
}
