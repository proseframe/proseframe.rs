//! The table map: a table's grid, derived from row and column **ids**.
//!
//! # Attribution
//!
//! A port of `src/tablemap.ts` and `src/fixtables.ts` from
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke <marijnh@gmail.com>
//! and others). The grid's queries (`findCell`, `nextCell`,
//! `rectBetween`, `cellsInRect`, `isRowSelection`, `isColSelection`) are
//! that file's, name for name. What changed is where the grid comes
//! from and what happens to a table that does not fit it; `SCHEMA.md`
//! §10e records every departure.
//!
//! # Built from ids, never from order
//!
//! prosemirror-tables derives a table's width by counting cells per row
//! and places each cell in the next free slot, so the grid *is* the
//! document order. Here the grid is the two Automerge lists `rows` and
//! `cols` in the table's side object, and each cell names the row and
//! column it belongs to. Cells are normally laid out row-major in the
//! text, but a concurrent edit can put a cell's block anywhere, and two
//! replicas must derive the same grid from the same document — so
//! nothing here looks at the order the cells arrive in except to break
//! ties within one cell (the cell-start rule: the first block in
//! document order carries the cell's spans).
//!
//! # Normalization is a derivation, never a repair
//!
//! prosemirror-tables' `fixTables` *writes*: it appends cells to short
//! rows, shrinks colliding colspans and deletes zero-sized tables. Two
//! replicas that both ran it would each write their own repair, and the
//! repairs would merge into a third thing. So the same normalization
//! happens here on **read**, as the grid is derived.
//! The rules, in the order they run:
//!
//! 1. **Duplicate ids** in an order list keep their first occurrence;
//!    later ones are dropped from the grid ([`Problem::DuplicateId`]).
//!    The grid is `cols.len()` wide and `rows.len()` high after that.
//! 2. A cell whose `row` or `col` is **not in the lists** is an
//!    [`Problem::Orphan`]: it is not in the grid at all, and its text is
//!    kept exactly as a dangling annotation's payload is. The editor's
//!    own edits leave one only through a merge (a peer typed in a row or
//!    a column this replica removed), and the replica's merge repair
//!    takes it out of the table right after the merge (see below), so a
//!    reader meets one in a document another app wrote, or one whose
//!    repair the store refused.
//! 3. Every remaining cell **owns its origin slot**. Origins are unique
//!    (a cell *is* its `(row, col)` pair), so this can never conflict.
//! 4. Cells then **extend** over their stored spans, in row-major order
//!    of their origins, into slots that are still free. A span is
//!    clamped by the edge of the grid and by any slot another cell
//!    already holds; the extension stays rectangular, so a blocked
//!    column stops the column growth and a blocked row stops the row
//!    growth ([`Problem::SpanClamped`]). A cell never loses its origin,
//!    so no cell and no text can be normalized away.
//! 5. Slots nothing reached are **phantom** empty cells
//!    ([`Problem::Phantom`], [`Cell::phantom`]): the grid is always
//!    rectangular and every slot always answers with a cell, which is
//!    what every query below relies on. A phantom takes the header role
//!    of its row's first stored cell, as `fixTable` does for a cell it
//!    adds to a short row.
//! 6. A table with no rows or no columns is [`Problem::ZeroSized`] and
//!    is **not deleted**, where `fixTable` deletes it: only the
//!    application knows whether an empty table should go, and a replica
//!    that deleted the last row must not race one that typed in a cell.
//!    Rules 3 to 5 have nothing to place, so a zero-sized table is all
//!    orphans (rule 2) and they are still reported.
//! 7. Order lists that name more slots than [`MAX_GRID_SLOTS`] lay out
//!    **no grid** ([`Problem::Oversized`]): a grid costs one entry per
//!    slot whatever its cells hold, and a peer can write lists of any
//!    length. Such a table reads as a zero-sized one does, every cell an
//!    orphan with its text kept, and nothing is deleted.
//!
//! The input decides the output completely, so two replicas that have
//! merged agree without either of them writing anything.
//!
//! An orphan a merge left is the one problem a replica writes away, and
//! not here: the merge repair that runs right after the merge, and when
//! a document is opened, takes the orphan's blocks out of the table where
//! they stand ([`crate::model::Contents::validate`] lists what it repairs). It rewrites
//! their markers alone, so every replica that repairs the same merge
//! writes the same values and the writes merge into one.

