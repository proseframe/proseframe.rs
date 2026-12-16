use crate::engine::drawn::TextEnd;
use crate::engine::{Command, Editor, Granularity, Outcome, Selection, TextUnit};
use crate::model::tablemap::CellRef;
use crate::model::{Cursor, Range, Result, TableId};

use crate::view::layout::{Affinity, DocumentLayout, Rect};
use crate::view::shaper::Shaper;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DragMode {
    Character,
    Word,
    Paragraph,
}

impl DragMode {
    fn unit(self) -> Option<TextUnit> {
        match self {
            DragMode::Character => None,
            DragMode::Word => Some(TextUnit::Word),
            DragMode::Paragraph => Some(TextUnit::Block),
        }
    }

    pub(crate) fn for_click_count(count: usize) -> DragMode {
        match count {
            0 | 1 => DragMode::Character,
            2 => DragMode::Word,
            _ => DragMode::Paragraph,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Held {
    pos: usize,
    cursor: Option<Cursor>,
}

impl Held {
    fn new(editor: &Editor, pos: usize) -> Held {
        Held {
            pos,
            cursor: editor.document().cursor_at(pos).ok(),
        }
    }

    fn get(&self, editor: &Editor) -> usize {
        let doc = editor.document();
        self.cursor
            .as_ref()
            .and_then(|cursor| doc.position(cursor).ok())
            .unwrap_or(self.pos)
            .min(doc.len())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct HeldRange {
    start: Held,
    last: Option<Held>,
    inner: (usize, usize),
}

impl HeldRange {
    fn new(editor: &Editor, range: Range) -> HeldRange {
        HeldRange::of_ends(editor, TextEnd::at(range.start), TextEnd::at(range.end))
    }

    fn of_ends(editor: &Editor, from: TextEnd, to: TextEnd) -> HeldRange {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        HeldRange {
            start: Held::new(editor, from.pos),
            last: (to.pos > from.pos).then(|| Held::new(editor, to.pos - 1)),
            inner: (from.inner, to.inner),
        }
    }

    fn get(&self, editor: &Editor) -> Range {
        let start = self.start.get(editor);
        let end = self
            .last
            .as_ref()
            .map_or(start, |last| (last.get(editor) + 1).max(start));
        Range::new(start, end)
    }

    fn ends(&self, editor: &Editor) -> (TextEnd, TextEnd) {
        let range = self.get(editor);
        let drawn = editor.drawn();
        (
            drawn.clamp(TextEnd::new(range.start, self.inner.0)),
            drawn.clamp(TextEnd::new(range.end, self.inner.1)),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Drag {
    mode: DragMode,
    origin: HeldRange,
}

#[derive(Clone, Debug, PartialEq)]
struct CellDrag {
    table: TableId,
    anchor: CellRef,
    anchor_pos: Held,
    head: Option<CellRef>,
}

impl CellDrag {
    fn pressed(editor: &Editor, (table, anchor): (TableId, CellRef), pos: usize) -> CellDrag {
        CellDrag {
            table,
            anchor,
            anchor_pos: Held::new(editor, pos),
            head: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct LeafPress {
    pos: Held,
    point: (f32, f32),
}

pub(crate) const CLICK_SLOP: f32 = 4.0;

/// A column-resize drag in progress.
///
/// prosemirror-tables' `columnresizing.ts`: the width is previewed in
/// the layout while the button is down
/// ([`DocumentLayout::set_column_width_preview`], its
/// `displayColumnWidth`) and written to the document once, on release
/// (`updateColumnWidth`), so the whole drag is one undo entry rather
/// than one per pixel.
///
/// **The rule the drag obeys**: dragging an edge by `d` moves *that*
/// edge by `d`. The column to its left changes by `d`, every other column
/// keeps the width it had on screen, and the table's own width changes
/// by `d`. What the drag previews is exactly what is written at release.
///
/// That is why [`ColumnResize::widths`] exists. A column with no stored
/// width shares what the sized columns leave, so giving *one* column a
/// width — which is all prosemirror-tables' `updateColumnWidth` writes —
/// only redistributes the rest: on a fresh table the dragged edge would
/// stay where it is and the other columns would move instead. So the drag
/// holds the width every column had on screen when it began and previews
/// the whole vector, and a release that had to pin them writes them all,
/// as **one** undo entry.
#[derive(Clone, Debug, PartialEq)]
pub struct ColumnResize {
    /// The table being resized.
    pub table: TableId,
    /// The column whose **right** edge is being dragged.
    pub column: usize,
    /// Document-space x where the drag started.
    pub start_x: f32,
    /// The column's width then.
    pub start_width: f32,
    /// The width currently previewed.
    pub width: f32,
    /// One width per column: what every column had on screen when the
    /// drag began, rounded to whole pixels, with `column`'s replaced by
    /// [`ColumnResize::width`]. Whole pixels because that is what the
    /// document stores, so the preview is the committed layout and not
    /// half a pixel from it.
    pub widths: Vec<f32>,
    /// True when some column had no stored width when the drag began,
    /// so the release has to write them all to keep the others still.
    pub pin_all: bool,
    /// The table's column ids when the drag began: the columns
    /// [`ColumnResize::widths`] are the widths of.
    pub cols: Vec<String>,
}

/// Caret affinity, the goal column and the drag in progress: everything
/// the view holds beside the engine's selection.
#[derive(Clone, Debug, Default)]
pub struct EditState {
    /// Which character the caret belongs to where a position has two
    /// places: a soft wrap, or a change of direction inside a row.
    pub affinity: Affinity,
    goal_x: Option<f32>,
    drag: Option<Drag>,
    cell_drag: Option<CellDrag>,
    leaf_press: Option<LeafPress>,
    resize: Option<ColumnResize>,
    hover_edge: Option<(TableId, usize)>,
    edited: bool,
}

impl EditState {
    fn set_affinity(&mut self, affinity: Affinity) {
        self.affinity = affinity;
        self.edited = false;
    }

    fn caret_affinity(
        &self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
    ) -> Affinity {
        if !self.edited || self.affinity == Affinity::Upstream {
            return self.affinity;
        }
        match layout.reading_block(editor.document(), editor.selection().head_end(), shaper) {
            Some((_, block, laid)) if block.reorders() && block.splits_direction(laid) => {
                Affinity::Upstream
            }
            _ => self.affinity,
        }
    }

    /// A fresh state: downstream, no goal column, not dragging.
    pub fn new() -> EditState {
        EditState::default()
    }

    /// The goal column held for the current run of vertical moves.
    #[cfg(feature = "internals")]
    pub fn goal_x(&self) -> Option<f32> {
        self.goal_x
    }

    /// True while a pointer drag is selecting.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Forget the goal column and go back to downstream affinity: what
    /// every edit and every horizontal move does.
    pub fn reset(&mut self) {
        self.goal_x = None;
        self.affinity = Affinity::Downstream;
        self.edited = true;
    }

    /// Forget the goal column but keep the affinity (used after commands
    /// that only moved horizontally).
    #[cfg(feature = "internals")]
    pub fn clear_goal(&mut self) {
        self.goal_x = None;
    }

    /// A pointer press at a document-space `point`. `count` is the click count (1
    /// caret, 2 word, 3 paragraph); `extend` is shift-click.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    #[cfg(feature = "internals")]
    pub fn click(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        point: (f32, f32),
        count: usize,
        extend: bool,
    ) -> Result<Outcome> {
        self.press(editor, layout, shaper, point, count, extend, true)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "`click` with the view's editability; the same arguments as the public method"
    )]
    pub(crate) fn press(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        point: (f32, f32),
        count: usize,
        extend: bool,
        editable: bool,
    ) -> Result<Outcome> {
        let (end, affinity) = layout.hit_test_end(editor.document(), point.0, point.1, shaper);
        let end = match layout.token_press(editor.document(), point.0, point.1, shaper) {
            Some(pos) if pos < end.pos => TextEnd::new(pos, editor.drawn().len_at(pos)),
            Some(pos) if pos > end.pos => TextEnd::at(pos),
            _ => end,
        };
        let end = nearest_stop(editor, layout, shaper, end, affinity, None);
        let pos = end.pos;
        self.set_affinity(affinity);
        self.goal_x = None;
        let cell = cell_of(editor, pos);
        if extend && let Some((table, _)) = &cell {
            let selection = editor.selection();
            let anchor = match selection.cells() {
                Some(cells) => (cells.table == *table).then(|| cells.anchor.clone()),
                None => match cell_of(editor, selection.anchor()) {
                    Some((t, anchor))
                        if t == *table && Some(&anchor) != cell.as_ref().map(|c| &c.1) =>
                    {
                        Some(anchor)
                    }
                    _ => None,
                },
            };
            if let Some(anchor) = anchor
                && let Some(anchor_pos) = cell_position(editor, table, &anchor)
            {
                let outcome = execute(
                    editor,
                    layout,
                    Command::SelectCells {
                        anchor: anchor_pos,
                        head: pos,
                    },
                )?;
                self.drag = None;
                let pressed = CellDrag::pressed(editor, (table.clone(), anchor), anchor_pos);
                self.cell_drag = Some(CellDrag {
                    head: cell.map(|c| c.1),
                    ..pressed
                });
                return Ok(outcome);
            }
        }
        let mode = DragMode::for_click_count(count);
        self.leaf_press = None;
        if !extend
            && editable
            && mode == DragMode::Character
            && let Some(boundary) =
                layout.gap_boundary_at_point(editor.document(), point.0, point.1)
        {
            let outcome = execute(editor, layout, Command::ClickGap { boundary })?;
            if outcome.rejection().is_none() {
                self.drag = None;
                self.cell_drag = None;
                return Ok(outcome);
            }
        }
        if !extend
            && let Some(leaf) = layout.leaf_at_point(editor.document(), point.0, point.1, shaper)
        {
            let outcome = execute(
                editor,
                layout,
                Command::SelectNode {
                    pos: leaf,
                    level: None,
                },
            )?;
            if outcome.rejection().is_none() {
                self.drag = None;
                if mode == DragMode::Character {
                    self.leaf_press = Some(LeafPress {
                        pos: Held::new(editor, leaf),
                        point,
                    });
                    self.drag = Some(Drag {
                        mode,
                        origin: HeldRange::new(editor, editor.selection().range()),
                    });
                }
                self.cell_drag = cell.map(|cell| CellDrag::pressed(editor, cell, pos));
                return Ok(outcome);
            }
        }
        let outcome = match mode.unit() {
            None => execute(editor, layout, Command::MoveToEnd { end, extend })?,
            Some(unit) => execute(editor, layout, Command::SelectUnitAt { end, unit })?,
        };
        let selection = editor.selection();
        let origin = if extend && mode == DragMode::Character {
            HeldRange::of_ends(editor, selection.anchor_end(), selection.anchor_end())
        } else {
            HeldRange::of_ends(editor, selection.first_end(), selection.last_end())
        };
        self.drag = Some(Drag { mode, origin });
        self.cell_drag = cell.map(|cell| CellDrag::pressed(editor, cell, pos));
        Ok(outcome)
    }

    /// The pointer moved while a button is down. Returns `None` when no
    /// drag is in progress or the selection did not change.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn drag_to(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        x: f32,
        y: f32,
    ) -> Result<Option<Outcome>> {
        if self.drag.is_none() && self.cell_drag.is_none() {
            return Ok(None);
        }
        if let Some(press) = &self.leaf_press {
            if (x - press.point.0).abs() > CLICK_SLOP || (y - press.point.1).abs() > CLICK_SLOP {
                self.leaf_press = None;
            } else {
                return Ok(None);
            }
        }
        let (end, affinity) = layout.hit_test_end(editor.document(), x, y, shaper);
        let pos = end.pos;
        if let Some(cell_drag) = self.cell_drag.clone() {
            let over = cell_of(editor, pos).filter(|(table, _)| *table == cell_drag.table);
            let head = over.map(|(_, cell)| cell);
            let started = cell_drag.head.is_some();
            let leaving = head.as_ref().is_some_and(|c| *c != cell_drag.anchor);
            if started || leaving {
                if head == cell_drag.head {
                    return Ok(None);
                }
                let Some(head) = head else {
                    return Ok(None);
                };
                let Some(head_pos) = cell_position(editor, &cell_drag.table, &head) else {
                    return Ok(None);
                };
                self.set_affinity(Affinity::Downstream);
                self.goal_x = None;
                self.drag = None;
                let outcome = execute(
                    editor,
                    layout,
                    Command::SelectCells {
                        anchor: cell_drag.anchor_pos.get(editor),
                        head: head_pos,
                    },
                )?;
                if let Some(state) = self.cell_drag.as_mut() {
                    state.head = Some(head);
                }
                return Ok(Some(outcome));
            }
        }
        let Some(drag) = self.drag.clone() else {
            return Ok(None);
        };
        let origin = drag.origin.ends(editor);
        self.set_affinity(affinity);
        self.goal_x = None;
        match drag.mode.unit() {
            None => {
                let (anchor, head) = if end < origin.0 {
                    (origin.1, end)
                } else {
                    (origin.0, end.max(origin.1))
                };
                let before = editor.selection();
                editor.set_selection(Selection::caret_at(anchor))?;
                let outcome = execute(
                    editor,
                    layout,
                    Command::MoveToEnd {
                        end: head,
                        extend: true,
                    },
                )?;
                if editor.selection() == before {
                    return Ok(None);
                }
                Ok(Some(outcome))
            }
            Some(unit) => {
                let before = editor.selection();
                execute(editor, layout, Command::SelectUnitAt { end, unit })?;
                let over = (
                    editor.selection().first_end(),
                    editor.selection().last_end(),
                );
                let selection = if over.0 < origin.0 {
                    Selection::ends(origin.1, over.0)
                } else {
                    Selection::ends(origin.0, over.1.max(origin.1))
                };
                editor.set_selection(selection.clone())?;
                if editor.selection() == before {
                    return Ok(None);
                }
                Ok(Some(execute(
                    editor,
                    layout,
                    Command::MoveToEnd {
                        end: selection.head_end(),
                        extend: true,
                    },
                )?))
            }
        }
    }

    /// The button came up: the drag ends, and a press that stayed a
    /// click on a leaf **selects it** (`MouseDown.up` →
    /// `handleSingleClick` → `selectClickedLeaf`:
    /// [`Command::SelectNode`]) -- which the press already did, so this
    /// is prosemirror-view's `updateSelection` finding the selection equal
    /// and dispatching nothing. `None` when there was no such click, or
    /// the engine found nothing selectable there any more.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn release(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
    ) -> Result<Option<Outcome>> {
        let press = self.leaf_press.take();
        self.end_drag();
        let Some(press) = press else {
            return Ok(None);
        };
        let pos = press.pos.get(editor);
        let outcome = execute(editor, layout, Command::SelectNode { pos, level: None })?;
        if outcome.rejection().is_some() {
            return Ok(None);
        }
        self.set_affinity(Affinity::Downstream);
        self.goal_x = None;
        Ok(Some(outcome))
    }

    /// The gesture is over, whatever it was: nothing is pending.
    pub fn end_drag(&mut self) {
        self.drag = None;
        self.cell_drag = None;
        self.leaf_press = None;
    }

    /// Drop a column resize in progress without writing it, and the width
    /// it previewed: input went to the extensions, or the view stopped
    /// taking edits, while the button was down.
    pub fn cancel_resize(&mut self, layout: &mut DocumentLayout) {
        if self.resize.take().is_some() {
            layout.set_column_width_preview(None);
        }
    }

    /// The column edge a document-space point grabs, if any: the table
    /// and the column whose **right** edge it is.
    pub fn column_edge_at(
        &self,
        layout: &mut DocumentLayout,
        x: f32,
        y: f32,
    ) -> Option<(TableId, usize)> {
        layout.tables().iter().find_map(|table| {
            table
                .column_edge_at(x, y)
                .map(|col| (table.id.clone(), col))
        })
    }

    /// The pointer moved with no button down: remember which column edge
    /// it is over, so the cursor can change before anything is dragged
    /// (prosemirror-tables' `handleMouseMove` and its `activeHandle`).
    /// True when the answer changed.
    pub fn hover(&mut self, layout: &mut DocumentLayout, x: f32, y: f32) -> bool {
        let edge = self.column_edge_at(layout, x, y);
        let changed = edge != self.hover_edge;
        self.hover_edge = edge;
        changed
    }

    /// True while the pointer is over a column edge, which is what the
    /// col-resize cursor is for.
    pub fn hovering_column_edge(&self) -> bool {
        self.hover_edge.is_some()
    }

    /// The column edge the pointer is over.
    #[cfg(feature = "internals")]
    pub fn hovered_column_edge(&self) -> Option<&(TableId, usize)> {
        self.hover_edge.as_ref()
    }

    /// Begin a column resize if the point grabs an edge. False when it
    /// does not, in which case the press is an ordinary one.
    ///
    /// The press itself pins every column of the table at the width it
    /// has on screen, rounded to whole pixels — prosemirror-tables'
    /// `handleMouseDown` likewise calls `displayColumnWidth` before the
    /// pointer has moved at all, for the dragged column. From here the
    /// only column that can change is the dragged one.
    pub fn begin_resize(&mut self, layout: &mut DocumentLayout, x: f32, y: f32) -> bool {
        let Some((table, column)) = self.column_edge_at(layout, x, y) else {
            return false;
        };
        let Some(widths) = layout.table_box(&table).map(|t| {
            t.col_x
                .windows(2)
                .map(|edge| (edge[1] - edge[0]).round())
                .collect::<Vec<f32>>()
        }) else {
            return false;
        };
        let Some(&width) = widths.get(column) else {
            return false;
        };
        let pin_all = layout
            .table_box(&table)
            .is_some_and(|t| t.map.cols().iter().any(|c| t.map.column_width(c).is_none()));
        let cols = layout
            .table_box(&table)
            .map(|t| t.map.cols().to_vec())
            .unwrap_or_default();
        layout.set_column_width_preview(Some((table.clone(), widths.clone())));
        self.resize = Some(ColumnResize {
            table,
            column,
            start_x: x,
            start_width: width,
            width,
            widths,
            pin_all,
            cols,
        });
        true
    }

    /// The pointer moved while a resize drag is on: preview the widths
    /// in the layout, without writing anything. True when they moved.
    ///
    /// prosemirror-tables' `draggedWidth`: the start width plus the
    /// offset, never below `cellMinWidth`. The offset is taken whole, so
    /// the dragged edge is under the pointer at every step and never
    /// jumps; rounding to a whole pixel is the only thing between them,
    /// and it is what makes this preview the committed layout.
    pub fn resize_to(&mut self, layout: &mut DocumentLayout, x: f32) -> bool {
        let Some(resize) = self.resize.as_mut() else {
            return false;
        };
        let width = (resize.start_width + (x - resize.start_x))
            .max(layout.typography().table.min_column_width)
            .round();
        if (width - resize.width).abs() < 0.5 {
            return false;
        }
        resize.width = width;
        if let Some(w) = resize.widths.get_mut(resize.column) {
            *w = width;
        }
        layout.set_column_width_preview(Some((resize.table.clone(), resize.widths.clone())));
        true
    }

    /// The button came up on a resize: write the widths to the document,
    /// one undo entry, and drop the preview. True when a width was
    /// written.
    ///
    /// The widths are a **document** write rather than a command: the
    /// engine's table commands all act on the selection, and a resize is
    /// not a selection-relative operation — the column a drag grabs need
    /// not be the one the caret is in.
    ///
    /// What is written is what was previewed. A table that already had a
    /// width on every column gets the dragged column's alone, which is
    /// prosemirror-tables' `updateColumnWidth` exactly. A table with any
    /// unsized column gets **all** of them, because that is the only way
    /// the columns the drag did not touch can keep the widths they had
    /// on screen; the writes go in one
    /// `crate::model::Document::begin_undo_group`, so the whole drag
    /// is still one press of Undo and one Undo puts the fresh, unsized
    /// table back. A surface with tables off cannot reshape one, so
    /// nothing is written there.
    ///
    /// # Errors
    ///
    /// The store's error when the widths cannot be written.
    pub fn end_resize(&mut self, editor: &mut Editor, layout: &mut DocumentLayout) -> Result<bool> {
        let Some(resize) = self.resize.take() else {
            return Ok(false);
        };
        layout.set_column_width_preview(None);
        if !editor.config().tables {
            return Ok(false);
        }
        if (resize.width - resize.start_width).abs() < 0.5 {
            return Ok(false);
        }
        let Some(cols) = editor
            .document()
            .table(&resize.table)
            .map(|map| map.cols().to_vec())
            .filter(|cols| *cols == resize.cols && resize.column < cols.len())
        else {
            return Ok(false);
        };
        let result = editor
            .document_mut()
            .grouped(|doc| write_column_widths(doc, &resize, &cols));
        layout.sync(editor.document());
        result.map(|()| true)
    }

    /// True while a column-resize drag is in progress.
    pub fn is_resizing(&self) -> bool {
        self.resize.is_some()
    }

    /// The resize drag in progress, if any.
    pub fn resize(&self) -> Option<&ColumnResize> {
        self.resize.as_ref()
    }

    /// True while a drag has grown into a cell selection.
    pub fn is_selecting_cells(&self) -> bool {
        self.cell_drag.as_ref().is_some_and(|d| d.head.is_some())
    }

    /// True while the pointer is selecting *anything*: a text drag or a
    /// cell rectangle.
    ///
    /// The two are not the same flag. Promoting a drag to a rectangle
    /// clears `drag` ([`drag_to`](Self::drag_to)), so
    /// [`is_dragging`](Self::is_dragging) is false for the rest of a
    /// gesture that is still very much down and still moving. Anything
    /// that must live for the whole gesture -- the autoscroll, the
    /// button-up -- asks this.
    pub fn is_drag_selecting(&self) -> bool {
        self.is_dragging() || self.is_selecting_cells()
    }

    /// Move the caret `delta` rows (negative up), keeping the goal column.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn move_vertical(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        delta: isize,
        extend: bool,
    ) -> Result<Outcome> {
        let affinity = self.caret_affinity(editor, layout, shaper);
        if delta.abs() == 1 {
            let up = delta < 0;
            let head = editor.selection().head_end();
            let end_of_textblock =
                layout.at_block_row_edge_at(editor.document(), head, affinity, up, shaper);
            let direction = if up {
                crate::engine::Direction::Backward
            } else {
                crate::engine::Direction::Forward
            };
            let mut chain = vec![Command::TableArrow {
                axis: crate::model::tablemap::Axis::Vertical,
                direction,
                extend,
                end_of_textblock,
            }];
            if !extend {
                chain.push(Command::CodeBlockArrow { direction });
            }
            chain.extend([
                Command::GapArrow {
                    axis: crate::model::tablemap::Axis::Vertical,
                    direction,
                    extend,
                    end_of_textblock,
                },
                Command::CaptureArrow {
                    axis: crate::model::tablemap::Axis::Vertical,
                    direction,
                    extend,
                    end_of_textblock,
                },
            ]);
            for command in chain {
                let outcome = execute(editor, layout, command)?;
                if outcome.rejection().is_none() {
                    self.goal_x = None;
                    self.set_affinity(Affinity::Downstream);
                    return Ok(outcome);
                }
            }
        }
        let head = editor.selection().head_end();
        let goal = match self.goal_x {
            Some(x) => x,
            None => {
                let x = layout
                    .caret_row_at(editor.document(), head, affinity, shaper)
                    .x;
                self.goal_x = Some(x);
                x
            }
        };
        let to = layout.move_vertical_end(editor.document(), head, affinity, goal, delta, shaper);
        self.move_toward_goal(editor, layout, shaper, to, (goal, extend))
    }

    fn move_toward_goal(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        (end, affinity): (TextEnd, Affinity),
        (goal, extend): (f32, bool),
    ) -> Result<Outcome> {
        let end = nearest_stop(editor, layout, shaper, end, affinity, Some(goal));
        self.set_affinity(affinity);
        let outcome = execute(editor, layout, Command::MoveToEnd { end, extend })?;
        self.goal_x = Some(goal);
        Ok(outcome)
    }

    /// Move the caret one viewport height up or down, keeping the goal
    /// column. The view scrolls by the same amount.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn move_page(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        viewport_height: f32,
        down: bool,
        extend: bool,
    ) -> Result<Outcome> {
        let head = editor.selection().head_end();
        let affinity = self.caret_affinity(editor, layout, shaper);
        let caret = layout.caret_row_at(editor.document(), head, affinity, shaper);
        let goal = self.goal_x.unwrap_or(caret.x);
        self.goal_x = Some(goal);
        let dy = if down {
            viewport_height
        } else {
            -viewport_height
        };
        let y = caret.y + caret.line_height * 0.5 + dy;
        let to = layout.hit_test_end(editor.document(), goal, y, shaper);
        self.move_toward_goal(editor, layout, shaper, to, (goal, extend))
    }

    /// `Mod-Left` / `Mod-Right`: prosemirror-view's backdrop first, the
    /// row's edge after.
    ///
    /// `captureKeyDown`'s Left and Right branches run for an arrow key
    /// **whatever the modifier** (`selectHorizontally` looks only at Shift;
    /// its Meta exemption is Mac-only and the port follows the non-Mac
    /// browser profile, see `crate::engine::capture_keys`), so Mod-Left
    /// beside a rule or an image selects it exactly as Left does. Only
    /// when that declines does the key mean "the edge of this visual row".
    /// Home and End go straight to [`Self::move_to_row_edge`]:
    /// `captureKeyDown` has no branch for them.
    ///
    /// prosemirror-tables is *not* asked: its keymap binds `ArrowLeft`
    /// and `ArrowRight`, which `Mod-ArrowLeft` is not.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn move_mod_arrow(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        forward: bool,
        extend: bool,
    ) -> Result<Outcome> {
        let forward = forward != self.reads_right_to_left(editor, layout, shaper);
        let outcome = execute(
            editor,
            layout,
            Command::CaptureArrow {
                axis: crate::model::tablemap::Axis::Horizontal,
                direction: if forward {
                    crate::engine::Direction::Forward
                } else {
                    crate::engine::Direction::Backward
                },
                extend,
                end_of_textblock: false,
            },
        )?;
        if outcome.rejection().is_none() {
            self.goal_x = None;
            self.set_affinity(Affinity::Downstream);
            return Ok(outcome);
        }
        self.move_to_row_edge(editor, layout, shaper, forward, extend)
    }

    fn reads_right_to_left(
        &self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
    ) -> bool {
        layout
            .reading_block(editor.document(), editor.selection().head_end(), shaper)
            .is_some_and(|(_, block, _)| block.visual.rtl)
    }

    pub(crate) fn move_horizontal(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        (right, unit, extend): (bool, crate::engine::MoveUnit, bool),
    ) -> Option<Result<Outcome>> {
        use crate::engine::{Direction, MoveUnit};
        let head = editor.selection().head_end();
        let (block, laid_out, _) = layout.reading_block(editor.document(), head, shaper)?;
        if !laid_out.reorders() || !laid_out.drawn.is_empty() {
            return None;
        }
        let direction = if right != laid_out.visual.rtl {
            Direction::Forward
        } else {
            Direction::Backward
        };
        let caret = editor.selection().is_collapsed()
            && matches!(editor.selection(), crate::engine::Selection::Text { .. });
        self.goal_x = None;
        if unit != MoveUnit::Grapheme || extend || !caret {
            let outcome = execute(
                editor,
                layout,
                Command::MoveBy {
                    unit,
                    direction,
                    extend,
                },
            );
            self.set_affinity(Affinity::Downstream);
            return Some(outcome);
        }
        let affinity = self.caret_affinity(editor, layout, shaper);
        let Some((end, landed)) =
            layout.visual_step_at(editor.document(), (head, affinity), right, shaper)
        else {
            let range = editor.document().block(block)?.range;
            let edge = match direction {
                Direction::Forward => range.end - 1,
                Direction::Backward => range.start + 1,
            };
            if let Err(error) = execute(
                editor,
                layout,
                Command::MoveToEnd {
                    end: crate::engine::drawn::TextEnd::at(edge),
                    extend: false,
                },
            ) {
                return Some(Err(error));
            }
            let outcome = execute(
                editor,
                layout,
                Command::MoveBy {
                    unit,
                    direction,
                    extend: false,
                },
            );
            self.set_affinity(Affinity::Downstream);
            return Some(outcome);
        };
        let stepped = if end.pos > head.pos || (end.pos == head.pos && end.inner > head.inner) {
            Direction::Forward
        } else {
            Direction::Backward
        };
        let neighbor = end.inner == 0
            && head.inner == 0
            && end.pos.abs_diff(head.pos) == 1
            && landed == Affinity::Downstream;
        let outcome = if neighbor {
            execute(
                editor,
                layout,
                Command::MoveBy {
                    unit,
                    direction: stepped,
                    extend: false,
                },
            )
        } else {
            execute(editor, layout, Command::MoveToEnd { end, extend: false })
        };
        let arrived = editor.selection().head_end() == end;
        self.set_affinity(if arrived {
            landed
        } else {
            Affinity::Downstream
        });
        Some(outcome)
    }

    /// Move to the start (`end` false) or end of the caret's visual row.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn move_to_row_edge(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        end: bool,
        extend: bool,
    ) -> Result<Outcome> {
        let (_, to) = self.row_edge(editor, layout, shaper, end);
        self.goal_x = None;
        self.set_affinity(if end {
            Affinity::Upstream
        } else {
            Affinity::Downstream
        });
        execute(editor, layout, Command::MoveToEnd { end: to, extend })
    }

    fn row_edge(
        &self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        end: bool,
    ) -> (TextEnd, TextEnd) {
        let head = editor.selection().head_end();
        let affinity = self.caret_affinity(editor, layout, shaper);
        let (start, stop) = layout.row_extent_ends(editor.document(), head, affinity, shaper);
        (head, if end { stop } else { start })
    }

    /// Delete from the caret to the start (`end` false) or the end of its
    /// visual row: macOS's `cmd-backspace` / `cmd-delete`, and `ctrl-k`.
    ///
    /// The engine has no notion of a row, so the view selects the range
    /// and lets the engine delete the selection, which is one undo entry;
    /// with hidden text in the range, it asks the engine to delete the
    /// range's visible text instead ([`Command::DeleteVisibleText`]).
    /// At the edge already, the key falls back to a plain character
    /// delete, so `cmd-backspace` at the start of a block still joins it
    /// to the block above (as macOS does) and `ctrl-k` at the end of a
    /// block still pulls the next one up (as Emacs does).
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, after the layout was brought up to date with whatever
    /// happened.
    pub fn delete_to_row_edge(
        &mut self,
        editor: &mut Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
        end: bool,
    ) -> Result<Outcome> {
        self.goal_x = None;
        let selection = editor.selection();
        if !selection.is_collapsed() {
            self.set_affinity(Affinity::Downstream);
            return execute(
                editor,
                layout,
                Command::DeleteBackward(Granularity::Grapheme),
            );
        }
        let (head, target) = self.row_edge(editor, layout, shaper, end);
        self.set_affinity(Affinity::Downstream);
        if target == head {
            let command = if end {
                Command::DeleteForward(Granularity::Grapheme)
            } else {
                Command::DeleteBackward(Granularity::Grapheme)
            };
            return execute(editor, layout, command);
        }
        let reach = crate::model::Range::new(head.pos.min(target.pos), head.pos.max(target.pos));
        if editor.hidden().intersects(reach) {
            return execute(editor, layout, Command::DeleteVisibleText(reach));
        }
        editor.select_ends(head, target);
        execute(
            editor,
            layout,
            Command::DeleteBackward(Granularity::Grapheme),
        )
    }

    /// The rectangle the selection's head occupies, in document space:
    /// the caret's for a text selection, the node's box for a selected
    /// block atom, and the gap cursor's line for one -- none of which has
    /// a caret, and each of which is what a reveal has to bring on screen
    /// (prosemirror-view scrolls `selection.$head` into view, which for a
    /// node selection is the node's edge).
    pub fn caret_rect(
        &self,
        editor: &Editor,
        layout: &mut DocumentLayout,
        shaper: &dyn Shaper,
    ) -> Rect {
        if let Some(run) = editor.node_selection_blocks()
            && let Some(rect) =
                crate::view::reveal::union_rect(run.map(|index| layout.block_bounds(index)))
        {
            return rect;
        }
        if let Some(rect) = self.gap_cursor_rect(editor, layout) {
            return rect;
        }
        let affinity = self.caret_affinity(editor, layout, shaper);
        layout.bounds_for_caret_at(
            editor.document(),
            editor.selection_ends().1,
            affinity,
            shaper,
        )
    }

    /// The gap cursor's line, in document space, when the selection is a
    /// gap cursor: prosemirror-gapcursor's `drawGapCursor` widget as its
    /// stylesheet places it. The widget is a zero-height block between
    /// the two blocks' elements, at the left of its parent's content box,
    /// and its `:after` is a short line a little above that, sized by
    /// [`crate::view::typography::GapCursorStyle`] (whose default is that
    /// stylesheet's 20 px, 1 px line 2 px up). So: `x` is where a paragraph in the
    /// gap's parent would start its text (the parent's inset), `y` is
    /// the rise above where the parent puts the next thing it holds, kept
    /// below the sibling before the gap ([`DocumentLayout::gap_top`]). A
    /// node view's frame the gap is outside of, insets and chrome, is
    /// never under the line.
    pub fn gap_cursor_rect(&self, editor: &Editor, layout: &mut DocumentLayout) -> Option<Rect> {
        let gap = editor.gap_cursor_context()?;
        let schema = editor.document().schema();
        let probe =
            crate::model::Block::new(schema.default_block_name()).with_parents(gap.parents.clone());
        let x = layout.gap_base_left(&gap) + layout.probe_text_left(schema, &probe);
        let line = layout.typography().gap_cursor;
        let y = layout.gap_top(&gap, line.rise);
        Some(Rect::new(x, y, line.width, line.thickness))
    }
}

crate::model::pub_for_internals_item! {
    /// How far the view scrolls per frame while a drag selection is outside
    /// the viewport.
    ///
    /// `step` is [`crate::view::typography::Typography::autoscroll_step`].
    ///
    /// A drag keeps selecting when the pointer leaves the element, and
    /// leaving it *vertically* also scrolls, a step per frame, with the hit
    /// test re-run at the same point each frame. `y` is the pointer, `top`
    /// and `bottom` the viewport's edges, in the same space. The step ramps
    /// with the distance past the edge — 40 px doubles it — and is clamped
    /// to a quarter step and four steps, so a pointer just past the edge
    /// creeps and one flung to the corner of the screen does not teleport.
    /// Zero means the pointer is inside and nothing scrolls.
    pub fn autoscroll_velocity(y: f32, top: f32, bottom: f32, step: f32) -> f32 {
        if y < top {
            -step * ((top - y) / 40.0).clamp(0.25, 4.0)
        } else if y > bottom {
            step * ((y - bottom) / 40.0).clamp(0.25, 4.0)
        } else {
            0.0
        }
    }
}

pub(crate) fn edge_velocity(y: f32, top: f32, bottom: f32, zone: f32, step: f32) -> f32 {
    let zone = if zone.is_nan() { 0.0 } else { zone.max(0.0) };
    if zone == 0.0 {
        return autoscroll_velocity(y, top, bottom, step);
    }
    let factor = |depth: f32| (2.0 * depth / zone).clamp(0.25, 4.0);
    if y < top + zone {
        -step * factor(top + zone - y)
    } else if y > bottom - zone {
        step * factor(y - (bottom - zone))
    } else {
        0.0
    }
}

fn execute(editor: &mut Editor, layout: &mut DocumentLayout, command: Command) -> Result<Outcome> {
    let outcome = editor.execute(command);
    layout.sync(editor.document());
    outcome
}

fn write_column_widths(
    doc: &mut crate::model::Document,
    resize: &ColumnResize,
    cols: &[String],
) -> Result<()> {
    for (index, col) in cols.iter().enumerate() {
        if !resize.pin_all && index != resize.column {
            continue;
        }
        let width = resize.widths[index].round() as i64;
        doc.set_column_width(&resize.table, col, Some(width))?;
    }
    Ok(())
}

fn nearest_stop(
    editor: &Editor,
    layout: &mut DocumentLayout,
    shaper: &dyn Shaper,
    pos: TextEnd,
    affinity: Affinity,
    x: Option<f32>,
) -> TextEnd {
    let doc = editor.document();
    let draws = editor.hiding().draws() && !editor.drawn().runs().is_empty();
    if (!doc.schema().has_inlines() && !draws) || editor.is_caret_stop_at(pos) {
        return pos;
    }
    let here = layout.caret_row_at(doc, pos, affinity, shaper);
    let x = x.unwrap_or(here.x);
    let mut best: Option<((bool, f32), TextEnd)> = None;
    for forward in [false, true] {
        let Some(stop) = editor.caret_stop_that_way_at(pos, forward) else {
            continue;
        };
        let row = layout.caret_row_at(doc, stop, affinity, shaper);
        let key = (
            (row.block, row.row) != (here.block, here.row),
            (row.x - x).abs(),
        );
        if best.is_none_or(|(k, _)| key.partial_cmp(&k) == Some(std::cmp::Ordering::Less)) {
            best = Some((key, stop));
        }
    }
    best.map_or(pos, |(_, stop)| stop)
}

fn cell_of(editor: &Editor, pos: usize) -> Option<(TableId, CellRef)> {
    editor.document().cell_of(pos.saturating_sub(1))
}

fn cell_position(editor: &Editor, table: &TableId, cell: &CellRef) -> Option<usize> {
    let map = editor.document().table(table)?;
    let index = map.cell(cell)?.first_block()?;
    Some(editor.document().block(index)?.range.start + 1)
}
