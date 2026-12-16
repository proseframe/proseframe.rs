//! Tables: a grid of cells addressed by **row and column ids**, stored as
//! ordinary text blocks plus one side object per table.
//!
//! # Attribution
//!
//! The grid algebra in this module — the table map, its queries, the
//! normalization of overlapping and overlong spans, and the row, column,
//! merge and split operations built on them — is a port of
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke <marijnh@gmail.com>
//! and others). See `NOTICE` and `SCHEMA.md` §10e for what was ported,
//! what was changed and why.
//!
//! # The shape
//!
//! Positions stay one integer into one Automerge text object; a table adds
//! no nested text object and no new position algebra. Concretely:
//!
//! - A **cell's content is ordinary text blocks** — paragraphs, headings,
//!   list items — carrying the attributes [`TABLE_ATTR`], [`ROW_ATTR`] and
//!   [`COL_ATTR`], with the [`crate::model::builtin::TABLE`] container in their
//!   `parents` chain. A cell holding three paragraphs is three blocks
//!   sharing one `(table, row, col)` triple. Everything that already works
//!   on a block — Enter, Backspace, marks, annotations, atoms, undo —
//!   works inside a cell unchanged.
//! - `rowspan` and `colspan` are cell attributes ([`ROWSPAN_ATTR`],
//!   [`COLSPAN_ATTR`]), there from the first commit: merged cells are
//!   standard behavior, not an extension.
//! - A **side object** named `table:<id>` ([`crate::model::objects`]) holds the
//!   Automerge **lists** `rows` and `cols` of ids, so two replicas that
//!   each insert a row keep both, plus a `widths` map of per-column
//!   widths. The lists are the grid's shape; the blocks are its contents.
//! - A cell naming a row or column no longer in the order lists is
//!   **orphaned** — derived, reported, never repaired by writing, exactly
//!   as a dangling annotation is.
//!
//! # The cell-start rule
//!
//! A cell's blocks are every block carrying its triple, **in document
//! order**; the cell *starts* at the first of them. Cells are normally
//! laid out row-major in the text sequence, but a concurrent edit can put
//! a cell's block anywhere, so every derivation goes through
//! [`TableMap`], never through position order.
//!
//! # Cell attributes outside a table
//!
//! The cell attributes are only legal on a block whose parent chain holds
//! a table container: the schema refuses them anywhere else
//! ([`crate::model::SchemaError::CellAttrOutsideTable`]) and refuses a block
//! inside a table container that does not carry all three of `table`,
//! `row` and `col` ([`crate::model::SchemaError::MissingAttr`]). A block that
//! *leaves* a cell therefore has to shed them, and
//! [`crate::model::Block::without_cell_attrs`] is the one way to do it; the
//! engine calls it wherever a block moves out of a table.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use crate::model::blocks::Block;
use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::objects::ObjectValue;
use crate::model::schema::{AttrKind, AttrSpec, AttrValue};
use crate::model::tablemap::{Axis, CellRect, CellRef, Problem, StoredCell, TableInput, TableMap};
use crate::model::undo::{RestoredAxis, Step};
use crate::store::{At, Entry, MarkSet, ObjectId, PathKey, Scalar};

/// The cell attribute naming the table a block belongs to (the bare id,
/// not the `table:` object name).
pub const TABLE_ATTR: &str = "table";

/// The cell attribute naming the block's row.
pub const ROW_ATTR: &str = "row";

/// The cell attribute naming the block's column.
pub const COL_ATTR: &str = "col";

/// The cell attribute holding how many rows the cell spans (>= 1).
pub const ROWSPAN_ATTR: &str = "rowspan";

/// The cell attribute holding how many columns the cell spans (>= 1).
pub const COLSPAN_ATTR: &str = "colspan";

/// The cell attribute marking a header cell (`<th>` rather than `<td>`).
pub const HEADER_ATTR: &str = "header";

pub_for_internals_item! {
    /// The cell attribute carrying **the width of the column the cell starts
    /// in**, in pixels, while the cell is traveling.
    ///
    /// A stored table keeps one width per column in its side object
    /// ([`WIDTHS_KEY`]), which is why two rows can never disagree about one.
    /// A cell on the clipboard or in HTML has no side object to keep it in,
    /// so the width rides on the cell that starts the column -- which is
    /// prosemirror-tables' `colwidth`, and takes that name, narrowed to the
    /// one value this model can have. A paste puts it back in the side
    /// object and takes it off the blocks, so a cell **in a document** never
    /// carries one.
    ///
    /// It is `colwidth` and not `width` because `width` is already the
    /// `image` block's own attribute, and a cell attribute never shadows a
    /// block type's (`Schema::validate_block`).
    pub const WIDTH_ATTR: &str = "colwidth";
}

pub(crate) const CELL_ATTRS: [&str; 7] = [
    TABLE_ATTR,
    ROW_ATTR,
    COL_ATTR,
    ROWSPAN_ATTR,
    COLSPAN_ATTR,
    HEADER_ATTR,
    WIDTH_ATTR,
];

pub(crate) const REQUIRED_CELL_ATTRS: [&str; 3] = [TABLE_ATTR, ROW_ATTR, COL_ATTR];

/// The most slots (rows times columns) a table made in one step may
/// have: [`crate::document::Edit::insert_table`], the engine's `InsertTable`, a table
/// a paste creates, and a paste into a table that grows it.
///
/// A grid costs what its slots cost, whatever its cells hold: the map
/// keeps one entry per slot and a slot no cell reaches is filled with an
/// empty cell. Without a bound, the dimensions a host passes on from a
/// user, or the spans a few bytes of HTML ask for, could demand any
/// number of them. prosemirror-tables has no such bound; this is a
/// departure, and it is as large as real tables need: a 2,000-row
/// spreadsheet of 26 columns is 52,000. Over it, `InsertTable` is
/// refused (and [`crate::Document::can`] says so) and a pasted table arrives as its
/// cells' blocks without the grid, the way a table pasted into a cell
/// does. A peer's edits are not bounded by it: a merged document is
/// whatever the two replicas wrote.
pub const MAX_TABLE_CELLS: usize = 100_000;

pub_for_internals_item! {
    /// The widest a column's stored width may be, in pixels: what
    /// [`Document::set_column_width`] and a paste store at most, and what the
    /// view reads a wider one (a peer's) as.
    ///
    /// A width is what a resize drag or a pasted `colwidth` said. One of
    /// `i64::MAX`, laid out in `f32`, made a table some 10^19 pixels wide in
    /// which every other column rounded to nothing.
    pub const MAX_COLUMN_WIDTH: i64 = 100_000;
}

pub_for_internals_item! {
    /// True when `key` is one of the cell attributes, which no block type
    /// declares and every block inside a table container may carry.
    pub fn is_cell_attr(key: &str) -> bool {
        CELL_ATTRS.contains(&key)
    }
}

pub(crate) fn cell_attr_spec(key: &str) -> Option<AttrSpec> {
    Some(match key {
        TABLE_ATTR | ROW_ATTR | COL_ATTR => AttrSpec::new(key, AttrKind::Str),
        ROWSPAN_ATTR | COLSPAN_ATTR => AttrSpec::int_range(key, 1, i64::MAX).with_default(1_i64),
        HEADER_ATTR => AttrSpec::new(key, AttrKind::Bool).with_default(false),
        WIDTH_ATTR => AttrSpec::int_range(key, 0, i64::MAX),
        _ => return None,
    })
}

pub(crate) fn cell_attr_default(key: &str) -> Option<AttrValue> {
    cell_attr_spec(key).and_then(|spec| spec.default)
}

impl crate::model::blocks::Block {
    /// This block with every cell attribute removed: what a block that
    /// leaves a table becomes.
    ///
    /// The table container is *not* removed — a caller that lifts a block
    /// out of a table takes the parent off itself — because the two are
    /// separate decisions and only the attributes are the model's to
    /// clean up.
    #[must_use]
    pub fn without_cell_attrs(mut self) -> crate::model::blocks::Block {
        self.attrs.retain(|key, _| !is_cell_attr(key));
        self
    }

    /// True when the block carries all three of the required cell
    /// attributes.
    pub fn is_cell(&self) -> bool {
        REQUIRED_CELL_ATTRS
            .iter()
            .all(|key| self.attrs.contains_key(*key))
    }

    /// The bare id of the table this block is a cell of.
    pub fn cell_table(&self) -> Option<&str> {
        self.str_attr(TABLE_ATTR)
    }

    /// The block's row id.
    pub fn cell_row(&self) -> Option<&str> {
        self.str_attr(ROW_ATTR)
    }

    /// The block's column id.
    pub fn cell_col(&self) -> Option<&str> {
        self.str_attr(COL_ATTR)
    }

    /// The block's stored `rowspan` (1 when absent).
    pub fn cell_rowspan(&self) -> usize {
        self.int_attr(ROWSPAN_ATTR)
            .unwrap_or(1)
            .max(1)
            .unsigned_abs() as usize
    }