use std::collections::{BTreeMap, BTreeSet};

/// The most slots a grid is laid out over (rule 7):
/// four times what a local edit may make a table
/// ([`crate::model::MAX_TABLE_CELLS`]), so tables that replicas grew
/// concurrently stay well inside it, while order lists a peer wrote at
/// any length cost no more than this to read.
pub const MAX_GRID_SLOTS: usize = 4 * crate::model::MAX_TABLE_CELLS;

/// A rectangle of grid slots, half-open on the right and the bottom —
/// prosemirror-tables' `Rect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellRect {
    /// First column index.
    pub left: usize,
    /// First row index.
    pub top: usize,
    /// One past the last column index.
    pub right: usize,
    /// One past the last row index.
    pub bottom: usize,
}

impl CellRect {
    /// A rectangle from its four edges.
    pub fn new(left: usize, top: usize, right: usize, bottom: usize) -> CellRect {
        CellRect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// The one slot `(row, col)`.
    pub fn slot(row: usize, col: usize) -> CellRect {
        CellRect::new(col, row, col + 1, row + 1)
    }

    /// How many columns it spans.
    pub fn width(&self) -> usize {
        self.right.saturating_sub(self.left)
    }

    /// How many rows it spans.
    pub fn height(&self) -> usize {
        self.bottom.saturating_sub(self.top)
    }

    /// True when it covers no slot.
    pub fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    /// True when `(row, col)` is inside.
    pub fn contains(&self, row: usize, col: usize) -> bool {
        row >= self.top && row < self.bottom && col >= self.left && col < self.right
    }

    /// The smallest rectangle covering both.
    #[must_use]
    pub fn union(&self, other: &CellRect) -> CellRect {
        CellRect::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }
}

/// Which way `TableMap::next_cell` steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    /// Along a row.
    Horizontal,
    /// Down a column.
    Vertical,
}

/// A cell's identity: the row and the column it starts in.
///
/// This is what a document position is in prosemirror-tables. It is
/// stable across every edit that does not delete the row or the column,
/// which is what lets a cell selection survive a concurrent insert.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellRef {
    /// The row id.
    pub row: String,
    /// The column id.
    pub col: String,
}

impl CellRef {
    /// A reference from a row and a column id.
    pub fn new(row: impl Into<String>, col: impl Into<String>) -> CellRef {
        CellRef {
            row: row.into(),
            col: col.into(),
        }
    }
}

impl std::fmt::Display for CellRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.row, self.col)
    }
}

/// One cell of the normalized grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its identity.
    pub cell: CellRef,
    /// Where it sits after normalization. Always at least one slot.
    pub rect: CellRect,
    /// The `colspan` its first block stores, before clamping.
    pub stored_colspan: usize,
    /// The `rowspan` its first block stores, before clamping.
    pub stored_rowspan: usize,
    /// Whether it is a header cell.
    pub header: bool,
    /// The indices of its blocks, in document order. Empty for a
    /// phantom.
    pub blocks: Vec<usize>,
    /// True when nothing is stored for this slot and the map invented an
    /// empty cell for it.
    pub phantom: bool,
}

impl Cell {
    /// How many columns it covers after normalization.
    pub fn colspan(&self) -> usize {
        self.rect.width()
    }

    /// How many rows it covers after normalization.
    pub fn rowspan(&self) -> usize {
        self.rect.height()
    }

    /// True when it covers more than one slot.
    pub fn is_merged(&self) -> bool {
        self.colspan() > 1 || self.rowspan() > 1
    }

    /// The index of the cell's first block -- the one that carries its
    /// attributes (the cell-start rule).
    pub fn first_block(&self) -> Option<usize> {
        self.blocks.first().copied()
    }
}

