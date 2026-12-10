use std::collections::BTreeMap;

use crate::model::tablemap::{Axis, CellRect, CellRef};
use crate::model::{Block, Result, TableId};

use crate::engine::clipboard::{FragmentAnnotation, FragmentBlock, FragmentContainer};
use crate::engine::command::CommandStep;
use crate::engine::editor::Editor;
use crate::engine::paste::Fit;
use crate::engine::selection::{CellSelection, Selection};

#[derive(Clone, Debug)]
pub(crate) struct PastedCell {
    rowspan: usize,
    colspan: usize,
    header: bool,
    width: Option<i64>,
    blocks: Vec<FragmentBlock>,
    open: bool,
}

impl PastedCell {
    fn empty() -> PastedCell {
        PastedCell {
            rowspan: 1,
            colspan: 1,
            header: false,
            width: None,
            blocks: Vec::new(),
            open: false,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Area {
    width: usize,
    height: usize,
    rows: Vec<Vec<PastedCell>>,
}

pub(crate) fn pasted_cells(blocks: &[FragmentBlock], table_container: &str) -> Option<Area> {
    let table = blocks.first()?.block.cell_table()?;
    if !blocks
        .iter()
        .all(|b| b.block.is_cell() && b.block.cell_table() == Some(table))
    {
        return None;
    }
    let mut stored: Vec<crate::model::tablemap::StoredCell> = Vec::new();
    let mut contents: Vec<FragmentBlock> = Vec::new();
    let mut widths: Vec<Option<i64>> = Vec::new();
    for b in blocks {
        let (Some(row), Some(col)) = (b.block.cell_row(), b.block.cell_col()) else {
            continue;
        };
        stored.push(crate::model::tablemap::StoredCell {
            row: row.to_owned(),
            col: col.to_owned(),
            rowspan: b.block.cell_rowspan(),
            colspan: b.block.cell_colspan(),
            header: b.block.cell_header(),
            blocks: vec![contents.len()],
        });
        let mut content = b.clone();
        content.block = content.block.without_cell_attrs();
        let inside = content
            .block
            .parents
            .iter()
            .position(|name| name == table_container)
            .map_or(0, |i| i + 1);
        content.block.parents = content.block.parents[inside..].to_vec();
        contents.push(content);
        widths.push(b.block.int_attr(crate::model::tables::WIDTH_ATTR));
    }
    if stored.is_empty() {
        return None;
    }
    let grid = crate::model::tablemap::place_cells(&stored, crate::model::MAX_TABLE_CELLS)?;
    let mut by_row: Vec<Vec<(usize, PastedCell)>> = vec![Vec::new(); grid.height()];
    for cell in grid.cells {
        by_row[cell.row].push((
            cell.col,
            PastedCell {
                rowspan: cell.rowspan,
                colspan: cell.colspan,
                header: cell.header,
                width: cell.blocks.first().and_then(|&i| widths[i]),
                open: false,
                blocks: cell.blocks.iter().map(|&i| contents[i].clone()).collect(),
            },
        ));
    }
    let rows: Vec<Vec<PastedCell>> = by_row
        .into_iter()
        .map(|mut row| {
            row.sort_by_key(|(c, _)| *c);
            row.into_iter().map(|(_, cell)| cell).collect()
        })
        .collect();
    Some(ensure_rectangular(rows))
}

fn ensure_rectangular(mut rows: Vec<Vec<PastedCell>>) -> Area {
    let mut widths: Vec<usize> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        for cell in row.iter().rev() {
            for r in i..i + cell.rowspan {
                while widths.len() <= r {
                    widths.push(0);
                }
                widths[r] += cell.colspan;
            }
        }
    }
    let width = widths.iter().copied().max().unwrap_or(0);
    for (r, have) in widths.iter().copied().enumerate() {
        while rows.len() <= r {
            rows.push(Vec::new());
        }
        for _ in have..width {
            rows[r].push(PastedCell::empty());
        }
    }
    Area {
        height: rows.len(),
        width,
        rows,
    }
}

pub(crate) fn clip_cells(area: Area, new_width: usize, new_height: usize) -> Area {
    let Area {
        mut width,
        mut height,
        mut rows,
    } = area;
    if width != new_width {
        let mut added: BTreeMap<usize, usize> = BTreeMap::new();
        let mut out: Vec<Vec<PastedCell>> = Vec::new();
        for (row, source) in rows.iter().enumerate() {
            let mut cells: Vec<PastedCell> = Vec::new();
            if source.is_empty() {
                out.push(cells);
                continue;
            }
            let mut col = added.get(&row).copied().unwrap_or(0);
            let mut i = 0;
            while col < new_width {
                let mut cell = source[i % source.len()].clone();
                if col + cell.colspan > new_width {
                    cell.colspan = new_width - col;
                }
                for j in 1..cell.rowspan {
                    *added.entry(row + j).or_default() += cell.colspan;
                }
                col += cell.colspan;
                cells.push(cell);
                i += 1;
            }
            out.push(cells);
        }
        rows = out;
        width = new_width;
    }
    if height != new_height {
        let mut out: Vec<Vec<PastedCell>> = Vec::new();
        for row in 0..new_height {
            let source = &rows[row % height.max(1)];
            let mut cells: Vec<PastedCell> = Vec::new();
            for cell in source {
                let mut cell = cell.clone();
                if row + cell.rowspan > new_height {
                    cell.rowspan = new_height.saturating_sub(cell.rowspan).max(1);
                }
                cells.push(cell);
            }
            out.push(cells);
        }
        rows = out;
        height = new_height;
    }
    Area {
        width,
        height,
        rows,
    }
}

impl Editor {
    pub(crate) fn paste_into_grid(
        &mut self,
        blocks: &[FragmentBlock],
        annotations: &[FragmentAnnotation],
        containers: &[FragmentContainer],
    ) -> Result<Option<CommandStep>> {
        if !self.config.tables {
            return Ok(None);
        }
        let container = self
            .doc
            .schema()
            .blocks()
            .find(|spec| spec.table)
            .map(|spec| spec.name.clone())
            .unwrap_or_default();
        let cells = pasted_cells(blocks, &container);
        if let Some(selection) = self.cell_selection().cloned() {
            let Some(map) = self.doc.table(&selection.table) else {
                return Ok(None);
            };
            let Some(rect) = selection.rect(&map) else {
                return Ok(None);
            };
            let area = cells.unwrap_or_else(|| Area {
                width: 1,
                height: 1,
                rows: vec![vec![PastedCell {
                    rowspan: 1,
                    colspan: 1,
                    header: false,
                    width: None,
                    open: true,
                    blocks: blocks.to_vec(),
                }]],
            });
            let area = clip_cells(area, rect.width(), rect.height());
            self.insert_cells(
                &selection.table,
                rect.top,
                rect.left,
                area,
                annotations,
                containers,
            )?;
            return Ok(Some(CommandStep::scroll()));
        }
        let Some(area) = cells else {
            return Ok(None);
        };
        let block = self.caret_block(self.selection.head()).block;
        let (Some(table), Some(row), Some(col)) =
            (block.cell_table(), block.cell_row(), block.cell_col())
        else {
            return Ok(None);
        };
        let (table, cell) = (
            TableId::from_string(table),
            CellRef::new(row.to_owned(), col.to_owned()),
        );
        let Some(map) = self.doc.table(&table) else {
            return Ok(None);
        };
        let Some(rect) = map.find_cell(&cell) else {
            return Ok(None);
        };
        let grown = (rect.left + area.width)
            .max(map.width())
            .saturating_mul((rect.top + area.height).max(map.height()));
        if grown > crate::model::MAX_TABLE_CELLS {
            return Ok(None);
        }
        self.insert_cells(&table, rect.top, rect.left, area, annotations, containers)?;
        Ok(Some(CommandStep::scroll()))
    }

    fn insert_cells(
        &mut self,
        table: &TableId,
        top: usize,
        left: usize,
        area: Area,
        annotations: &[FragmentAnnotation],
        containers: &[FragmentContainer],
    ) -> Result<()> {
        let right = left + area.width;
        let bottom = top + area.height;
        if area.width == 0 || area.height == 0 {
            return Ok(());
        }
        let placed = self.placements(&area, top, left);
        self.grow_table(table, right, bottom)?;
        for at in [top, bottom] {
            self.isolate(table, Axis::Horizontal, at, left, right)?;
        }
        for at in [left, right] {
            self.isolate(table, Axis::Vertical, at, top, bottom)?;
        }
        while let Some(map) = self.doc.table(table) {
            let merged = map
                .grid_cells()
                .into_iter()
                .filter(|c| !c.phantom && c.is_merged())
                .find(|c| {
                    c.rect.top < bottom
                        && c.rect.bottom > top
                        && c.rect.left < right
                        && c.rect.right > left
                })
                .map(|c| c.cell.clone());
            match merged {
                Some(cell) => self.doc.split_cell(table, &cell)?,
                None => break,
            }
        }
        self.doc
            .fill_phantoms(table, CellRect::new(left, top, right, bottom))?;
        let mut widths: BTreeMap<usize, Option<i64>> = BTreeMap::new();
        for (_, col, cell) in placed.iter().filter(|(_, _, cell)| cell.colspan == 1) {
            let width = widths.entry(*col).or_default();
            if width.is_none() {
                *width = cell.width;
            }
        }
        for (row, col, cell) in placed {
            self.write_cell(table, row, col, &cell, annotations, containers)?;
        }
        let Some(map) = self.doc.table(table) else {
            return Ok(());
        };
        for (col, width) in widths {
            if let Some(id) = map.cols().get(col) {
                self.doc.set_column_width(table, id, width)?;
            }
        }
        let (Some(anchor), Some(head)) = (
            map.slot(top, left).cloned(),
            map.slot(bottom - 1, right - 1).cloned(),
        ) else {
            return Ok(());
        };
        if let Some(cells) = CellSelection::between(&self.doc, table.clone(), anchor, head) {
            self.move_selection(Selection::Cells(cells));
        }
        Ok(())
    }

    fn placements(&self, area: &Area, top: usize, left: usize) -> Vec<(usize, usize, PastedCell)> {
        let mut taken = vec![vec![false; area.width]; area.height];
        let mut out = Vec::new();
        for (r, row) in area.rows.iter().enumerate().take(area.height) {
            let mut col = 0;
            for cell in row {
                while col < area.width && taken[r][col] {
                    col += 1;
                }
                if col >= area.width {
                    break;
                }
                let mut cell = cell.clone();
                let free = (col..area.width).take_while(|&c| !taken[r][c]).count();
                cell.colspan = cell.colspan.clamp(1, free);
                let cols = col..col + cell.colspan;
                let rows = (r..area.height)
                    .take_while(|&rr| cols.clone().all(|c| !taken[rr][c]))
                    .count();
                cell.rowspan = cell.rowspan.clamp(1, rows);
                for slots in &mut taken[r..r + cell.rowspan] {
                    for slot in &mut slots[cols.clone()] {
                        *slot = true;
                    }
                }
                out.push((top + r, left + col, cell.clone()));
                col += cell.colspan;
            }
        }
        out
    }

    fn grow_table(&mut self, table: &TableId, width: usize, height: usize) -> Result<()> {
        while self.doc.table(table).is_some_and(|map| map.width() < width) {
            let at = self.doc.table(table).expect("a table").width();
            self.doc.insert_column(table, at)?;
        }
        while self
            .doc
            .table(table)
            .is_some_and(|map| map.height() < height)
        {
            let at = self.doc.table(table).expect("a table").height();
            self.doc.insert_row(table, at)?;
        }
        Ok(())
    }

    fn isolate(
        &mut self,
        table: &TableId,
        axis: Axis,
        at: usize,
        from: usize,
        to: usize,
    ) -> Result<()> {
        loop {
            let Some(map) = self.doc.table(table) else {
                return Ok(());
            };
            let bound = match axis {
                Axis::Horizontal => map.height(),
                Axis::Vertical => map.width(),
            };
            if at == 0 || at >= bound {
                return Ok(());
            }
            let crossing = (from..to).find_map(|n| {
                let (row, col) = match axis {
                    Axis::Horizontal => (at, n),
                    Axis::Vertical => (n, at),
                };
                let here = map.slot(row, col)?;
                let before = match axis {
                    Axis::Horizontal => map.slot(row - 1, col)?,
                    Axis::Vertical => map.slot(row, col - 1)?,
                };
                (here == before).then(|| here.clone())
            });
            match crossing {
                Some(cell) => self.doc.divide_cell(table, &cell, axis, at)?,
                None => return Ok(()),
            }
        }
    }

    fn write_cell(
        &mut self,
        table: &TableId,
        row: usize,
        col: usize,
        cell: &PastedCell,
        annotations: &[FragmentAnnotation],
        containers: &[FragmentContainer],
    ) -> Result<()> {
        let Some(map) = self.doc.table(table) else {
            return Ok(());
        };
        let Some(key) = map.slot(row, col).cloned() else {
            return Ok(());
        };
        let rect = CellRect::new(col, row, col + cell.colspan, row + cell.rowspan);
        let keys: Vec<CellRef> = map.cells_in_rect(rect);
        self.empty_cells(table, &keys)?;
        let key = if keys.len() > 1 {
            let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
                return Ok(());
            };
            self.doc.merge_cells(table, first, last)?
        } else {
            key
        };
        self.doc
            .set_cell_attr(table, &key, crate::model::HEADER_ATTR, cell.header)?;
        let content = match cell.blocks.split_first() {
            Some((first, rest)) if cell.open && !rest.is_empty() && first.is_empty() => rest,
            _ => &cell.blocks[..],
        };
        if content.is_empty() {
            return Ok(());
        }
        let Some(map) = self.doc.table(table) else {
            return Ok(());
        };
        let Some(index) = map.cell(&key).and_then(|c| c.blocks.first().copied()) else {
            return Ok(());
        };
        let wanted = self.cell_opening(&content[0].block, index);
        if let Some(wanted) = wanted {
            self.retype_block(index, wanted)?;
        }
        let Some(info) = self.doc.block(index) else {
            return Ok(());
        };
        let pos = info.range.start + 1;
        self.paste_typed_content(pos, content, annotations, containers, false, Fit::Slice)?;
        Ok(())
    }

    fn cell_opening(&self, first: &Block, index: usize) -> Option<Block> {
        let schema = self.doc.schema();
        let info = self.doc.block(index)?;
        let wanted = if crate::engine::blocks::is_list_item(schema, first)
            || !self.config.allows_block(first)
        {
            crate::engine::blocks::default_block(schema)
        } else {
            {
                let mut block = Block::new(first.type_name.clone());
                block.attrs = first.attrs.clone();
                block
            }
        };
        let wanted = crate::engine::blocks::keep_cell(schema, &info.block, wanted);
        (wanted != info.block).then_some(wanted)
    }

    fn empty_cells(&mut self, table: &TableId, keys: &[CellRef]) -> Result<()> {
        let Some(map) = self.doc.table(table) else {
            return Ok(());
        };
        let mut work: Vec<(usize, bool)> = Vec::new();
        for key in keys {
            let Some(cell) = map.cell(key) else { continue };
            for (n, &index) in cell.blocks.iter().enumerate() {
                work.push((index, n == 0));
            }
        }
        work.sort_unstable_by_key(|(index, _)| std::cmp::Reverse(*index));
        for (index, first) in work {
            let Some(info) = self.doc.block(index) else {
                continue;
            };
            if !first {
                self.doc.delete(info.range)?;
                continue;
            }
            if !info.text_range().is_empty() {
                self.doc.delete(info.text_range())?;
            }
        }
        Ok(())
    }
}