    /// The block's stored `colspan` (1 when absent).
    pub fn cell_colspan(&self) -> usize {
        self.int_attr(COLSPAN_ATTR)
            .unwrap_or(1)
            .max(1)
            .unsigned_abs() as usize
    }

    /// Whether the cell is a header cell.
    pub fn cell_header(&self) -> bool {
        self.attr(HEADER_ATTR)
            .and_then(AttrValue::as_bool)
            .unwrap_or(false)
    }

    pub(crate) fn cell_key(&self) -> Option<(&str, &str, &str)> {
        Some((self.cell_table()?, self.cell_row()?, self.cell_col()?))
    }

    pub(crate) fn restate_spans(&mut self, rowspan: usize, colspan: usize) {
        if self.attr(ROWSPAN_ATTR).is_some() || self.attr(COLSPAN_ATTR).is_some() {
            self.set_spans(rowspan, colspan);
        }
    }

    pub(crate) fn set_spans(&mut self, rowspan: usize, colspan: usize) {
        for (key, span) in [(ROWSPAN_ATTR, rowspan), (COLSPAN_ATTR, colspan)] {
            if span > 1 {
                self.attrs
                    .insert(key.to_owned(), AttrValue::Int(span as i64));
            } else {
                self.attrs.remove(key);
            }
        }
    }
}

pub(crate) fn group_cells<'a>(
    blocks: impl IntoIterator<Item = (usize, &'a Block)>,
) -> BTreeMap<&'a str, Vec<StoredCell>> {
    let mut cells: BTreeMap<&str, Vec<StoredCell>> = BTreeMap::new();
    for (index, block) in blocks {
        let Some((table, row, col)) = block.cell_key() else {
            continue;
        };
        cells.entry(table).or_default().push(StoredCell {
            row: row.to_owned(),
            col: col.to_owned(),
            rowspan: block.cell_rowspan(),
            colspan: block.cell_colspan(),
            header: block.cell_header(),
            blocks: vec![index],
        });
    }
    cells
}

/// Identity of one table: the bare id its cells carry in [`TABLE_ATTR`]
/// and, prefixed, the name of its side object.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TableId(String);

pub(crate) const TABLE_OBJECT_PREFIX: &str = "table:";

pub(crate) const ROWS_KEY: &str = "rows";

pub(crate) const COLS_KEY: &str = "cols";

pub_for_internals_item! {
    /// The key of the per-column width map in a table's side object.
    pub const WIDTHS_KEY: &str = "widths";
}

impl TableId {
    /// A fresh id.
    pub fn new() -> TableId {
        TableId(uuid::Uuid::new_v4().simple().to_string())
    }

    /// An id from a stored bare id.
    pub fn from_string(id: impl Into<String>) -> TableId {
        TableId(id.into())
    }

    /// The bare id, as the cells store it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The side object's name, `table:<id>`.
    pub fn object_name(&self) -> String {
        format!("{TABLE_OBJECT_PREFIX}{}", self.0)
    }

    /// The id a side-object name stands for, if it is a table's.
    pub fn parse(name: &str) -> Option<TableId> {
        name.strip_prefix(TABLE_OBJECT_PREFIX)
            .filter(|rest| !rest.is_empty())
            .map(TableId::from_string)
    }
}

impl Default for TableId {
    fn default() -> TableId {
        TableId::new()
    }
}

impl fmt::Display for TableId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) type AxisId = String;