/// Something the stored table does not say cleanly, reported rather than
/// repaired. See the module docs for the rule each one comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Problem {
    /// The table has no rows or no columns
    /// (prosemirror-tables' `zero_sized`). Nothing deletes it here.
    ZeroSized,
    /// An order list holds one id twice; only the first place counts.
    DuplicateId {
        /// True for `rows`, false for `cols`.
        row: bool,
        /// The repeated id.
        id: String,
        /// Where the ignored copy was.
        index: usize,
    },
    /// A cell naming a row or a column the order lists no longer hold
    /// — the table's version of a dangling annotation. Its text is
    /// still in the document and this is where a UI learns of it.
    Orphan {
        /// What the cell said it was.
        cell: CellRef,
        /// Its blocks, in document order.
        blocks: Vec<usize>,
    },
    /// A cell's stored span reached past the grid or into a slot another
    /// cell already held (prosemirror-tables' `overlong_rowspan` and
    /// `collision` together, which are one thing once every cell owns
    /// its origin).
    SpanClamped {
        /// The cell.
        cell: CellRef,
        /// What it stores.
        stored: (usize, usize),
        /// What the grid gives it, as `(rowspan, colspan)`.
        effective: (usize, usize),
    },
    /// A slot no stored cell reached; the map holds an empty cell there
    /// (prosemirror-tables' `missing`, which it repairs by inserting).
    Phantom {
        /// The invented cell.
        cell: CellRef,
    },
    /// The order lists name more slots than [`MAX_GRID_SLOTS`]: no grid
    /// is laid out, and every cell is an orphan.
    Oversized {
        /// How many rows the `rows` list names (duplicates dropped).
        rows: usize,
        /// How many columns the `cols` list names (duplicates dropped).
        cols: usize,
    },
}

/// One cell as the document stores it: what a grid is derived from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredCell {
    /// The row id its blocks carry.
    pub row: String,
    /// The column id its blocks carry.
    pub col: String,
    /// The `rowspan` of its first block.
    pub rowspan: usize,
    /// The `colspan` of its first block.
    pub colspan: usize,
    /// Whether its first block is a header.
    pub header: bool,
    /// Its block indices, in document order.
    pub blocks: Vec<usize>,
}

impl StoredCell {
    /// A 1x1 body cell with no blocks, for tests and for building a
    /// table before it is written.
    pub fn new(row: impl Into<String>, col: impl Into<String>) -> StoredCell {
        StoredCell {
            row: row.into(),
            col: col.into(),
            rowspan: 1,
            colspan: 1,
            header: false,
            blocks: Vec::new(),
        }
    }

    /// With these spans.
    #[must_use]
    pub fn spanning(mut self, rowspan: usize, colspan: usize) -> StoredCell {
        self.rowspan = rowspan.max(1);
        self.colspan = colspan.max(1);
        self
    }

    /// Holding the block at this index.
    #[must_use]
    pub fn at(mut self, index: usize) -> StoredCell {
        self.blocks.push(index);
        self
    }

    /// As a header cell.
    #[must_use]
    pub fn header(mut self) -> StoredCell {
        self.header = true;
        self
    }
}

/// Everything a grid is derived from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableInput {
    /// The `rows` order list.
    pub rows: Vec<String>,
    /// The `cols` order list.
    pub cols: Vec<String>,
    /// The per-column widths, by column id.
    pub widths: BTreeMap<String, i64>,
    /// Every cell the document stores for this table, in document order.
    pub cells: Vec<StoredCell>,
}

/// A table's normalized grid: what every table query and every table
/// command goes through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableMap {
    rows: Vec<String>,
    cols: Vec<String>,
    widths: BTreeMap<String, i64>,
    map: Vec<CellRef>,
    cells: BTreeMap<CellRef, Cell>,
    problems: Vec<Problem>,
}

impl TableMap {
    /// The number of columns.
    pub fn width(&self) -> usize {
        self.cols.len()
    }

    /// The number of rows.
    pub fn height(&self) -> usize {
        self.rows.len()
    }

    /// The row ids, in order.
    pub fn rows(&self) -> &[String] {
        &self.rows
    }

    /// The column ids, in order.
    pub fn cols(&self) -> &[String] {
        &self.cols
    }

    /// The cell holding slot `(row, col)`, whole.
    pub fn cell_at(&self, row: usize, col: usize) -> Option<&Cell> {
        self.slot(row, col).and_then(|key| self.cells.get(key))
    }

