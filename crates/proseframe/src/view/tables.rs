use std::sync::Arc;

use crate::model::TableId;
use crate::model::tablemap::{Cell, CellRect, TableMap};

use crate::view::layout::Rect;
use crate::view::typography::TableStyle;

crate::model::pub_for_internals_item! {
    /// Grab room on each side of a column boundary, so the divider can be
    /// caught without pixel-hunting. gpui-kit's `HANDLE_PADDING`; the band is
    /// twice this wide and symmetric about the boundary, which is also
    /// prosemirror-tables' `handleWidth` on each side of the cell edge.
    pub const HANDLE_GRAB: f32 = 4.0;
}

/// Where one table's grid sits in document space.
///
/// Columns and rows are edge lists: `col_x` has `map.width() + 1` entries
/// and `row_y` has `map.height() + 1`, both relative to `(x, y)`, so a
/// slot's box is the rectangle between two consecutive pairs and a
/// merged cell's box is the rectangle between the pairs its grid
/// rectangle names. Every box includes the hairline between it and its
/// neighbor: the borders are collapsed, as `border-collapse: collapse`
/// draws them, so no column is ever a pixel out from another row's.
#[derive(Clone, Debug)]
pub struct TableBox {
    /// The table's id.
    pub id: TableId,
    /// Its grid.
    pub map: Arc<TableMap>,
    /// The cells of the grid, row-major by origin, each once.
    ///
    /// [`TableMap::grid_cells`] derives this by walking the slot map
    /// through a `BTreeSet` of cell ids, which for a thousand cells is
    /// thousands of string clones. The placement pass and the paint pass
    /// both want it every frame, so it is derived once per grid change
    /// and kept here.
    pub cells: Vec<Cell>,
    /// Document-space left edge of the table's frame.
    pub x: f32,
    /// Document-space top edge of the table's frame.
    pub y: f32,
    /// Column edges relative to [`TableBox::x`], ascending,
    /// `map.width() + 1` entries.
    pub col_x: Vec<f32>,
    /// Row edges relative to [`TableBox::y`], ascending,
    /// `map.height() + 1` entries.
    pub row_y: Vec<f32>,
    /// Space below the table before the next block.
    pub gap_after: f32,
    /// The lines' widths, from the typography the table was laid out
    /// with.
    pub style: TableStyle,
    /// Every block of every cell is hidden ([`crate::engine::hidden`]):
    /// the table takes no room, no gap below it, and draws nothing.
    pub hidden: bool,
}

impl TableBox {
    pub(crate) fn first_block(&self) -> Option<usize> {
        self.cells
            .iter()
            .filter_map(|cell| cell.blocks.first().copied())
            .min()
    }

    /// Total width of the frame.
    pub fn width(&self) -> f32 {
        self.col_x.last().copied().unwrap_or(0.0)
    }

    /// Height of the frame, the gap below it excluded.
    pub fn height(&self) -> f32 {
        self.row_y.last().copied().unwrap_or(0.0)
    }

    /// Height of the whole stack item: the frame plus the gap below it.
    pub fn stack_height(&self) -> f32 {
        if self.hidden {
            return 0.0;
        }
        self.height() + self.gap_after
    }

    /// The frame's box in document space.
    pub fn bounds(&self) -> Rect {
        Rect::new(self.x, self.y, self.width(), self.height())
    }

    /// The document-space box of a grid rectangle (a slot, a merged
    /// cell, or the hull of a cell selection). `None` when the rectangle
    /// is empty or reaches outside the grid.
    pub fn rect_bounds(&self, rect: CellRect) -> Option<Rect> {
        if rect.is_empty()
            || rect.right > self.col_x.len().saturating_sub(1)
            || rect.bottom > self.row_y.len().saturating_sub(1)
        {
            return None;
        }
        let x0 = self.col_x[rect.left];
        let x1 = self.col_x[rect.right];
        let y0 = self.row_y[rect.top];
        let y1 = self.row_y[rect.bottom];
        Some(Rect::new(self.x + x0, self.y + y0, x1 - x0, y1 - y0))
    }

    /// One cell by identity, orphans included.
    pub fn cell(&self, cell: &crate::model::tablemap::CellRef) -> Option<&Cell> {
        self.map.cell(cell)
    }