pub_for_internals_item! {
    /// Every table's memoized grid, by id: what
    /// [`Contents::table_maps`](crate::model::Contents::table_maps) hands out.
    pub type TableMaps = BTreeMap<TableId, Arc<TableMap>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CellStamp {
    table: String,
    row: String,
    col: String,
    rowspan: usize,
    colspan: usize,
    header: bool,
}

#[derive(Debug)]
pub(crate) struct TableMemo {
    pub(crate) maps: Arc<TableMaps>,
    cells: BTreeMap<usize, CellStamp>,
    dirty: BTreeSet<TableId>,
}

pub(crate) fn new_axis_id() -> AxisId {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_owned()
}

fn fresh_id() -> String {
    new_axis_id()
}

impl Document {
    /// Every table the document holds, by id, sorted.
    ///
    /// A table *is* its side object, so this is a read of the object names and costs no pass over
    /// the blocks. A table whose cells have all been deleted is still here, with an empty grid,
    /// until [`TableWriter::remove`](crate::document::TableWriter::remove) takes the object too —
    /// the same rule a dangling annotation follows.
    pub fn tables(&self) -> Vec<TableId> {
        self.object_names()
            .iter()
            .filter_map(|name| TableId::parse(name))
            .collect()
    }

    /// The table `pos` is inside, if any: the [`TABLE_ATTR`] of the
    /// block holding `pos`.
    pub fn table_of(&self, pos: usize) -> Option<TableId> {
        let info = self.block_at(pos);
        (self.schema.table_container(&info.block).is_some())
            .then(|| info.block.cell_table().map(TableId::from_string))
            .flatten()
    }

    /// The cell `pos` is inside, if any.
    pub fn cell_of(&self, pos: usize) -> Option<(TableId, CellRef)> {
        let info = self.block_at(pos);
        self.schema.table_container(&info.block)?;
        let table = info.block.cell_table()?;
        let row = info.block.cell_row()?;
        let col = info.block.cell_col()?;
        Some((TableId::from_string(table), CellRef::new(row, col)))
    }

    /// One table's normalized grid ([`TableMap`]).
    ///
    /// Memoized: the first call after a change builds the map of *every*
    /// table in one pass over the blocks, and the maps are handed out
    /// until a change that could have moved a grid drops them, exactly
    /// as the span cache memoizes the atom claims. A document nobody
    /// asks about tables pays nothing, and neither does typing outside
    /// every table.
    pub fn table(&self, id: &TableId) -> Option<Arc<TableMap>> {
        self.table_maps().get(id).cloned()
    }

    /// Every table's grid, built and memoized together.
    pub fn table_maps(&self) -> Arc<TableMaps> {
        let dirty = match self.tables_memo.borrow().as_ref() {
            Some(memo) if memo.dirty.is_empty() => return Arc::clone(&memo.maps),
            Some(memo) => memo.dirty.clone(),
            None => BTreeSet::new(),
        };
        if !dirty.is_empty() {
            return self.rebuild_tables(&dirty);
        }
        let (maps, cells) = self.read_tables(None);
        let maps = Arc::new(maps);
        *self.tables_memo.borrow_mut() = Some(TableMemo {
            maps: Arc::clone(&maps),
            cells,
            dirty: BTreeSet::new(),
        });
        maps
    }

    pub(crate) fn invalidate_tables(&mut self) {
        *self.tables_memo.get_mut() = None;
    }

    pub(crate) fn refresh_tables_for(&mut self, change: &crate::model::Change) {
        if self.tables_memo.borrow().is_none() {
            return;
        }
        if change.structure_changed || change.objects.is_unknown() {
            self.invalidate_tables();
            return;
        }
        let mut dirty: BTreeSet<TableId> = BTreeSet::new();
        {
            let borrowed = self.tables_memo.borrow();
            let memo = borrowed.as_ref().expect("checked above");
            dirty.extend(
                change
                    .objects
                    .named()
                    .iter()
                    .filter_map(|name| TableId::parse(name)),
            );
            for index in change.blocks.start..change.blocks.end {
                let before = memo.cells.get(&index);
                let after = self.block(index).and_then(|info| self.cell_stamp(&info));
                if before == after.as_ref() {
                    continue;
                }
                for stamp in [before, after.as_ref()].into_iter().flatten() {
                    dirty.insert(TableId::from_string(stamp.table.as_str()));
                }
            }
        }
        if dirty.is_empty() {
            return;
        }
        if let Some(memo) = self.tables_memo.get_mut() {
            memo.dirty.extend(dirty);
        }
    }

    fn rebuild_tables(&self, dirty: &BTreeSet<TableId>) -> Arc<TableMaps> {
        let (built, cells) = self.read_tables(Some(dirty));
        let mut borrowed = self.tables_memo.borrow_mut();
        let Some(memo) = borrowed.as_mut() else {
            return Arc::new(built);
        };
        let mut maps = (*memo.maps).clone();
        for id in dirty {
            maps.remove(id);
        }
        maps.extend(built);
        memo.maps = Arc::new(maps);
        memo.cells
            .retain(|_, stamp| !dirty.contains(&TableId::from_string(stamp.table.as_str())));
        memo.cells.extend(cells);
        memo.dirty.clear();
        Arc::clone(&memo.maps)
    }

    fn read_tables(
        &self,
        wanted: Option<&BTreeSet<TableId>>,
    ) -> (TableMaps, BTreeMap<usize, CellStamp>) {
        let mut inputs: BTreeMap<TableId, TableInput> = BTreeMap::new();
        for id in self.tables() {
            if wanted.is_none_or(|wanted| wanted.contains(&id)) {
                inputs.insert(id.clone(), self.table_shape(&id));
            }
        }
        let mut cells: BTreeMap<usize, CellStamp> = BTreeMap::new();
        for info in self.blocks() {
            let Some(stamp) = self.cell_stamp(&info) else {
                continue;
            };
            let Some(input) = inputs.get_mut(&TableId::from_string(stamp.table.as_str())) else {
                continue;
            };
            input.cells.push(StoredCell {
                row: stamp.row.clone(),
                col: stamp.col.clone(),
                rowspan: stamp.rowspan,
                colspan: stamp.colspan,
                header: stamp.header,
                blocks: vec![info.index],
            });
            cells.insert(info.index, stamp);
        }
        let maps = inputs
            .into_iter()
            .map(|(id, input)| (id, Arc::new(TableMap::build(&input))))
            .collect();
        (maps, cells)
    }

    fn cell_stamp(&self, info: &crate::model::PositionedBlock) -> Option<CellStamp> {
        self.schema.table_container(&info.block)?;
        Some(CellStamp {
            table: info.block.cell_table()?.to_owned(),
            row: info.block.cell_row()?.to_owned(),
            col: info.block.cell_col()?.to_owned(),
            rowspan: info.block.cell_rowspan(),
            colspan: info.block.cell_colspan(),
            header: info.block.cell_header(),
        })
    }

    fn table_shape(&self, id: &TableId) -> TableInput {
        let (rows, cols) = self.table_lines(id);
        let widths = match self.object_get(&[id.object_name().as_str(), WIDTHS_KEY]) {
            Some(ObjectValue::Map(map)) => map
                .into_iter()
                .filter_map(|(k, v)| v.as_int().map(|w| (k, w)))
                .collect(),
            _ => BTreeMap::new(),
        };
        TableInput {
            rows,
            cols,
            widths,
            cells: Vec::new(),
        }
    }

    pub(crate) fn table_lines(&self, id: &TableId) -> (Vec<String>, Vec<String>) {
        let name = id.object_name();
        let ids = |key: &str| {
            self.list(&[name.as_str(), key])
                .unwrap_or_default()
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect::<Vec<String>>()
        };
        (ids(ROWS_KEY), ids(COLS_KEY))
    }

    /// The grids computed from a fresh read, bypassing the memo. Slow;
    /// exists for verification, like [`Document::atoms_uncached`].
    #[cfg(any(test, feature = "internals"))]
    pub fn table_maps_uncached(&self) -> TableMaps {
        self.read_tables(None).0
    }

    fn map_of(&self, id: &TableId) -> Result<Arc<TableMap>> {
        self.table(id)
            .ok_or_else(|| ModelError::UnknownTable(id.clone()))
    }
}

struct MovedBlock {
    block: Block,
    text: String,
    marks: Vec<MarkSet>,
}

impl Document {
    pub_for_internals_item! {
        /// Insert an empty `rows` x `cols` table, its first cell's marker at
        /// `pos`, as one undo entry.
        ///
        /// The cells are ordinary blocks of the schema's default type inside
        /// the table container, laid out row-major, plus the side object
        /// holding the two order lists. `pos` means what a position means to
        /// [`Document::split_block`], because that is how the cells go in:
        /// a marker position puts the table between two blocks, and a
        /// position inside a block's text cuts that block in two around it.
        ///
        /// Nothing is added after the table. **Where** a table belongs and
        /// whether a document needs a block after one so a caret can leave
        /// are the caller's questions, not the model's; the engine's
        /// `Command::InsertTable` answers the first as TipTap's
        /// `insertTable` does.
        ///
        /// [`ModelError::BadTableEdit`] for no rows or no columns, and for
        /// more than [`MAX_TABLE_CELLS`] cells.
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidPosition`] for a position past the end, [`ModelError::BadTableEdit`]
        /// for an empty or oversized grid, and the store's error.
        fn insert_table(&mut self, pos: usize, rows: usize, cols: usize) -> Result<TableId> {
            if pos > self.len() {
                return Err(ModelError::InvalidPosition(pos));
            }
            if rows == 0 || cols == 0 {
                return Err(ModelError::BadTableEdit(
                    "a table needs at least one row and one column".into(),
                ));
            }
            if rows
                .checked_mul(cols)
                .is_none_or(|cells| cells > MAX_TABLE_CELLS)
            {
                return Err(ModelError::BadTableEdit(format!(
                    "a table has at most {MAX_TABLE_CELLS} cells"
                )));
            }
            let id = TableId::new();
            let row_ids: Vec<String> = (0..rows).map(|_| fresh_id()).collect();
            let col_ids: Vec<String> = (0..cols).map(|_| fresh_id()).collect();
            let at = pos;
            let name = id.object_name();

            self.grouped(|d| {
                d.create_object(&name)?;
                d.object_put_list(&[name.as_str(), ROWS_KEY])?;
                d.object_put_list(&[name.as_str(), COLS_KEY])?;
                d.object_put_map(&[name.as_str(), WIDTHS_KEY])?;
                for row in &row_ids {
                    d.list_push(&[name.as_str(), ROWS_KEY], row.as_str())?;
                }
                for col in &col_ids {
                    d.list_push(&[name.as_str(), COLS_KEY], col.as_str())?;
                }
                let mut cursor = at;
                let chain = [d.table_container_name()];
                for row in &row_ids {
                    for col in &col_ids {
                        let cell = d.cell_block(&chain, &id, row, col);
                        d.open_block_at(cursor, cell)?;
                        cursor += 1;
                    }
                }
                Ok(())
            })?;
            Ok(id)
        }
    }

    pub_for_internals_item! {
        /// Create a table's side object with the row and column order lists
        /// and the widths it is given, and no cells.
        ///
        /// What a **paste** needs: the cell blocks arrive with the rest of
        /// the fragment's blocks, and the table they belong to has to exist
        /// before they land or every one of them is an orphan. Nothing else
        /// should call it -- [`Document::insert_table`] is the way to make a
        /// table with cells in it.
        ///
        /// # Errors
        ///
        /// [`ModelError::Invariant`] when the table already exists, and the store's error.
        fn create_table(
            &mut self,
            id: &TableId,
            rows: &[String],
            cols: &[String],
            widths: &BTreeMap<String, i64>,
        ) -> Result<()> {
            let name = id.object_name();
            self.grouped(|d| {
                d.create_object(&name)?;
                d.object_put_list(&[name.as_str(), ROWS_KEY])?;
                d.object_put_list(&[name.as_str(), COLS_KEY])?;
                d.object_put_map(&[name.as_str(), WIDTHS_KEY])?;
                for row in rows {
                    d.list_push(&[name.as_str(), ROWS_KEY], row.as_str())?;
                }
                for col in cols {
                    d.list_push(&[name.as_str(), COLS_KEY], col.as_str())?;
                }
                for (col, width) in widths {
                    d.object_put(
                        &[name.as_str(), WIDTHS_KEY, col.as_str()],
                        (*width).clamp(1, MAX_COLUMN_WIDTH),
                    )?;
                }
                Ok(())
            })
        }
    }

    fn cell_place(&self, map: &TableMap, row: usize, col: usize) -> (usize, Vec<String>) {
        let beside = map
            .insert_before_block(row, col)
            .and_then(|index| self.block(index))
            .map(|info| (info.range.start, info))
            .or_else(|| {
                map.block_span()
                    .and_then(|(_, last)| self.block(last))
                    .map(|info| (info.range.end, info))
            });
        let Some((pos, info)) = beside else {
            return (self.len(), vec![self.table_container_name()]);
        };
        let chain = self.schema.table_level(&info.block).map_or_else(
            || vec![self.table_container_name()],
            |level| info.block.parents[..=level].to_vec(),
        );
        (pos, chain)
    }

    fn open_cells(&mut self, mut cells: Vec<(usize, Block)>) -> Result<()> {
        cells.sort_by_key(|(pos, _)| *pos);
        for (pos, block) in cells.into_iter().rev() {
            self.open_block_at(pos, block)?;
        }
        Ok(())
    }

    fn cell_block(&self, chain: &[String], id: &TableId, row: &str, col: &str) -> Block {
        Block::new(self.schema.default_block_name())
            .with_parents(chain.iter().cloned())
            .with_attr(TABLE_ATTR, id.as_str())
            .with_attr(ROW_ATTR, row)
            .with_attr(COL_ATTR, col)
    }

    fn table_container_name(&self) -> String {
        self.schema
            .blocks()
            .find(|spec| spec.table)
            .map(|spec| spec.name.clone())
            .unwrap_or_else(|| crate::model::builtin::TABLE.to_owned())
    }

    pub_for_internals_item! {
        /// Remove a table: every block of every cell **in the grid**, the
        /// cell attributes of every orphan, and the side object. One undo
        /// entry.
        ///
        /// An orphan is a cell no slot of the grid holds (§10e rule 2), so
        /// its text was never on screen as part of the table and deleting
        /// the table is not an instruction to delete it. Its blocks stay,
        /// stripped of the attributes and the container that made them
        /// cells of a table that no longer exists — which for a zero-sized
        /// table (rule 6, never deleted by the derivation) is every cell it
        /// has.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, and the store's error.
        fn remove_table(&mut self, id: &TableId) -> Result<()> {
            let map = self.map_of(id)?;
            let mut blocks: Vec<usize> = map
                .grid_cells()
                .iter()
                .flat_map(|c| c.blocks.iter().copied())
                .collect();
            blocks.sort_unstable();
            blocks.dedup();
            let mut orphans: Vec<usize> = map
                .orphans()
                .iter()
                .flat_map(|c| c.blocks.iter().copied())
                .collect();
            orphans.sort_unstable();
            orphans.dedup();
            let name = id.object_name();
            self.grouped_cells(|d| {
                for &index in &orphans {
                    let block = d.block(index).ok_or(ModelError::UnknownBlock(index))?.block;
                    let container = d.schema.table_container(&block).map(str::to_owned);
                    let mut plain = block.without_cell_attrs();
                    if let Some(container) = container {
                        plain.parents.retain(|p| p != &container);
                    }
                    d.set_block_type(index, plain)?;
                }
                for index in blocks.into_iter().rev() {
                    d.delete_block(index)?;
                }
                d.remove_object(&name)?;
                if d.block_count() == 1
                    && let Some(info) = d.block(0)
                    && info.block.cell_table() == Some(id.as_str())
                {
                    d.set_block_type(0, Block::new(d.schema.default_block_name()))?;
                }
                Ok(())
            })
        }
    }

    pub_for_internals_item! {
        /// Insert a row at index `at` (`at == height` appends), as one undo
        /// entry. Answers the new row's id.
        ///
        /// A cell whose rowspan crosses the new row grows by one rather than
        /// being cut; each new cell takes the header role of its **own
        /// column's** neighbor in the reference row, unless that would make
        /// a second header row at the top or the bottom (prosemirror-tables'
        /// `addRow`, which reads the type of `map.map[index + refRow *
        /// width]` inside the loop over the columns).
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no table, [`ModelError::UnknownCell`] for an
        /// index past the end, and the store's error.
        fn insert_row(&mut self, id: &TableId, at: usize) -> Result<AxisId> {
            let map = self.map_of(id)?;
            if at > map.height() {
                return Err(ModelError::UnknownCell(format!("row index {at}")));
            }
            let row_id = fresh_id();
            let name = id.object_name();
            let reference = reference_axis(at, map.height(), |i| map.row_is_header(i));
            let (mut cursor, chain) = self.cell_place(&map, at.min(map.height()), 0);

            let mut grow: Vec<(CellRef, usize)> = Vec::new();
            let mut make: Vec<(String, bool)> = Vec::new();
            let mut col = 0;
            while col < map.width() {
                let cell = map.cell_at(at.min(map.height().saturating_sub(1)), col);
                let crosses = at > 0 && at < map.height() && map.slot(at, col) == map.slot(at - 1, col);
                if crosses && let Some(cell) = cell {
                    grow.push((cell.cell.clone(), cell.rowspan() + 1));
                    col += cell.colspan();
                    continue;
                }
                let header = reference.is_some_and(|offset| {
                    let row = at.saturating_add_signed(offset);
                    map.cell_at(row, col).is_some_and(|c| c.header)
                });
                make.push((map.cols()[col].clone(), header));
                col += 1;
            }

            self.grouped_cells(|d| {
                d.list_insert(&[name.as_str(), ROWS_KEY], at, row_id.as_str())?;
                for (cell, rowspan) in &grow {
                    d.write_cell_attr(id, cell, ROWSPAN_ATTR, AttrValue::Int(*rowspan as i64))?;
                }
                for (col, header) in &make {
                    let mut block = d.cell_block(&chain, id, &row_id, col);
                    if *header {
                        block = block.with_attr(HEADER_ATTR, true);
                    }
                    d.open_block_at(cursor, block)?;
                    cursor += 1;
                }
                Ok(())
            })?;
            Ok(row_id)
        }
    }

    pub_for_internals_item! {
        /// Insert a column at index `at` (`at == width` appends), as one
        /// undo entry. Answers the new column's id.
        ///
        /// prosemirror-tables' `addColumn`: a cell whose colspan crosses the
        /// new column grows by one, and each new cell takes the header role
        /// of its **own row's** neighbor in the reference column -- so a
        /// column added beside a header row has a header cell in that row
        /// and body cells under it, rather than one role for all of itself.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no table, [`ModelError::UnknownCell`] for an
        /// index past the end, and the store's error.
        #[cfg_attr(
            feature = "internals",
            expect(
                clippy::missing_panics_doc,
                reason = "the expects state invariants of the table map; no argument reaches them"
            )
        )]
        fn insert_column(&mut self, id: &TableId, at: usize) -> Result<AxisId> {
            let map = self.map_of(id)?;
            if at > map.width() {
                return Err(ModelError::UnknownCell(format!("column index {at}")));
            }
            let col_id = fresh_id();
            let name = id.object_name();
            let reference = reference_axis(at, map.width(), |i| map.column_is_header(i));

            let mut grow: Vec<(CellRef, usize)> = Vec::new();
            let mut make: Vec<(usize, Block)> = Vec::new();
            let mut row = 0;
            while row < map.height() {
                let crosses = at > 0 && at < map.width() && map.slot(row, at) == map.slot(row, at - 1);
                if crosses {
                    let cell = map.cell_at(row, at).expect("in the grid");
                    grow.push((cell.cell.clone(), cell.colspan() + 1));
                    row += cell.rowspan();
                    continue;
                }
                let (pos, chain) = self.cell_place(&map, row, at);
                let header = reference.is_some_and(|offset| {
                    let col = at.saturating_add_signed(offset);
                    map.cell_at(row, col).is_some_and(|c| c.header)
                });
                let mut block = self.cell_block(&chain, id, &map.rows()[row], &col_id);
                if header {
                    block = block.with_attr(HEADER_ATTR, true);
                }
                make.push((pos, block));
                row += 1;
            }

            self.grouped_cells(|d| {
                d.list_insert(&[name.as_str(), COLS_KEY], at, col_id.as_str())?;
                for (cell, colspan) in &grow {
                    d.write_cell_attr(id, cell, COLSPAN_ATTR, AttrValue::Int(*colspan as i64))?;
                }
                d.open_cells(make)
            })?;
            Ok(col_id)
        }
    }

    pub_for_internals_item! {
        /// Remove a row: its id leaves the order list, cells that span into
        /// it lose a row, cells that *start* in it and continue below move
        /// down, and the rest of its blocks go. One undo entry.
        ///
        /// prosemirror-tables' `removeRow`, except that "move the cell down"
        /// is a change of the cell's `row` attribute rather than a copy of
        /// its content, so nothing the cell holds — its marks, its
        /// annotations, its atoms — is deleted and re-created.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, [`ModelError::BadTableEdit`] for the last row, and the
        /// store's error.
        fn remove_row(&mut self, id: &TableId, row: &str) -> Result<()> {
            self.remove_line(id, Axis::Horizontal, row)
        }
    }

    pub_for_internals_item! {
        /// Remove a column, the mirror of [`Document::remove_row`]. A cell
        /// that starts in it and spans right moves right; its stored width
        /// goes with the column.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, [`ModelError::BadTableEdit`] for the last column, and the
        /// store's error.
        fn remove_column(&mut self, id: &TableId, col: &str) -> Result<()> {
            self.remove_line(id, Axis::Vertical, col)
        }
    }

    fn remove_line(&mut self, id: &TableId, axis: Axis, line: &str) -> Result<()> {
        let rows = axis == Axis::Horizontal;
        let (what, span_attr, list_key) = if rows {
            ("row", ROWSPAN_ATTR, ROWS_KEY)
        } else {
            ("column", COLSPAN_ATTR, COLS_KEY)
        };
        let map = self.map_of(id)?;
        let index = if rows {
            map.row_index(line)
        } else {
            map.col_index(line)
        }
        .ok_or_else(|| ModelError::UnknownCell(format!("{what} {line}")))?;
        let (lines, across) = if rows {
            (map.rows(), map.width())
        } else {
            (map.cols(), map.height())
        };
        if lines.len() <= 1 {
            return Err(ModelError::BadTableEdit(format!(
                "a table cannot lose its last {what}"
            )));
        }
        let name = id.object_name();
        let mut shrink: Vec<(CellRef, usize)> = Vec::new();
        let mut moved: Vec<(CellRef, String, usize)> = Vec::new();
        let mut drop_blocks: Vec<usize> = Vec::new();
        let mut seen: BTreeSet<CellRef> = BTreeSet::new();
        for k in 0..across {
            let at = if rows {
                map.cell_at(index, k)
            } else {
                map.cell_at(k, index)
            };
            let Some(cell) = at else {
                continue;
            };
            if !seen.insert(cell.cell.clone()) {
                continue;
            }
            let (start, end, span) = if rows {
                (cell.rect.top, cell.rect.bottom, cell.rowspan())
            } else {
                (cell.rect.left, cell.rect.right, cell.colspan())
            };
            if start < index {
                shrink.push((cell.cell.clone(), span - 1));
            } else if end > index + 1 {
                moved.push((cell.cell.clone(), lines[index + 1].clone(), span - 1));
            } else {
                drop_blocks.extend(cell.blocks.iter().copied());
            }
        }
        drop_blocks.sort_unstable();
        drop_blocks.dedup();

        self.grouped_cells(|d| {
            for (cell, span) in &shrink {
                d.write_cell_attr(id, cell, span_attr, AttrValue::Int(*span as i64))?;
            }
            for (cell, next, span) in &moved {
                d.write_cell_attr(id, cell, span_attr, AttrValue::Int(*span as i64))?;
                if rows {
                    d.move_cell(id, cell, Some(next), None)?;
                } else {
                    d.move_cell(id, cell, None, Some(next))?;
                }
            }
            for block in drop_blocks.into_iter().rev() {
                d.delete_block(block)?;
            }
            d.list_delete(&[name.as_str(), list_key], index)?;
            if !rows && d.object_get(&[name.as_str(), WIDTHS_KEY]).is_some() {
                d.object_delete(&[name.as_str(), WIDTHS_KEY, line])?;
            }
            Ok(())
        })
    }

    pub_for_internals_item! {
        /// prosemirror-tables' `fixTable` (`src/fixtables.ts:78-157`), the
        /// part of it a **deletion** leaves work for: after a delete that
        /// took some of a table's cells the grid has slots nothing is stored
        /// for, and this makes the table rectangular again. One undo entry;
        /// nothing at all when the grid has no such slot.
        ///
        /// The reference's table is positional — a row *is* a list of cells
        /// and the map works out which column each of them is in — so a
        /// cell a delete removed simply leaves its row shorter, and
        /// `fixTable` inserts the cells the row is missing, "using a
        /// heuristic for whether to add the cells at the start or end of the
        /// rows (if it looks like a 'bite' was taken out of the table, add
        /// cells at the start of the row after the bite. Otherwise add them
        /// at the end)". Here a cell names its column by id, so "the row is
        /// shorter" has to be said outright: **a row's stored cells, in
        /// document order, take consecutive columns**, after the new cells
        /// when those go at the start of the row and before them when they
        /// go at the end, each entry skipping the columns a cell above
        /// already covers. That is the same layout the reference's
        /// `TableMap` derives from the row's children.
        ///
        /// Two things the reference gets from its tree and this has to do:
        /// a **row** with no stored cell anywhere in it is removed (in the
        /// reference the `<tr>` was inside the deleted range and went with
        /// it), and so is a **column** no row has a cell in (a table's width
        /// is the widest row it has). A table with no cell left is removed
        /// whole, side object and all.
        ///
        /// Each new cell takes the header role of the first stored cell of
        /// its row, which is the reference's `row.firstChild`'s `tableRole`.
        /// Spans are left alone: `collision`, `overlong_rowspan` and
        /// `colwidth mismatch` are repaired in the reference by writing the
        /// clamped value back, and this model never writes a derivation back
        /// (`SCHEMA.md` §10e).
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no table, and the store's error.
        fn fix_table(&mut self, id: &TableId) -> Result<()> {
            let map = self.map_of(id)?;
            let stored: Vec<CellRef> = map
                .grid_cells()
                .iter()
                .filter(|c| !c.phantom)
                .map(|c| c.cell.clone())
                .collect();
            if stored.is_empty() {
                return self.remove_table(id);
            }
            if map
                .problems()
                .iter()
                .all(|p| !matches!(p, Problem::Phantom { .. }))
            {
                return Ok(());
            }
            let held = |map: &TableMap, row: usize, col: usize| -> bool {
                map.slot(row, col)
                    .and_then(|key| map.cell(key))
                    .is_some_and(|cell| !cell.phantom)
            };
            let drop_rows: Vec<String> = (0..map.height())
                .filter(|&row| !(0..map.width()).any(|col| held(&map, row, col)))
                .map(|row| map.rows()[row].clone())
                .collect();
            let drop_cols: Vec<String> = (0..map.width())
                .filter(|&col| !(0..map.height()).any(|row| held(&map, row, col)))
                .map(|col| map.cols()[col].clone())
                .collect();
            drop(map);

            self.grouped_cells(|d| {
                for row in &drop_rows {
                    d.remove_row(id, row)?;
                }
                for col in &drop_cols {
                    d.remove_column(id, col)?;
                }
                d.pad_short_rows(id)
            })
        }
    }

    fn pad_short_rows(&mut self, id: &TableId) -> Result<()> {
        let map = self.map_of(id)?;
        let (height, width) = (map.height(), map.width());
        let held = |row: usize, col: usize| -> Option<&crate::model::tablemap::Cell> {
            map.slot(row, col)
                .and_then(|key| map.cell(key))
                .filter(|cell| !cell.phantom)
        };
        let add: Vec<usize> = (0..height)
            .map(|row| (0..width).filter(|&col| held(row, col).is_none()).count())
            .collect();
        let first = add.iter().position(|&n| n > 0);
        let last = add.iter().rposition(|&n| n > 0);
        let (Some(first), Some(last)) = (first, last) else {
            return Ok(());
        };
        let mut plan: Vec<(usize, Vec<CellRef>, bool)> = Vec::new();
        for (row, &missing) in add.iter().enumerate() {
            if missing == 0 {
                continue;
            }
            let mut own: Vec<&crate::model::tablemap::Cell> = (0..width)
                .filter_map(|col| held(row, col))
                .filter(|cell| cell.rect.top == row)
                .collect();
            own.sort_by_key(|cell| cell.blocks.first().copied().unwrap_or(usize::MAX));
            own.dedup_by_key(|cell| cell.cell.clone());
            let at_start = (row == 0 || first == row.saturating_sub(1)) && last == row;
            plan.push((row, own.iter().map(|c| c.cell.clone()).collect(), at_start));
        }
        let mut moves: Vec<(CellRef, String)> = Vec::new();
        let mut fresh: Vec<(usize, usize, bool)> = Vec::new();
        for (row, own, at_start) in &plan {
            let covered: Vec<bool> = (0..width)
                .map(|col| held(*row, col).is_some_and(|cell| cell.rect.top < *row))
                .collect();
            let header = own
                .first()
                .and_then(|key| map.cell(key))
                .is_some_and(|cell| cell.header);
            let mut entries: Vec<Option<CellRef>> = own.iter().cloned().map(Some).collect();
            let new = (0..add[*row]).map(|_| None);
            if *at_start {
                let mut start: Vec<Option<CellRef>> = new.collect();
                start.append(&mut entries);
                entries = start;
            } else {
                entries.extend(new);
            }
            let mut col = 0;
            for entry in entries {
                while col < width && covered[col] {
                    col += 1;
                }
                if col >= width {
                    break;
                }
                let span = entry
                    .as_ref()
                    .and_then(|key| map.cell(key))
                    .map_or(1, |cell| cell.colspan());
                match entry {
                    Some(key) => {
                        if map.cols()[col] != key.col {
                            moves.push((key, map.cols()[col].clone()));
                        }
                    }
                    None => fresh.push((*row, col, header)),
                }
                col += span;
            }
        }
        let index = |col: &str| map.col_index(col).unwrap_or(0);
        moves.sort_by_key(|(cell, col)| {
            let to = index(col);
            if to < index(&cell.col) {
                (0, to)
            } else {
                (1, usize::MAX - to)
            }
        });
        let moved: BTreeMap<&CellRef, usize> =
            moves.iter().map(|(cell, col)| (cell, index(col))).collect();
        let mut holds = vec![0u8; height * width];
        let mut fits = true;
        for cell in map.cells().filter(|c| !c.phantom && !c.rect.is_empty()) {
            let left = moved.get(&cell.cell).copied().unwrap_or(cell.rect.left);
            let right = left + cell.rect.width();
            fits &= right <= width;
            for row in cell.rect.top..cell.rect.bottom {
                for col in left..right.min(width) {
                    let slot = &mut holds[row * width + col];
                    *slot = slot.saturating_add(1);
                }
            }
        }
        for &(row, col, _) in &fresh {
            holds[row * width + col] = holds[row * width + col].saturating_add(1);
        }
        if !fits || holds.iter().any(|&n| n != 1) {
            drop(map);
            return self.fill_phantoms(id, CellRect::new(0, 0, width, height));
        }
        let rows: Vec<String> = map.rows().to_vec();
        let cols: Vec<String> = map.cols().to_vec();
        drop(map);

        self.grouped_cells(|d| {
            for (cell, col) in &moves {
                d.move_cell(id, cell, None, Some(col))?;
            }
            for (row, col, header) in &fresh {
                let map = d.map_of(id)?;
                let (pos, chain) = d.cell_place(&map, *row, *col);
                drop(map);
                let mut block = d.cell_block(&chain, id, &rows[*row], &cols[*col]);
                if *header {
                    block = block.with_attr(HEADER_ATTR, true);
                }
                d.open_block_at(pos, block)?;
            }
            Ok(())
        })
    }

    pub(crate) fn fill_phantoms(&mut self, id: &TableId, rect: CellRect) -> Result<()> {
        let map = self.map_of(id)?;
        let mut make: Vec<(usize, Block)> = Vec::new();
        for row in rect.top..rect.bottom.min(map.height()) {
            for col in rect.left..rect.right.min(map.width()) {
                let Some(cell) = map.cell_at(row, col).filter(|cell| cell.phantom) else {
                    continue;
                };
                let (pos, chain) = self.cell_place(&map, row, col);
                let mut block = self.cell_block(&chain, id, &map.rows()[row], &map.cols()[col]);
                if cell.header {
                    block = block.with_attr(HEADER_ATTR, true);
                }
                make.push((pos, block));
            }
        }
        drop(map);
        if make.is_empty() {
            return Ok(());
        }
        self.grouped_cells(|d| d.open_cells(make))
    }

    pub_for_internals_item! {
        /// Merge every cell of the rectangle spanning `anchor` and `head`
        /// into the rectangle's top-left cell. One undo entry; answers the
        /// surviving cell.
        ///
        /// Refused when a cell crosses the rectangle's edge
        /// (prosemirror-tables' `cellsOverlapRectangle`) or when the
        /// rectangle is one cell.
        ///
        /// The content is **moved**, as `mergeCells` moves it: the rectangle
        /// is read row by row, each cell once, and the content of every cell
        /// after the top-left one that is not empty goes, block by block, to
        /// the end of the survivor's, or replaces the survivor's own when
        /// that is empty. A cell is empty when it holds one text block with
        /// no text and no wrapper (`isEmpty`); an empty cell's block goes. So
        /// a merged cell's blocks follow one another in the text, as one
        /// cell's do, and caret motion and joins treat them as one cell.
        ///
        /// A block that already stands right after the survivor's content
        /// only changes cell. Any other is written anew there, its text with
        /// every mark it carried, an annotation's and an atom's included, so
        /// the instances in it are the same ones, and is taken from where it
        /// stood: what a peer types into it concurrently is not carried
        /// along, and lands where the old copy stood.
        ///
        /// The merged cell keeps the top-left cell's role, as `mergeCells`
        /// keeps that cell's node and only replaces its content: whichever
        /// block now starts the cell takes the survivor's header flag.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, [`ModelError::BadTableEdit`] as above, and the store's
        /// error.
        #[cfg_attr(
            feature = "internals",
            expect(
                clippy::missing_panics_doc,
                reason = "the expects state invariants of the table map; no argument reaches them"
            )
        )]
        fn merge_cells(
            &mut self,
            id: &TableId,
            anchor: &CellRef,
            head: &CellRef,
        ) -> Result<CellRef> {
            let map = self.map_of(id)?;
            let rect = map
                .rect_between(anchor, head)
                .ok_or_else(|| ModelError::UnknownCell(format!("{anchor} or {head}")))?;
            if !map.rect_is_clean(rect) {
                return Err(ModelError::BadTableEdit(
                    "the selection cuts across a merged cell".into(),
                ));
            }
            let cells = map.cells_in_rect(rect);
            if cells.len() < 2 {
                return Err(ModelError::BadTableEdit(
                    "a merge needs more than one cell".into(),
                ));
            }
            let corner = map.cell_at(rect.top, rect.left).expect("in the grid");
            let survivor = corner.cell.clone();
            let header = corner.header;
            let replace_survivor = self.is_empty_cell(corner);
            let corner = CellRect::new(rect.left, rect.top, rect.left + 1, rect.top + 1);

            let mut emptied: Vec<usize> = Vec::new();
            let mut joining: Vec<usize> = Vec::new();
            for key in &cells {
                if key == &survivor {
                    continue;
                }
                let cell = map.cell(key).expect("in the rect");
                if self.is_empty_cell(cell) {
                    emptied.extend(&cell.blocks);
                } else {
                    joining.extend(&cell.blocks);
                }
            }
            emptied.sort_unstable();
            drop(map);

            self.grouped_cells(|d| {
                for &index in emptied.iter().rev() {
                    d.delete_block(index)?;
                }
                let joining: Vec<usize> = joining
                    .iter()
                    .map(|&index| index - emptied.iter().filter(|&&e| e < index).count())
                    .collect();
                d.join_cell(id, &survivor, corner, joining, replace_survivor)?;
                d.write_cell_attr(id, &survivor, HEADER_ATTR, AttrValue::Bool(header))?;
                d.write_cell_attr(
                    id,
                    &survivor,
                    ROWSPAN_ATTR,
                    AttrValue::Int(rect.height() as i64),
                )?;
                d.write_cell_attr(
                    id,
                    &survivor,
                    COLSPAN_ATTR,
                    AttrValue::Int(rect.width() as i64),
                )?;
                Ok(())
            })?;
            Ok(survivor)
        }
    }

    fn is_empty_cell(&self, cell: &crate::model::tablemap::Cell) -> bool {
        let [index] = cell.blocks[..] else {
            return false;
        };
        let Some(info) = self.block(index) else {
            return false;
        };
        let inside = self.schema.table_level(&info.block).map_or(0, |at| at + 1);
        info.text_range().is_empty()
            && info.block.parents.len() == inside
            && self
                .schema
                .block(&info.block.type_name)
                .is_some_and(|spec| {
                    spec.content == crate::model::schema::BlockContent::Text && spec.list.is_none()
                })
    }

    fn moved_block(&self, index: usize, into: &CellRef) -> Result<MovedBlock> {
        let info = self.block(index).ok_or(ModelError::UnknownBlock(index))?;
        let mut block = info.block.clone();
        block
            .attrs
            .insert(ROW_ATTR.to_owned(), into.row.as_str().into());
        block
            .attrs
            .insert(COL_ATTR.to_owned(), into.col.as_str().into());
        for key in [ROWSPAN_ATTR, COLSPAN_ATTR, HEADER_ATTR] {
            block.attrs.remove(key);
        }
        let range = info.text_range();
        Ok(MovedBlock {
            block,
            text: self.block_text(index).unwrap_or_default(),
            marks: (range.start..range.end)
                .map(|pos| self.store.marks_at(pos))
                .collect(),
        })
    }

    fn join_cell(
        &mut self,
        id: &TableId,
        cell: &CellRef,
        corner: CellRect,
        mut joining: Vec<usize>,
        replace: bool,
    ) -> Result<()> {
        let mut blocks = self
            .map_of(id)?
            .cell(cell)
            .map(|c| c.blocks.clone())
            .unwrap_or_default();
        if blocks.is_empty() {
            self.fill_phantoms(id, corner)?;
            blocks = self
                .map_of(id)?
                .cell(cell)
                .map(|c| c.blocks.clone())
                .unwrap_or_default();
            if let Some(&made) = blocks.first() {
                for index in &mut joining {
                    if *index >= made {
                        *index += 1;
                    }
                }
            }
        }
        let (Some(&(mut first)), Some(&(mut last))) = (blocks.first(), blocks.last()) else {
            return Err(ModelError::UnknownCell(format!("{cell} holds no block")));
        };
        for k in 0..joining.len() {
            let index = joining[k];
            let moved = self.moved_block(index, cell)?;
            if index == last + 1 {
                self.set_block_type(index, moved.block)?;
                last = index;
                continue;
            }
            self.delete_block(index)?;
            let back = |j: usize| if j > index { j - 1 } else { j };
            first = back(first);
            last = back(last);
            let at = last + 1;
            let pos = self
                .block(last)
                .ok_or(ModelError::UnknownBlock(last))?
                .range
                .end;
            self.split_block(pos, moved.block)?;
            if !moved.text.is_empty() {
                self.insert(pos + 1, &moved.text)?;
                self.set_stored_marks(pos + 1, &moved.marks)?;
            }
            for j in &mut joining[k + 1..] {
                let shifted = back(*j);
                *j = if shifted >= at { shifted + 1 } else { shifted };
            }
            last = at;
        }
        if replace && !joining.is_empty() {
            self.delete_block(first)?;
        }
        Ok(())
    }

    fn set_stored_marks(&mut self, start: usize, wanted: &[MarkSet]) -> Result<()> {
        let present: Vec<MarkSet> = (0..wanted.len())
            .map(|k| self.store.marks_at(start + k))
            .collect();
        let value = |set: &MarkSet, name: &str| set.get(name).filter(|v| !v.is_null()).cloned();
        let names: BTreeSet<String> = wanted
            .iter()
            .chain(&present)
            .flat_map(|set| set.keys().cloned())
            .collect();
        for name in &names {
            let mut k = 0;
            while k < wanted.len() {
                let want = value(&wanted[k], name);
                if want == value(&present[k], name) {
                    k += 1;
                    continue;
                }
                let mut end = k + 1;
                while end < wanted.len()
                    && value(&wanted[end], name) == want
                    && value(&present[end], name) != want
                {
                    end += 1;
                }
                let range = crate::model::range::Range::new(start + k, start + end);
                let set = want.clone();
                self.record(|d| d.p_mark(range, name, set))?;
                k = end;
            }
        }
        Ok(())
    }

    pub_for_internals_item! {
        /// Split a merged cell back into one cell per slot it covered, its
        /// content staying in the top-left one. One undo entry.
        ///
        /// prosemirror-tables' `splitCell`. Refused when the cell spans
        /// nothing.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, [`ModelError::BadTableEdit`] for a cell that spans nothing,
        /// and the store's error.
        fn split_cell(&mut self, id: &TableId, cell: &CellRef) -> Result<()> {
            let map = self.map_of(id)?;
            let info = map
                .cell(cell)
                .ok_or_else(|| ModelError::UnknownCell(cell.to_string()))?;
            if !info.is_merged() {
                return Err(ModelError::BadTableEdit(
                    "this cell spans one slot already".into(),
                ));
            }
            let rect = info.rect;
            let header = info.header;
            let mut make: Vec<(usize, Block)> = Vec::new();
            for row in rect.top..rect.bottom {
                for col in rect.left..rect.right {
                    if row == rect.top && col == rect.left {
                        continue;
                    }
                    let (pos, chain) = self.cell_place(&map, row, col);
                    let mut block = self.cell_block(&chain, id, &map.rows()[row], &map.cols()[col]);
                    if header {
                        block = block.with_attr(HEADER_ATTR, true);
                    }
                    make.push((pos, block));
                }
            }

            self.grouped_cells(|d| {
                d.write_cell_attr(id, cell, ROWSPAN_ATTR, AttrValue::Int(1))?;
                d.write_cell_attr(id, cell, COLSPAN_ATTR, AttrValue::Int(1))?;
                d.open_cells(make)
            })
        }
    }

    pub_for_internals_item! {
        /// Split a cell in two along a grid line that crosses it: the cell
        /// keeps its content and the span up to the line, and a fresh empty
        /// cell takes the rest. One undo entry.
        ///
        /// prosemirror-tables' `isolateHorizontal` and `isolateVertical`
        /// (`src/copypaste.ts:238-316`), which a paste over a rectangle of
        /// cells runs on each of the rectangle's four edges so that nothing
        /// it is about to write over reaches outside it.
        ///
        /// `at` is the index of the line: a **row** index for
        /// [`Axis::Horizontal`], a **column** index for [`Axis::Vertical`].
        /// Refused when the line does not cross the cell.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, [`ModelError::BadTableEdit`] for a line that does not cross
        /// the cell, and the store's error.
        fn divide_cell(
            &mut self,
            id: &TableId,
            cell: &CellRef,
            axis: Axis,
            at: usize,
        ) -> Result<()> {
            let map = self.map_of(id)?;
            let info = map
                .cell(cell)
                .ok_or_else(|| ModelError::UnknownCell(cell.to_string()))?;
            let rect = info.rect;
            let header = info.header;
            let crosses = match axis {
                Axis::Horizontal => at > rect.top && at < rect.bottom,
                Axis::Vertical => at > rect.left && at < rect.right,
            };
            if !crosses {
                return Err(ModelError::BadTableEdit(
                    "the line does not cross this cell".into(),
                ));
            }
            let (kept, rest, row, col) = match axis {
                Axis::Horizontal => (
                    (ROWSPAN_ATTR, at - rect.top),
                    (ROWSPAN_ATTR, rect.bottom - at),
                    at,
                    rect.left,
                ),
                Axis::Vertical => (
                    (COLSPAN_ATTR, at - rect.left),
                    (COLSPAN_ATTR, rect.right - at),
                    rect.top,
                    at,
                ),
            };
            let span_along = match axis {
                Axis::Horizontal => (COLSPAN_ATTR, rect.width()),
                Axis::Vertical => (ROWSPAN_ATTR, rect.height()),
            };
            let (pos, chain) = self.cell_place(&map, row, col);
            let row_id = map.rows()[row].clone();
            let col_id = map.cols()[col].clone();

            self.grouped_cells(|d| {
                d.write_cell_attr(id, cell, kept.0, AttrValue::Int(kept.1 as i64))?;
                let mut block = d.cell_block(&chain, id, &row_id, &col_id);
                if rest.1 > 1 {
                    block = block.with_attr(rest.0, rest.1 as i64);
                }
                if span_along.1 > 1 {
                    block = block.with_attr(span_along.0, span_along.1 as i64);
                }
                if header {
                    block = block.with_attr(HEADER_ATTR, true);
                }
                d.open_block_at(pos, block)?;
                Ok(())
            })
        }
    }

    pub_for_internals_item! {
        /// Set (or, with `None`, clear) a column's stored width.
        ///
        /// One value per column in the side object, not one per cell: two
        /// rows cannot disagree about a column's width here, which is the
        /// whole `colwidth mismatch` problem class prosemirror-tables has to
        /// repair.
        ///
        /// A width is kept between one pixel and `MAX_COLUMN_WIDTH`.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no
        /// table, [`ModelError::UnknownCell`] for a row, column
        /// or cell the table does not hold, and the store's error.
        fn set_column_width(&mut self, id: &TableId, col: &str, width: Option<i64>) -> Result<()> {
            let width = width.map(|width| width.clamp(1, MAX_COLUMN_WIDTH));
            let map = self.map_of(id)?;
            if map.col_index(col).is_none() {
                return Err(ModelError::UnknownCell(format!("column {col}")));
            }
            let name = id.object_name();
            let widths = [name.as_str(), WIDTHS_KEY];
            let held = self.object_get(&widths).is_some();
            self.grouped(|d| match width {
                Some(width) => {
                    if !held {
                        d.object_put_map(&widths)?;
                    }
                    d.object_put(&[name.as_str(), WIDTHS_KEY, col], width)
                }
                None if !held => Ok(()),
                None => d
                    .object_delete(&[name.as_str(), WIDTHS_KEY, col])
                    .map(|_| ()),
            })
        }
    }

    pub_for_internals_item! {
        /// Set one of a cell's own attributes -- [`HEADER_ATTR`],
        /// [`ROWSPAN_ATTR`] or [`COLSPAN_ATTR`] -- on its **first block**, the
        /// cell-start rule, as one undo entry.
        ///
        /// The rest of `CELL_ATTRS` are refused: `table`, `row` and `col`
        /// are the cell's identity, which only the table operations change
        /// (a cell given another `col` would leave the grid with its first
        /// block alone), and `colwidth` is never on a block in a document.
        ///
        /// A span is the cell's extent, so it must fit: the new extent stays
        /// inside the grid and covers no slot another stored cell holds, or
        /// the edit is refused ([`ModelError::BadTableEdit`]). The slots a
        /// smaller span gives up get empty cells of the cell's role, as
        /// [`Document::split_cell`] gives them. prosemirror-tables'
        /// `setCellAttr` writes any value and leaves its `fixTables` to cut
        /// back what does not fit, which in this model would be a stored
        /// span the grid clamps and `validate` reports.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownTable`] for an id with no table, [`ModelError::UnknownCell`] for a cell
        /// the table does not hold, [`ModelError::BadTableEdit`] for an attribute other than those
        /// three or a span that does not fit, and the store's error.
        fn set_cell_attr(
            &mut self,
            id: &TableId,
            cell: &CellRef,
            key: &str,
            value: impl Into<AttrValue>,
        ) -> Result<()> {
            let value = value.into();
            match key {
                HEADER_ATTR => self.write_cell_attr(id, cell, key, value),
                ROWSPAN_ATTR | COLSPAN_ATTR => self.set_cell_span(id, cell, key, value),
                _ => Err(ModelError::BadTableEdit(format!(
                    "{key:?} is not an attribute a cell is set: the table operations change a \
                     cell's table, row and column"
                ))),
            }
        }
    }

    fn set_cell_span(
        &mut self,
        id: &TableId,
        cell: &CellRef,
        key: &str,
        value: AttrValue,
    ) -> Result<()> {
        let refused = |why: &str| Err(ModelError::BadTableEdit(why.to_owned()));
        let Some(span) = value
            .as_int()
            .filter(|&n| n >= 1)
            .and_then(|n| usize::try_from(n).ok())
        else {
            return refused("a span is a whole number of at least one");
        };
        let map = self.map_of(id)?;
        let info = map
            .cell(cell)
            .ok_or_else(|| ModelError::UnknownCell(cell.to_string()))?;
        let rect = info.rect;
        if rect.is_empty() {
            return refused("the cell is not in the grid");
        }
        let header = info.header;
        let wanted = if key == ROWSPAN_ATTR {
            CellRect::new(
                rect.left,
                rect.top,
                rect.right,
                rect.top.saturating_add(span),
            )
        } else {
            CellRect::new(
                rect.left,
                rect.top,
                rect.left.saturating_add(span),
                rect.bottom,
            )
        };
        if wanted.bottom > map.height() || wanted.right > map.width() {
            return refused("the span reaches past the table");
        }
        let inside = |r: &CellRect, row: usize, col: usize| {
            (r.top..r.bottom).contains(&row) && (r.left..r.right).contains(&col)
        };
        for row in wanted.top..wanted.bottom {
            for col in wanted.left..wanted.right {
                if !inside(&rect, row, col)
                    && map.cell_at(row, col).is_some_and(|other| !other.phantom)
                {
                    return refused("the span reaches over another cell");
                }
            }
        }
        drop(map);

        self.grouped_cells(|d| {
            d.write_cell_attr(id, cell, key, AttrValue::Int(span as i64))?;
            let map = d.map_of(id)?;
            let mut make: Vec<(usize, Block)> = Vec::new();
            for row in rect.top..rect.bottom {
                for col in rect.left..rect.right {
                    if inside(&wanted, row, col) {
                        continue;
                    }
                    let (pos, chain) = d.cell_place(&map, row, col);
                    let mut block = d.cell_block(&chain, id, &map.rows()[row], &map.cols()[col]);
                    if header {
                        block = block.with_attr(HEADER_ATTR, true);
                    }
                    make.push((pos, block));
                }
            }
            drop(map);
            d.open_cells(make)
        })
    }

    fn grouped_cells<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let outer = std::mem::replace(&mut self.undo.whole_cells, true);
        let out = self.grouped(edit);
        self.undo.whole_cells = outer;
        out
    }

    pub(crate) fn axis_attr(&self, list: &ObjectId) -> Option<&'static str> {
        let path = self.store.path_of(list)?;
        let [.., (_, PathKey::Key(name)), (_, PathKey::Key(key))] = path.as_slice() else {
            return None;
        };
        TableId::parse(name)?;
        match key.as_str() {
            ROWS_KEY => Some(ROW_ATTR),
            COLS_KEY => Some(COL_ATTR),
            _ => None,
        }
    }

    pub(crate) fn cell_attr(&self, marker: &ObjectId, attr: &str) -> Option<String> {
        let Entry::Object(attrs, _) = self.store.get(marker, At::Key("attrs"))? else {
            return None;
        };
        match self.store.get(&attrs, At::Key(attr))? {
            Entry::Scalar(Scalar::Str(value)) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn separate_restored_copies(&mut self) {
        if self.undo.restored_axes.is_empty() {
            return;
        }
        let mut kept = Vec::new();
        let mut copies = Vec::new();
        for axis in std::mem::take(&mut self.undo.restored_axes) {
            let list = self.aliased_object(&axis.list);
            let element = self.aliased(&axis.element);
            let ids = self.store.list_ids(&list);
            let Some(index) = ids.iter().position(|id| *id == element) else {
                continue;
            };
            let twice = (0..ids.len()).any(|i| {
                i != index
                    && matches!(self.store.get(&list, At::Index(i)),
                        Some(Entry::Scalar(Scalar::Str(value))) if value == axis.value)
            });
            if twice {
                copies.push((list, index, axis));
            } else {
                kept.push(axis);
            }
        }
        self.undo.restored_axes = kept;
        if copies.is_empty() {
            return;
        }
        self.journal.clear();
        self.step_maps.clear();
        self.begin_edit();
        let mut written = Ok(());
        for (list, index, axis) in &copies {
            written = self.give_own_id(list, *index, axis);
            if written.is_err() {
                break;
            }
        }
        if written.is_ok() {
            self.commit_edit();
        } else {
            self.abandon_transaction();
            self.undo
                .restored_axes
                .extend(copies.into_iter().map(|(_, _, axis)| axis));
        }
        self.journal.clear();
        self.step_maps.clear();
    }

    fn give_own_id(&mut self, list: &ObjectId, index: usize, axis: &RestoredAxis) -> Result<()> {
        let Some(old) = self.store.list_ids(list).get(index).cloned() else {
            return Ok(());
        };
        let fresh = fresh_id();
        self.p_list_delete(list, index)?;
        self.p_list_insert(list, index, Scalar::Str(fresh.clone()))?;
        if let Some(Step::ListInsert { id, .. }) = self.journal.last() {
            let id = id.clone();
            self.alias(old.as_str(), id.as_str());
        }
        for marker in &axis.cells {
            let marker = self.aliased_object(marker);
            if self.cell_attr(&marker, axis.attr).as_ref() == Some(&axis.value)
                && let Some(Entry::Object(attrs, _)) = self.store.get(&marker, At::Key("attrs"))
            {
                self.p_put(&attrs, axis.attr, Scalar::Str(fresh.clone()))?;
            }
        }
        if axis.attr == COL_ATTR
            && let Some((table, _)) = self
                .store
                .path_of(list)
                .and_then(|path| path.last().cloned())
            && let Some(Entry::Object(widths, _)) = self.store.get(&table, At::Key(WIDTHS_KEY))
            && let Some(Entry::Scalar(width)) = self.store.get(&widths, At::Key(&axis.value))
        {
            self.p_put(&widths, &fresh, width)?;
        }
        Ok(())
    }

    fn write_cell_attr(
        &mut self,
        id: &TableId,
        cell: &CellRef,
        key: &str,
        value: AttrValue,
    ) -> Result<()> {
        let map = self.map_of(id)?;
        let info = map
            .cell(cell)
            .ok_or_else(|| ModelError::UnknownCell(cell.to_string()))?;
        let Some(&index) = info.blocks.first() else {
            return Err(ModelError::UnknownCell(format!("{cell} holds no block")));
        };
        let block = self
            .block(index)
            .ok_or(ModelError::UnknownBlock(index))?
            .block;
        let default = cell_attr_default(key);
        let mut wanted = block.clone();
        if Some(&value) == default.as_ref() {
            wanted.attrs.remove(key);
        } else {
            wanted.attrs.insert(key.to_owned(), value);
        }
        if wanted == block {
            return Ok(());
        }
        self.set_block_type(index, wanted)
    }

    fn move_cell(
        &mut self,
        id: &TableId,
        cell: &CellRef,
        row: Option<&str>,
        col: Option<&str>,
    ) -> Result<()> {
        let map = self.map_of(id)?;
        let blocks = map
            .cell(cell)
            .map(|c| c.blocks.clone())
            .ok_or_else(|| ModelError::UnknownCell(cell.to_string()))?;
        for index in blocks {
            let mut block = self
                .block(index)
                .ok_or(ModelError::UnknownBlock(index))?
                .block;
            if let Some(row) = row {
                block.attrs.insert(ROW_ATTR.to_owned(), row.into());
            }
            if let Some(col) = col {
                block.attrs.insert(COL_ATTR.to_owned(), col.into());
            }
            if index
                != map
                    .cell(cell)
                    .and_then(|c| c.blocks.first().copied())
                    .unwrap_or(index)
            {
                block.set_spans(1, 1);
            }
            self.set_block_type(index, block)?;
        }
        Ok(())
    }
}

fn reference_axis(at: usize, extent: usize, is_header: impl Fn(usize) -> bool) -> Option<isize> {
    if extent == 0 {
        return None;
    }
    let reference: isize = if at > 0 { -1 } else { 0 };
    if is_header(at.saturating_add_signed(reference)) {
        if at == 0 || at == extent {
            return None;
        }
        return Some(0);
    }
    Some(reference)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::blocks::Block;
    use crate::model::builtin;

    #[test]
    fn cell_attrs_read_back_with_their_defaults() {
        let block = Block::new(builtin::PARAGRAPH)
            .within(builtin::TABLE)
            .with_attr(TABLE_ATTR, "t1")
            .with_attr(ROW_ATTR, "r1")
            .with_attr(COL_ATTR, "c1");
        assert!(block.is_cell());
        assert_eq!(block.cell_table(), Some("t1"));
        assert_eq!(block.cell_row(), Some("r1"));
        assert_eq!(block.cell_col(), Some("c1"));
        assert_eq!(block.cell_rowspan(), 1);
        assert_eq!(block.cell_colspan(), 1);
        assert!(!block.cell_header());
        let plain = block.clone().without_cell_attrs();
        assert!(!plain.is_cell());
        assert_eq!(plain.parents, vec![builtin::TABLE.to_owned()]);
    }

    #[test]
    fn every_cell_attr_has_a_spec_and_nothing_else_does() {
        for key in CELL_ATTRS {
            assert!(is_cell_attr(key));
            assert!(cell_attr_spec(key).is_some(), "{key}");
        }
        assert!(!is_cell_attr("level"));
        assert!(cell_attr_spec("level").is_none());
    }
}