    /// Every cell that is in the grid, in row-major order of its origin.
    pub fn grid_cells(&self) -> Vec<&Cell> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for key in &self.map {
            if seen.insert(key.clone())
                && let Some(cell) = self.cells.get(key)
            {
                out.push(cell);
            }
        }
        out
    }

    pub(crate) fn is_col_selection(&self, rect: CellRect) -> bool {
        rect.top == 0 && rect.bottom == self.height() && self.height() > 0
    }

    pub(crate) fn is_row_selection(&self, rect: CellRect) -> bool {
        rect.left == 0 && rect.right == self.width() && self.width() > 0
    }

    pub(crate) fn col_selection(&self, a: &CellRef, b: &CellRef) -> Option<CellRect> {
        let rect = self.rect_between(a, b)?;
        Some(CellRect::new(rect.left, 0, rect.right, self.height()))
    }

    pub(crate) fn row_selection(&self, a: &CellRef, b: &CellRef) -> Option<CellRect> {
        let rect = self.rect_between(a, b)?;
        Some(CellRect::new(0, rect.top, self.width(), rect.bottom))
    }

    pub(crate) fn block_span(&self) -> Option<(usize, usize)> {
        let mut lo = usize::MAX;
        let mut hi = 0;
        for index in self.cells.values().flat_map(|c| c.blocks.iter().copied()) {
            lo = lo.min(index);
            hi = hi.max(index);
        }
        (lo != usize::MAX).then_some((lo, hi))
    }

    pub(crate) fn insert_before_block(&self, row: usize, col: usize) -> Option<usize> {
        let mut r = row;
        let mut c = col;
        while r < self.height() {
            while c < self.width() {
                if let Some(cell) = self.cell_at(r, c)
                    && let Some(index) = cell.first_block()
                    && (cell.rect.top, cell.rect.left) >= (row, col)
                {
                    return Some(index);
                }
                c += 1;
            }
            c = 0;
            r += 1;
        }
        None
    }
}