    /// The document-space box of one cell, spans included.
    pub fn cell_bounds(&self, cell: &Cell) -> Option<Rect> {
        self.rect_bounds(cell.rect)
    }

    /// The box of the slot at `(row, col)`, ignoring what covers it.
    pub fn slot_bounds(&self, row: usize, col: usize) -> Option<Rect> {
        self.rect_bounds(CellRect::slot(row, col))
    }

    /// The column a document-space x falls in, clamped to the first and
    /// last: what a drag that leaves the table sideways wants.
    ///
    /// `None` when the table has no column to name — a zero-sized table
    /// (its row and column lists are empty), whose edge list is the
    /// single edge an empty axis has. Every other table has
    /// `width() + 1 >= 2` edges.
    pub fn column_at(&self, x: f32) -> Option<usize> {
        let local = x - self.x;
        let last = self.col_x.len().checked_sub(2)?;
        for col in 0..=last {
            if local < self.col_x[col + 1] {
                return Some(col);
            }
        }
        Some(last)
    }

    /// The row a document-space y falls in, clamped to the first and
    /// last. `None` for a zero-sized table, as
    /// [`column_at`](Self::column_at).
    pub fn row_at(&self, y: f32) -> Option<usize> {
        let local = y - self.y;
        let last = self.row_y.len().checked_sub(2)?;
        for row in 0..=last {
            if local < self.row_y[row + 1] {
                return Some(row);
            }
        }
        Some(last)
    }

    /// True when a document-space point is inside the frame. A frame
    /// with no area holds no point: a zero-sized table draws nothing and
    /// stands nowhere (its `x` and `y` are never written), so the origin
    /// of the document is not "inside" it.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        let (width, height) = (self.width(), self.height());
        width > 0.0
            && height > 0.0
            && x >= self.x
            && x <= self.x + width
            && y >= self.y
            && y <= self.y + height
    }

    /// The column whose **right** edge a point is grabbing, if any.
    ///
    /// prosemirror-tables' `handleMouseMove` / `edgeCell`: a point within
    /// the handle width of a cell's left edge grabs the column *before*
    /// it, one within the handle width of the right edge grabs the
    /// column the cell ends in, and the table's own left edge grabs
    /// nothing (there is no column before it). The band is
    /// `HANDLE_GRAB` on each side of the boundary, gpui-kit's
    /// symmetric grab area.
    ///
    /// The last column's right edge **is** a handle, which is
    /// prosemirror-tables' `lastColumnResizable: true` default.
    pub fn column_edge_at(&self, x: f32, y: f32) -> Option<usize> {
        if y < self.y - HANDLE_GRAB || y > self.y + self.height() + HANDLE_GRAB {
            return None;
        }
        let local = x - self.x;
        (1..self.col_x.len())
            .filter(|edge| (local - self.col_x[*edge]).abs() <= HANDLE_GRAB)
            .min_by(|a, b| {
                (local - self.col_x[*a])
                    .abs()
                    .total_cmp(&(local - self.col_x[*b]).abs())
            })
            .map(|edge| edge - 1)
    }

    /// The hairline a resize drag paints at a column's right edge, over
    /// the table's whole height.
    pub fn column_edge_bounds(&self, col: usize) -> Option<Rect> {
        let edge = *self.col_x.get(col + 1)?;
        Some(Rect::new(
            self.x + edge - self.style.resize_handle_width * 0.5,
            self.y,
            self.style.resize_handle_width,
            self.height(),
        ))
    }

    /// What the view draws for the table itself, in document space:
    /// the header cells' washes, the hairlines between cells and the
    /// outer frame.
    ///
    /// Borders are **collapsed**: one hairline stands between two cells
    /// rather than one each, so a merged cell never leaves a stub of a
    /// line across its middle. The interior lines are every cell's own
    /// right and bottom edges (a phantom slot is a cell too, so every
    /// slot is covered exactly once), and the four sides of the frame
    /// are the rest.
    pub fn painting(&self) -> TablePainting {
        let mut painting = TablePainting {
            frame: self.bounds(),
            headers: Vec::new(),
            rules: Vec::new(),
        };
        let (w, h) = (self.width(), self.height());
        let border = self.style.border;
        for cell in &self.cells {
            let Some(bounds) = self.cell_bounds(cell) else {
                continue;
            };
            if cell.header {
                painting.headers.push(bounds);
            }
            let right = bounds.right() - self.x;
            if (right - w).abs() > 0.01 {
                painting.rules.push(Rect::new(
                    bounds.right() - border,
                    bounds.y,
                    border,
                    bounds.height,
                ));
            }
            let bottom = bounds.bottom() - self.y;
            if (bottom - h).abs() > 0.01 {
                painting.rules.push(Rect::new(
                    bounds.x,
                    bounds.bottom() - border,
                    bounds.width,
                    border,
                ));
            }
        }
        painting
    }

    /// The width column `col` currently has.
    pub fn column_width(&self, col: usize) -> f32 {
        match (self.col_x.get(col), self.col_x.get(col + 1)) {
            (Some(a), Some(b)) => b - a,
            _ => 0.0,
        }
    }
}