impl TableMap {
    pub_for_internals! {
        fn build(input: &TableInput) -> TableMap {
            let mut problems = Vec::new();
            let rows = dedupe(&input.rows, true, &mut problems);
            let cols = dedupe(&input.cols, false, &mut problems);
            let oversized = rows
                .len()
                .checked_mul(cols.len())
                .is_none_or(|slots| slots > MAX_GRID_SLOTS);
            let (rows, cols) = if oversized {
                problems.push(Problem::Oversized {
                    rows: rows.len(),
                    cols: cols.len(),
                });
                (Vec::new(), Vec::new())
            } else {
                (rows, cols)
            };
            let width = cols.len();
            let height = rows.len();
            let row_index: BTreeMap<&str, usize> = index_of(&rows);
            let col_index: BTreeMap<&str, usize> = index_of(&cols);

            let mut merged: BTreeMap<CellRef, StoredCell> = BTreeMap::new();
            let mut order: Vec<CellRef> = Vec::new();
            for stored in &input.cells {
                let key = CellRef::new(stored.row.clone(), stored.col.clone());
                match merged.get_mut(&key) {
                    Some(cell) => cell.blocks.extend(stored.blocks.iter().copied()),
                    None => {
                        merged.insert(key.clone(), stored.clone());
                        order.push(key);
                    }
                }
            }

            let mut placed: Vec<CellRef> = Vec::new();
            for key in order {
                let cell = &merged[&key];
                match (
                    row_index.get(key.row.as_str()),
                    col_index.get(key.col.as_str()),
                ) {
                    (Some(_), Some(_)) => placed.push(key),
                    _ => problems.push(Problem::Orphan {
                        cell: key.clone(),
                        blocks: cell.blocks.clone(),
                    }),
                }
            }
            placed.sort_by_key(|key| (row_index[key.row.as_str()], col_index[key.col.as_str()]));

            let mut cells: BTreeMap<CellRef, Cell> = BTreeMap::new();
            for problem in &problems {
                if let Problem::Orphan { cell, .. } = problem {
                    cells.insert(cell.clone(), orphan_cell(cell.clone(), &merged[cell]));
                }
            }

            if width == 0 || height == 0 {
                if !oversized {
                    problems.push(Problem::ZeroSized);
                }
                return TableMap {
                    rows,
                    cols,
                    widths: input.widths.clone(),
                    map: Vec::new(),
                    cells,
                    problems,
                };
            }

            let mut owner: Vec<Option<CellRef>> = vec![None; width * height];
            for key in &placed {
                let index = row_index[key.row.as_str()] * width + col_index[key.col.as_str()];
                owner[index] = Some(key.clone());
            }

            let mut rects: BTreeMap<CellRef, CellRect> = BTreeMap::new();
            for key in &placed {
                let stored = &merged[key];
                let top = row_index[key.row.as_str()];
                let left = col_index[key.col.as_str()];
                let mut colspan = 1;
                while colspan < stored.colspan.max(1).min(width - left)
                    && owner[top * width + left + colspan].is_none()
                {
                    colspan += 1;
                }
                let mut rowspan = 1;
                while rowspan < stored.rowspan.max(1).min(height - top) {
                    let row = top + rowspan;
                    if (left..left + colspan).any(|col| owner[row * width + col].is_some()) {
                        break;
                    }
                    rowspan += 1;
                }
                for row in top..top + rowspan {
                    for col in left..left + colspan {
                        owner[row * width + col] = Some(key.clone());
                    }
                }
                if (rowspan, colspan) != (stored.rowspan.max(1), stored.colspan.max(1)) {
                    problems.push(Problem::SpanClamped {
                        cell: key.clone(),
                        stored: (stored.rowspan.max(1), stored.colspan.max(1)),
                        effective: (rowspan, colspan),
                    });
                }
                rects.insert(
                    key.clone(),
                    CellRect::new(left, top, left + colspan, top + rowspan),
                );
            }

            for key in &placed {
                let stored = &merged[key];
                cells.insert(
                    key.clone(),
                    Cell {
                        cell: key.clone(),
                        rect: rects[key],
                        stored_colspan: stored.colspan.max(1),
                        stored_rowspan: stored.rowspan.max(1),
                        header: stored.header,
                        blocks: stored.blocks.clone(),
                        phantom: false,
                    },
                );
            }
            let mut header_rows: Vec<Option<bool>> = vec![None; height];
            for key in &placed {
                let first = &mut header_rows[row_index[key.row.as_str()]];
                if first.is_none() {
                    *first = Some(merged[key].header);
                }
            }
            for (row, header_row) in header_rows.into_iter().enumerate() {
                let header_row = header_row.unwrap_or(false);
                for col in 0..width {
                    if owner[row * width + col].is_some() {
                        continue;
                    }
                    let key = CellRef::new(rows[row].clone(), cols[col].clone());
                    owner[row * width + col] = Some(key.clone());
                    problems.push(Problem::Phantom { cell: key.clone() });
                    cells.insert(
                        key.clone(),
                        Cell {
                            cell: key,
                            rect: CellRect::slot(row, col),
                            stored_colspan: 1,
                            stored_rowspan: 1,
                            header: header_row,
                            blocks: Vec::new(),
                            phantom: true,
                        },
                    );
                }
            }

            TableMap {
                rows,
                cols,
                widths: input.widths.clone(),
                map: owner
                    .into_iter()
                    .map(|o| o.expect("every slot filled"))
                    .collect(),
                cells,
                problems,
            }
        }

        fn column_width(&self, col: &str) -> Option<i64> {
            self.widths.get(col).copied()
        }

        fn row_index(&self, row: &str) -> Option<usize> {
            self.rows.iter().position(|r| r == row)
        }

        fn col_index(&self, col: &str) -> Option<usize> {
            self.cols.iter().position(|c| c == col)
        }

        fn slot(&self, row: usize, col: usize) -> Option<&CellRef> {
            (row < self.height() && col < self.width()).then(|| &self.map[row * self.width() + col])
        }

        fn cell(&self, cell: &CellRef) -> Option<&Cell> {
            self.cells.get(cell)
        }

        fn cells(&self) -> impl Iterator<Item = &Cell> {
            self.cells.values()
        }

        fn find_cell(&self, cell: &CellRef) -> Option<CellRect> {
            self.cells
                .get(cell)
                .filter(|c| !c.rect.is_empty())
                .map(|c| c.rect)
        }

        fn next_cell(&self, cell: &CellRef, axis: Axis, forward: bool) -> Option<CellRef> {
            let rect = self.find_cell(cell)?;
            match axis {
                Axis::Horizontal => {
                    if forward {
                        (rect.right < self.width())
                            .then(|| self.slot(rect.top, rect.right))
                            .flatten()
                    } else {
                        (rect.left > 0)
                            .then(|| self.slot(rect.top, rect.left - 1))
                            .flatten()
                    }
                }
                Axis::Vertical => {
                    if forward {
                        (rect.bottom < self.height())
                            .then(|| self.slot(rect.bottom, rect.left))
                            .flatten()
                    } else {
                        (rect.top > 0)
                            .then(|| self.slot(rect.top - 1, rect.left))
                            .flatten()
                    }
                }
            }
            .cloned()
        }

        fn cell_after(&self, cell: &CellRef, forward: bool) -> Option<CellRef> {
            let rect = self.find_cell(cell)?;
            let (mut row, mut col) = if forward {
                (rect.top, rect.right)
            } else {
                (rect.top, rect.left.checked_sub(1).unwrap_or(usize::MAX))
            };
            loop {
                if forward {
                    if col >= self.width() {
                        row += 1;
                        col = 0;
                    }
                    if row >= self.height() {
                        return None;
                    }
                } else {
                    if col == usize::MAX {
                        if row == 0 {
                            return None;
                        }
                        row -= 1;
                        col = self.width().checked_sub(1)?;
                    }
                }
                let found = self.slot(row, col)?.clone();
                if &found != cell {
                    return Some(found);
                }
                if forward {
                    col += 1;
                } else if col == 0 {
                    col = usize::MAX;
                } else {
                    col -= 1;
                }
            }
        }

        fn rect_between(&self, a: &CellRef, b: &CellRef) -> Option<CellRect> {
            Some(self.find_cell(a)?.union(&self.find_cell(b)?))
        }

        fn cells_in_rect(&self, rect: CellRect) -> Vec<CellRef> {
            let mut out = Vec::new();
            let mut seen = BTreeSet::new();
            for row in rect.top..rect.bottom.min(self.height()) {
                for col in rect.left..rect.right.min(self.width()) {
                    let Some(key) = self.slot(row, col) else {
                        continue;
                    };
                    if !seen.insert(key.clone()) {
                        continue;
                    }
                    if (col == rect.left && col > 0 && self.slot(row, col - 1) == Some(key))
                        || (row == rect.top && row > 0 && self.slot(row - 1, col) == Some(key))
                    {
                        continue;
                    }
                    out.push(key.clone());
                }
            }
            out
        }

        fn rect_is_clean(&self, rect: CellRect) -> bool {
            for row in rect.top..rect.bottom.min(self.height()) {
                for col in rect.left..rect.right.min(self.width()) {
                    let Some(cell) = self.cell_at(row, col) else {
                        return false;
                    };
                    if cell.rect.left < rect.left
                        || cell.rect.right > rect.right
                        || cell.rect.top < rect.top
                        || cell.rect.bottom > rect.bottom
                    {
                        return false;
                    }
                }
            }
            true
        }

        fn row_is_header(&self, row: usize) -> bool {
            self.width() > 0
                && (0..self.width()).all(|col| self.cell_at(row, col).is_some_and(|c| c.header))
        }

        fn column_is_header(&self, col: usize) -> bool {
            self.height() > 0
                && (0..self.height()).all(|row| self.cell_at(row, col).is_some_and(|c| c.header))
        }

        fn problems(&self) -> &[Problem] {
            &self.problems
        }

        fn orphans(&self) -> Vec<&Cell> {
            self.problems
                .iter()
                .filter_map(|p| match p {
                    Problem::Orphan { cell, .. } => self.cells.get(cell),
                    _ => None,
                })
                .collect()
        }
    }
}

pub(crate) fn place_cells(cells: &[StoredCell], max_cells: usize) -> Option<Placement> {
    let mut placed: Vec<PlacedCell> = Vec::new();
    let mut by_key: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut rows: Vec<String> = Vec::new();
    let mut row_of: BTreeMap<&str, usize> = BTreeMap::new();
    let mut raw: Vec<(usize, usize)> = Vec::new();
    for cell in cells {
        if let Some(&i) = by_key.get(&(cell.row.as_str(), cell.col.as_str())) {
            placed[i].blocks.extend(cell.blocks.iter().copied());
            continue;
        }
        let row = *row_of.entry(cell.row.as_str()).or_insert_with(|| {
            rows.push(cell.row.clone());
            rows.len() - 1
        });
        by_key.insert((cell.row.as_str(), cell.col.as_str()), placed.len());
        raw.push((cell.rowspan.max(1), cell.colspan.max(1)));
        placed.push(PlacedCell {
            key: CellRef::new(cell.row.clone(), cell.col.clone()),
            row,
            col: 0,
            rowspan: 1,
            colspan: 1,
            header: cell.header,
            blocks: cell.blocks.clone(),
        });
    }
    let height = rows.len();
    if height == 0 {
        return Some(Placement {
            rows,
            width: 0,
            cells: placed,
        });
    }
    let max_width = max_cells / height;
    let mut by_row: Vec<Vec<usize>> = vec![Vec::new(); height];
    for (i, cell) in placed.iter().enumerate() {
        by_row[cell.row].push(i);
    }
    let mut above: Vec<(usize, usize, usize)> = Vec::new();
    let mut width = 0;
    for (row, members) in by_row.iter().enumerate() {
        above.retain(|&(_, _, until)| until > row);
        let mut below: Vec<(usize, usize, usize)> = Vec::with_capacity(above.len());
        let mut next = 0;
        let mut col = 0;
        for &i in members {
            while let Some(&segment) = above.get(next) {
                if segment.0 > col {
                    break;
                }
                col = col.max(segment.1);
                below.push(segment);
                next += 1;
            }
            let (rowspan, colspan) = raw[i];
            let room = above.get(next).map_or(usize::MAX, |s| s.0 - col);
            let colspan = colspan.min(room);
            let rowspan = rowspan.min(height - row);
            let right = col.saturating_add(colspan);
            if right > max_width {
                return None;
            }
            let cell = &mut placed[i];
            (cell.col, cell.rowspan, cell.colspan) = (col, rowspan, colspan);
            if rowspan > 1 {
                below.push((col, right, row + rowspan));
            }
            width = width.max(right);
            col = right;
        }
        below.extend_from_slice(&above[next..]);
        above = below;
    }
    Some(Placement {
        rows,
        width,
        cells: placed,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    pub(crate) rows: Vec<String>,
    pub(crate) width: usize,
    pub(crate) cells: Vec<PlacedCell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlacedCell {
    pub(crate) key: CellRef,
    pub(crate) row: usize,
    pub(crate) col: usize,
    pub(crate) rowspan: usize,
    pub(crate) colspan: usize,
    pub(crate) header: bool,
    pub(crate) blocks: Vec<usize>,
}

impl Placement {
    pub(crate) fn height(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn holes(&self) -> Vec<(usize, usize)> {
        let width = self.width;
        let mut held = vec![false; width * self.height()];
        for cell in &self.cells {
            for row in cell.row..cell.row + cell.rowspan {
                for col in cell.col..cell.col + cell.colspan {
                    held[row * width + col] = true;
                }
            }
        }
        held.iter()
            .enumerate()
            .filter(|(_, held)| !**held)
            .map(|(slot, _)| (slot / width, slot % width))
            .collect()
    }
}

fn dedupe(ids: &[String], row: bool, problems: &mut Vec<Problem>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(ids.len());
    for (index, id) in ids.iter().enumerate() {
        if seen.insert(id.clone()) {
            out.push(id.clone());
        } else {
            problems.push(Problem::DuplicateId {
                row,
                id: id.clone(),
                index,
            });
        }
    }
    out
}

fn index_of(ids: &[String]) -> BTreeMap<&str, usize> {
    ids.iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect()
}

fn orphan_cell(key: CellRef, stored: &StoredCell) -> Cell {
    Cell {
        cell: key,
        rect: CellRect::new(0, 0, 0, 0),
        stored_colspan: stored.colspan.max(1),
        stored_rowspan: stored.rowspan.max(1),
        header: stored.header,
        blocks: stored.blocks.clone(),
        phantom: false,
    }
}