pub(crate) fn column_widths(
    map: &TableMap,
    available: f32,
    pinned: Option<&[f32]>,
    style: &TableStyle,
) -> Vec<f32> {
    let min = style.min_column_width;
    let n = map.width();
    if n == 0 {
        return Vec::new();
    }
    if let Some(pinned) = pinned.filter(|p| p.len() == n) {
        return pinned.iter().map(|w| w.max(min)).collect();
    }
    let mut widths: Vec<Option<f32>> = (0..n)
        .map(|col| {
            map.cols()
                .get(col)
                .and_then(|id| map.column_width(id))
                .map(|w| (w.min(crate::model::tables::MAX_COLUMN_WIDTH) as f32).max(min))
        })
        .collect();
    let fixed: f32 = widths.iter().flatten().sum();
    let unsized_count = widths.iter().filter(|w| w.is_none()).count();
    if unsized_count > 0 {
        let share = if available > fixed {
            ((available - fixed) / unsized_count as f32).max(min)
        } else {
            style.default_column_width
        };
        for w in widths.iter_mut() {
            if w.is_none() {
                *w = Some(share);
            }
        }
    }
    widths.into_iter().map(|w| w.unwrap_or(0.0)).collect()
}

pub(crate) fn column_edges(
    map: &TableMap,
    available: f32,
    pinned: Option<&[f32]>,
    style: &TableStyle,
) -> Vec<f32> {
    let widths = column_widths(map, available, pinned, style);
    let mut edges = Vec::with_capacity(widths.len() + 1);
    let mut x = 0.0;
    edges.push(0.0);
    for w in widths {
        x += w;
        edges.push(x);
    }
    edges
}

pub(crate) fn row_edges(
    rows: usize,
    cells: &[Cell],
    min_height: f32,
    mut height_of: impl FnMut(&Cell) -> Option<f32>,
) -> Vec<f32> {
    if rows == 0 {
        return vec![0.0];
    }
    let mut h = vec![min_height; rows];
    let mut spanning: Vec<(&Cell, f32)> = Vec::new();
    for cell in cells {
        let Some(height) = height_of(cell) else {
            continue;
        };
        if cell.rowspan() <= 1 {
            let row = cell.rect.top;
            if row < rows {
                h[row] = h[row].max(height);
            }
        } else {
            spanning.push((cell, height));
        }
    }
    spanning.sort_by_key(|(cell, _)| cell.rowspan());
    for (cell, height) in spanning {
        let top = cell.rect.top.min(rows);
        let bottom = cell.rect.bottom.min(rows);
        if top >= bottom {
            continue;
        }
        let covered: f32 = h[top..bottom].iter().sum();
        if height > covered {
            let extra = (height - covered) / (bottom - top) as f32;
            for row in h[top..bottom].iter_mut() {
                *row += extra;
            }
        }
    }
    let mut edges = Vec::with_capacity(rows + 1);
    let mut y = 0.0;
    edges.push(0.0);
    for height in h {
        y += height;
        edges.push(y);
    }
    edges
}

/// What the view draws for a table's own box, in document space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TablePainting {
    /// The table's outer frame.
    pub frame: Rect,
    /// One box per header cell, filled with
    /// [`crate::view::Theme::table_header_background`].
    pub headers: Vec<Rect>,
    /// The hairlines between cells, in
    /// [`crate::view::Theme::table_border`].
    pub rules: Vec<Rect>,
}
