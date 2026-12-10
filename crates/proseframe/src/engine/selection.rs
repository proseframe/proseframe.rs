//! The selection: which **kind** it is, and where.
//!
//! # Attribution
//!
//! A port of `Selection`, `TextSelection`, `NodeSelection`, `AllSelection`,
//! `Selection.findFrom`, `Selection.near`, `TextSelection.between` and the
//! bookmarks from `src/selection.ts` of
//! [prosemirror-state](https://github.com/ProseMirror/prosemirror-state)
//! (MIT, Copyright (C) 2015-2017 by Marijn Haverbeke <marijn@haverbeke.berlin>
//! and others), and of `CellSelection` and `CellBookmark` from
//! `src/cellselection.ts` of
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT). Each item names what it came from.
//!
//! # Kinds
//!
//! The reference has one abstract `Selection` and four classes of it; the
//! flat model has one enum with a variant per class:
//!
//! - [`Selection::Text`]: `TextSelection`, an anchor and a head in text.
//! - [`Selection::Node`]: `NodeSelection`, one node: an **atom** -- a
//!   block atom (a rule, an image block) named by its marker, or an inline
//!   atom named by its sentinel, `from` that position and `to` one past
//!   it -- or a **container** that is
//!   [`selectable`](crate::model::BlockSpec::selectable), named by its
//!   first block's marker and the level of that block's chain it stands
//!   at, `from` the marker and `to` the end of its last block. Exactly as
//!   the reference's `from` and `to` stand before and after the node.
//! - [`Selection::Cells`]: prosemirror-tables' `CellSelection`, a
//!   rectangle of cells, which is not a range of positions at all.
//! - [`Selection::All`]: `AllSelection`, everything.
//! - [`Selection::Gap`]: prosemirror-gapcursor's `GapCursor`, one
//!   position **between blocks** where no text is (`crate::engine::gap_cursor`
//!   says which positions those are, and how one flat boundary stands
//!   for several tree depths).
//!
//! `visible` (the reference's `Selection.prototype.visible`) is false for
//! every kind but text: the view draws a non-visible selection as the
//! thing it selects and never as a caret or a range
//! (`prosemirror-view/src/selection.ts`, `selectionToDOM`, which hides
//! the native selection for one).
//!
//! # Legal positions
//!
//! A position `p` is a caret *gap*: it sits before the element at `p`.
//! Position 0 is before the root block marker and is never a legal caret;
//! `len()` (after the last element) is. So legal caret positions are
//! `1..=len()`, and every one of them is inside exactly one block: the
//! block whose marker precedes it, which for a marker position `m` is the
//! block *before* the marker (the caret at `m` is at the end of that
//! block). A block atom holds no text, so the one position "inside" it
//! (just past its marker) is not a caret position: the reference has no
//! such position either, and every selection set on a document is
//! resolved first: a text end there becomes the nearest text position or
//! the node itself, as `TextSelection.between` and `Selection.near` make
//! it.

use crate::model::tablemap::{CellRect, CellRef, TableMap};
use crate::model::{ContainerRef, Document, InlineRef, Range, RecordedSelection, TableId};

use crate::engine::blocks;
use crate::engine::drawn::TextEnd;
use crate::engine::editor::Editor;

/// A rectangle of table cells: what a drag across a table selects and
/// what every table command reads.
///
/// prosemirror-tables' `CellSelection`. The anchor is the cell the drag
/// started in and the head the one it is over; the rectangle between them
/// is the **hull** of the two cells' own rectangles
/// (`TableMap::rect_between`), so a merged cell is always
/// selected whole and never half.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CellSelection {
    /// The table the two cells are in.
    pub table: TableId,
    /// The cell the selection started in.
    pub anchor: CellRef,
    /// The cell it is over now.
    pub head: CellRef,
    /// The **head cell's** content, first block's text start to last
    /// block's end: the reference's `ranges[0]`, which its constructor
    /// puts first "so that it counts as the primary part of the
    /// selection" and passes to `super` as `$anchor` and `$head`
    /// (`cellselection.ts:64-81`). What [`Selection::anchor`] and
    /// [`Selection::head`] answer for a cell selection, so nothing that
    /// only reads them has to know tables exist.
    pub range: Range,
}

impl CellSelection {
    /// `new CellSelection($anchorCell, $headCell)`: a selection between
    /// two cells of one table, with the head cell's content range read
    /// off the document. `None` when the table or either cell is not
    /// there.
    pub fn between(
        doc: &Document,
        table: TableId,
        anchor: CellRef,
        head: CellRef,
    ) -> Option<CellSelection> {
        let map = doc.table(&table)?;
        map.cell(&anchor)?;
        let range = cell_content_range(doc, &map, &head)?;
        Some(CellSelection {
            table,
            anchor,
            head,
            range,
        })
    }

    /// A selection of one cell.
    pub fn cell(doc: &Document, table: TableId, cell: CellRef) -> Option<CellSelection> {
        CellSelection::between(doc, table, cell.clone(), cell)
    }

    /// True when it covers one cell.
    pub fn is_single(&self) -> bool {
        self.anchor == self.head
    }

    /// The rectangle it covers, against a map of its table.
    pub fn rect(&self, map: &TableMap) -> Option<CellRect> {
        map.rect_between(&self.anchor, &self.head)
    }

    /// Every cell it covers, row-major.
    pub fn cells(&self, map: &TableMap) -> Vec<CellRef> {
        self.rect(map)
            .map(|rect| map.cells_in_rect(rect))
            .unwrap_or_default()
    }

    pub(crate) fn refreshed(&self, doc: &Document) -> Option<CellSelection> {
        CellSelection::between(
            doc,
            self.table.clone(),
            self.anchor.clone(),
            self.head.clone(),
        )
    }
}

fn cell_content_range(doc: &Document, map: &TableMap, cell: &CellRef) -> Option<Range> {
    let cell = map.cell(cell)?;
    let first = doc.block(*cell.blocks.first()?)?;
    let last = doc.block(*cell.blocks.last()?)?;
    Some(Range::new(first.range.start + 1, last.range.end))
}

/// Where [`Selection::collapsed`] puts the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Collapse {
    /// At the head.
    ToHead,
    /// At the end that comes first, offsets counted.
    ToStart,
    /// At the end that comes last, offsets counted.
    ToEnd,
}

/// The selection: one of the reference's selection classes, with its
/// positions. See the module docs for the kinds.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Selection {
    /// `TextSelection`: a head (the moving end; the caret when the two
    /// coincide) and an anchor (the fixed end), both in text.
    ///
    /// Each end is a position and an offset into the text drawn there
    /// ([`crate::engine::drawn`]): 0 before a run drawn at the position,
    /// its length after it, anything between among its characters. Where
    /// nothing is drawn the offset is 0, which [`Selection::caret`] and
    /// [`Selection::new`] give. The offsets count everywhere the ends do:
    /// [`Selection::is_collapsed`], [`Selection::is_backward`], equality,
    /// the bookmark. [`Selection::text_ends`] reads the ends whole;
    /// [`Selection::ends`] builds one from two.
    Text {
        /// The fixed end.
        anchor: usize,
        /// The end that moves when the selection is extended; the caret.
        head: usize,
        /// The anchor's offset into the run drawn at `anchor`.
        anchor_inner: usize,
        /// The head's offset into the run drawn at `head`.
        head_inner: usize,
    },
    /// `NodeSelection`: one node. With no `level`, the atom at `pos` -- a
    /// block atom's marker, an inline atom's sentinel -- and `end` is
    /// `pos + 1`, or the inline container whose open token is at `pos`,
    /// and `end` is after its close token ([`Selection::inline`]). With a
    /// `level`, the selectable **container** at that
    /// level of the chain of the block whose marker is `pos`, the first
    /// block of its run, and `end` the end of its last block
    /// ([`Contents::container_at`](crate::model::Contents::container_at)).
    ///
    /// A flat position stands for several tree positions, so a container
    /// is named by its first marker **and** its level, as a gap cursor is
    /// by its boundary and its depth: an aside that opens a quote begins
    /// where the quote does. `end` is kept current by the editor, as
    /// [`Selection::All`]'s is, so the range is known without the
    /// document.
    Node {
        /// The position before the node.
        pos: usize,
        /// The container's level, or `None` for an atom.
        level: Option<usize>,
        /// The position after the node.
        end: usize,
    },
    /// prosemirror-tables' `CellSelection`: a rectangle of cells.
    Cells(CellSelection),
    /// `AllSelection`: everything. `end` is the document's length when it
    /// was made (`doc.resolve(doc.content.size)`), so the range is known
    /// without the document; the document keeps it current.
    All {
        /// The document's length.
        end: usize,
    },
    /// prosemirror-gapcursor's `GapCursor`: a caret **between blocks**,
    /// at a position where no text is. `pos` is the block boundary --
    /// the marker of the block after the gap, or the document's length
    /// after the last block -- and `depth` the depth of the tree position
    /// among those the boundary stands for (`crate::engine::gap_cursor`). `from`
    /// and `to` are both `pos`; the same number as a text caret is the
    /// end of the block before, and only the kind tells the two apart.
    Gap {
        /// The block boundary.
        pos: usize,
        /// The tree depth of the position, 0 at the document's level.
        depth: usize,
    },
}

impl Selection {
    /// A collapsed text selection (a caret) at `pos`, before any run drawn
    /// there.
    pub const fn caret(pos: usize) -> Selection {
        Selection::Text {
            anchor: pos,
            head: pos,
            anchor_inner: 0,
            head_inner: 0,
        }
    }

    /// A text selection from `anchor` to `head` (`TextSelection.create`),
    /// each before any run drawn there.
    pub const fn new(anchor: usize, head: usize) -> Selection {
        Selection::Text {
            anchor,
            head,
            anchor_inner: 0,
            head_inner: 0,
        }
    }

    /// A caret at `end`: a position and an offset into the run drawn there
    /// ([`crate::engine::drawn`]).
    pub const fn caret_at(end: TextEnd) -> Selection {
        Selection::ends(end, end)
    }

    /// A text selection from `anchor` to `head`, each a position and an
    /// offset into the run drawn there ([`crate::engine::drawn`]).
    pub const fn ends(anchor: TextEnd, head: TextEnd) -> Selection {
        Selection::Text {
            anchor: anchor.pos,
            head: head.pos,
            anchor_inner: anchor.inner,
            head_inner: head.inner,
        }
    }

    /// The anchor and the head, each with its offset into the run drawn
    /// there: for a text selection its ends, for any other kind
    /// [`Selection::anchor`] and [`Selection::head`] at offset 0.
    /// [`Selection::ends`] makes a selection from the two again.
    pub fn text_ends(&self) -> (TextEnd, TextEnd) {
        (self.anchor_end(), self.head_end())
    }

    pub(crate) fn anchor_end(&self) -> TextEnd {
        match *self {
            Selection::Text {
                anchor,
                anchor_inner,
                ..
            } => TextEnd::new(anchor, anchor_inner),
            _ => TextEnd::at(self.anchor()),
        }
    }

    pub(crate) fn head_end(&self) -> TextEnd {
        match *self {
            Selection::Text {
                head, head_inner, ..
            } => TextEnd::new(head, head_inner),
            _ => TextEnd::at(self.head()),
        }
    }

    pub(crate) fn first_end(&self) -> TextEnd {
        self.anchor_end().min(self.head_end())
    }

    pub(crate) fn last_end(&self) -> TextEnd {
        self.anchor_end().max(self.head_end())
    }

    /// A node selection of the atom at `pos` (`NodeSelection.create`).
    /// Does not verify that an atom is there; setting it on a document
    /// does.
    pub const fn node(pos: usize) -> Selection {
        Selection::Node {
            pos,
            level: None,
            end: pos + 1,
        }
    }

    /// A node selection of an inline container where it stands
    /// ([`Contents::inline`](crate::model::Contents::inline)): from its open token to after
    /// its close. Setting it on an editor checks that the node is there
    /// and its type [selectable](crate::model::InlineSpec::selectable).
    pub fn inline(node: &InlineRef) -> Selection {
        Selection::Node {
            pos: node.open,
            level: None,
            end: node.close + 1,
        }
    }

    /// A node selection of a container where it stands
    /// ([`Contents::container_at`](crate::model::Contents::container_at)). Setting it on an editor
    /// checks that the container is selectable and starts there.
    pub fn container(container: &ContainerRef) -> Selection {
        Selection::Node {
            pos: container.range.start,
            level: Some(container.level),
            end: container.range.end,
        }
    }

    /// A gap cursor at the block boundary `pos`, at tree depth `depth`
    /// (`new GapCursor($pos)`). Setting it on a document checks that the
    /// position is a gap.
    pub const fn gap(pos: usize, depth: usize) -> Selection {
        Selection::Gap { pos, depth }
    }

    /// Whether the selected range should be shown as one: the
    /// reference's `visible`, true for a text selection alone. The view
    /// draws a non-visible selection as what it selects -- the node, the
    /// cells, everything, the gap's line -- and never a caret.
    pub fn visible(&self) -> bool {
        matches!(self, Selection::Text { .. })
    }

    /// The fixed end. For a node selection, the position before the node;
    /// for a cell selection, the start of the head cell's content (the
    /// reference's `ranges[0].$from`); for everything, the first legal
    /// position.
    pub fn anchor(&self) -> usize {
        match self {
            Selection::Text { anchor, .. } => *anchor,
            Selection::Node { pos, .. } => *pos,
            Selection::Cells(cells) => cells.range.start,
            Selection::All { .. } => 1,
            Selection::Gap { pos, .. } => *pos,
        }
    }

    /// The moving end; the caret of a collapsed text selection. For a
    /// node selection, the position after the node; for a cell
    /// selection, the end of the head cell's content; for everything,
    /// the end of the document.
    pub fn head(&self) -> usize {
        match self {
            Selection::Text { head, .. } => *head,
            Selection::Node { end, .. } => *end,
            Selection::Cells(cells) => cells.range.end,
            Selection::All { end } => *end,
            Selection::Gap { pos, .. } => *pos,
        }
    }

    /// The lower bound of the main range (`from`).
    pub fn from(&self) -> usize {
        self.anchor().min(self.head())
    }

    /// The upper bound of the main range (`to`).
    pub fn to(&self) -> usize {
        self.anchor().max(self.head())
    }

    /// The main range, `from..to`. A cell selection's is its head
    /// cell's content.
    pub fn range(&self) -> Range {
        Range::new(self.from(), self.to())
    }

    /// True for a **caret**: a text selection whose anchor and head
    /// coincide. Every other kind selects something, so this is false for
    /// it even when what it selects holds nothing (a cell selection of
    /// one empty cell), which is where the reference's `empty` differs;
    /// a gap cursor selects nothing and is not a text caret either, so
    /// it is false for one too (what the callers ask is "may I edit text
    /// at the head").
    ///
    /// Offsets count: a selection from before a drawn run to after it,
    /// both ends at the run's one position, selects the run.
    pub fn is_collapsed(&self) -> bool {
        matches!(self, Selection::Text { .. } if self.anchor_end() == self.head_end())
    }

    /// True when the head is before the anchor (a text selection made
    /// backwards), offsets counted.
    pub fn is_backward(&self) -> bool {
        matches!(self, Selection::Text { .. } if self.head_end() < self.anchor_end())
    }

    /// The selected node's position, when this is a node selection.
    pub fn node_pos(&self) -> Option<usize> {
        match self {
            Selection::Node { pos, .. } => Some(*pos),
            _ => None,
        }
    }

    /// The selected container's level, when this is a node selection of
    /// a container.
    pub fn node_level(&self) -> Option<usize> {
        match self {
            Selection::Node { level, .. } => *level,
            _ => None,
        }
    }

    /// The cell selection, when this is one.
    pub fn cells(&self) -> Option<&CellSelection> {
        match self {
            Selection::Cells(cells) => Some(cells),
            _ => None,
        }
    }

    /// A caret at one end of this selection, its offset kept: at the head,
    /// or at the end that comes first or last, as moving left or right out
    /// of a selection leaves it.
    #[must_use]
    pub fn collapsed(&self, to: Collapse) -> Selection {
        Selection::caret_at(match to {
            Collapse::ToHead => self.head_end(),
            Collapse::ToStart => self.first_end(),
            Collapse::ToEnd => self.last_end(),
        })
    }

    pub(crate) fn bookmark(&self) -> RecordedSelection {
        match self {
            Selection::Text {
                anchor,
                head,
                anchor_inner,
                head_inner,
            } => RecordedSelection::Text {
                anchor: *anchor,
                head: *head,
                anchor_inner: *anchor_inner,
                head_inner: *head_inner,
            },
            Selection::Node { pos, level, .. } => RecordedSelection::Node {
                pos: *pos,
                level: *level,
            },
            Selection::Cells(cells) => RecordedSelection::Cells {
                table: cells.table.clone(),
                anchor: cells.anchor.clone(),
                head: cells.head.clone(),
            },
            Selection::All { .. } => RecordedSelection::All,
            Selection::Gap { pos, depth } => RecordedSelection::Gap {
                pos: *pos,
                depth: *depth,
            },
        }
    }
}

pub(crate) fn clamp_position(pos: usize, len: usize) -> usize {
    pos.clamp(1, len.max(1))
}

impl Editor {
    pub(crate) fn resolve_selection(&self, selection: Selection) -> Selection {
        let resolved = self.resolve_kind(selection);
        self.placed(resolved)
    }

    fn placed(&self, selection: Selection) -> Selection {
        if self.placing_later {
            return selection;
        }
        if self.near.borrow().is_none()
            && let Some(near) = self.blocks_near(&selection)
        {
            *self.near.borrow_mut() = Some(near.clone());
            let placed = self.on_stops(self.unhidden(selection.clone()), None);
            *self.near.borrow_mut() = None;
            let inside = self.end_blocks(&placed).is_some_and(|ends| {
                ends.iter()
                    .all(|end| near.iter().any(|blocks| blocks.contains(end)))
            });
            if inside {
                return placed;
            }
        }
        self.on_stops(self.unhidden(selection), None)
    }

    fn blocks_near(&self, selection: &Selection) -> Option<Vec<std::ops::Range<usize>>> {
        let count = self.doc.block_count();
        let mut near: Vec<std::ops::Range<usize>> = self
            .end_blocks(selection)?
            .into_iter()
            .map(|block| block.saturating_sub(1)..(block + 2).min(count))
            .collect();
        near.dedup();
        Some(near)
    }

    pub(crate) fn blocks_spanned(&self, selection: &Selection) -> Option<std::ops::Range<usize>> {
        let [a, b] = self.end_blocks(selection)?;
        let count = self.doc.block_count();
        Some(a.min(b).saturating_sub(1)..(a.max(b) + 2).min(count))
    }

    pub(crate) fn blocks_around(&self, from: usize, to: usize) -> Option<std::ops::Range<usize>> {
        let len = self.doc.len();
        let count = self.doc.block_count();
        if count == 0 || len == 0 {
            return None;
        }
        let block = |pos: usize| self.doc.cache.block_index_at(pos.min(len - 1));
        let (a, b) = (block(from.min(to)), block(from.max(to)));
        Some(a.saturating_sub(1)..(b + 2).min(count))
    }

    fn end_blocks(&self, selection: &Selection) -> Option<[usize; 2]> {
        let ends = match selection {
            Selection::Text { anchor, head, .. } => [*anchor, *head],
            Selection::Node { pos, .. } => [*pos, *pos],
            _ => return None,
        };
        let len = self.doc.len();
        if self.doc.block_count() == 0 || len == 0 {
            return None;
        }
        Some(ends.map(|pos| self.doc.cache.block_index_at(pos.min(len - 1))))
    }

    fn resolve_kind(&self, selection: Selection) -> Selection {
        let len = self.doc.len();
        match selection {
            Selection::Text { anchor, head, .. } => {
                let resolved =
                    self.between(clamp_position(anchor, len), clamp_position(head, len), None);
                self.with_offsets_of(&selection, resolved)
            }
            Selection::Node {
                pos, level: None, ..
            } => {
                if self.is_selectable_atom_at(pos) {
                    Selection::node(pos)
                } else if let Some(node) = self.selectable_inline_at(pos) {
                    Selection::inline(&node)
                } else {
                    self.near(clamp_position(pos, len), true)
                }
            }
            Selection::Node {
                pos,
                level: Some(level),
                ..
            } => match self.selectable_container(pos, level) {
                Some(container) => Selection::container(&container),
                None => self.near(clamp_position(pos, len), true),
            },
            Selection::Cells(cells) => match cells.refreshed(&self.doc) {
                Some(cells) => Selection::Cells(cells),
                None => self.near(clamp_position(cells.range.start, len), true),
            },
            Selection::All { .. } => Selection::All { end: len },
            Selection::Gap { pos, depth } => {
                let tree = self.tree();
                if self.gap_position(&tree, pos, depth).is_some() {
                    return Selection::Gap { pos, depth };
                }
                match self.gap_boundary(pos) {
                    Some(boundary) => self.near_boundary(boundary, true),
                    None => self.near(clamp_position(pos, len), true),
                }
            }
        }
    }

    pub(crate) fn map_selection(&self, selection: Selection) -> Selection {
        let len = self.doc.len();
        match selection {
            Selection::Text { anchor, head, .. } => {
                let head = clamp_position(head, len);
                if !self.in_inline_content(head) {
                    return self.near(head, true);
                }
                let anchor = clamp_position(anchor, len);
                let anchor = if self.in_inline_content(anchor) {
                    anchor
                } else {
                    head
                };
                let mapped = self.with_offsets_of(&selection, Selection::new(anchor, head));
                self.placed(mapped)
            }
            other => self.resolve_selection(other),
        }
    }

    pub(crate) fn unhidden(&self, selection: Selection) -> Selection {
        let hidden = self.hidden();
        if hidden.is_empty() {
            return selection;
        }
        let doc = &self.doc;
        match selection {
            Selection::Text { anchor, head, .. } => {
                if hidden.caret_allowed(doc, anchor) && hidden.caret_allowed(doc, head) {
                    return selection;
                }
                if anchor == head {
                    return match hidden.nearest(doc, head, false) {
                        Some(pos) => self.between(pos, pos, Some(false)),
                        None => selection,
                    };
                }
                let forward = head > anchor;
                let head = hidden.nearest(doc, head, forward).unwrap_or(head);
                let anchor = hidden.nearest(doc, anchor, !forward).unwrap_or(anchor);
                self.between(anchor, head, None)
            }
            Selection::Node { pos, .. } if hidden.hides(pos) => {
                match hidden.nearest(doc, pos, false) {
                    Some(pos) => self.between(pos, pos, Some(false)),
                    None => selection,
                }
            }
            other => other,
        }
    }

    pub(crate) fn selection_from_record(&self, record: RecordedSelection) -> Selection {
        let selection = match record {
            RecordedSelection::Text {
                anchor,
                head,
                anchor_inner,
                head_inner,
            } => Selection::Text {
                anchor,
                head,
                anchor_inner,
                head_inner,
            },
            RecordedSelection::Node { pos, level } => Selection::Node {
                pos,
                level,
                end: pos + 1,
            },
            RecordedSelection::Cells {
                table,
                anchor,
                head,
            } => match CellSelection::between(&self.doc, table, anchor, head) {
                Some(cells) => Selection::Cells(cells),
                None => self.selection.clone(),
            },
            RecordedSelection::All => Selection::All {
                end: self.doc.len(),
            },
            RecordedSelection::Gap { pos, depth } => Selection::Gap { pos, depth },
        };
        self.resolve_selection(selection)
    }

    pub(crate) fn is_selectable_atom_at(&self, pos: usize) -> bool {
        if pos >= self.doc.len() {
            return false;
        }
        if self.doc.is_block(pos) {
            let info = self.doc.block_at(pos);
            return blocks::is_atom(self.doc.schema(), &info.block);
        }
        self.doc.is_atom_at(pos)
    }

    /// The blocks a node selection of a **block** node covers: an atom's
    /// one, or a container's run. `None` for any other selection,
    /// including a node selection of an inline atom.
    pub fn node_selection_blocks(&self) -> Option<std::ops::Range<usize>> {
        let Selection::Node { pos, level, end } = self.selection else {
            return None;
        };
        if !self.doc.is_block(pos) {
            return None;
        }
        let first = self.doc.block_at(pos).index;
        if level.is_none() {
            return Some(first..first + 1);
        }
        let after = if end >= self.doc.len() {
            self.doc.block_count()
        } else {
            self.doc.block_at(end).index
        };
        Some(first..after.max(first + 1))
    }

    pub(crate) fn selectable_container(&self, pos: usize, level: usize) -> Option<ContainerRef> {
        if pos >= self.doc.len() || !self.doc.is_block(pos) {
            return None;
        }
        let container = self.doc.container_at(pos, level)?;
        let selectable = self
            .doc
            .schema()
            .parent_spec(&container.entry)
            .is_some_and(|spec| spec.selectable);
        (selectable && container.range.start == pos).then_some(container)
    }

    pub(crate) fn in_inline_content(&self, pos: usize) -> bool {
        let block = self.caret_block(pos);
        !blocks::is_atom(self.doc.schema(), &block.block)
    }

    pub(crate) fn find_from_pos(
        &self,
        pos: usize,
        forward: bool,
        text_only: bool,
    ) -> Option<Selection> {
        if self.in_inline_content(pos) {
            return Some(Selection::caret(pos));
        }
        let boundary = self.caret_block(pos).index + 1;
        self.find_from(boundary, forward, text_only)
    }

    pub(crate) fn find_from(
        &self,
        boundary: usize,
        forward: bool,
        text_only: bool,
    ) -> Option<Selection> {
        let mut index = if forward {
            boundary
        } else {
            boundary.checked_sub(1)?
        };
        let hidden = self.hidden();
        loop {
            let info = self.doc.block(index)?;
            if hidden.hides_block(index) {
            } else if blocks::is_atom(self.doc.schema(), &info.block) {
                if !text_only {
                    return Some(Selection::node(info.range.start));
                }
            } else {
                let text = info.text_range();
                return Some(Selection::caret(if forward {
                    text.start
                } else {
                    text.end
                }));
            }
            index = if forward {
                index + 1
            } else {
                index.checked_sub(1)?
            };
        }
    }

    pub(crate) fn near(&self, pos: usize, forward: bool) -> Selection {
        self.find_from_pos(pos, forward, false)
            .or_else(|| self.find_from_pos(pos, !forward, false))
            .unwrap_or(Selection::All {
                end: self.doc.len(),
            })
    }

    pub(crate) fn near_boundary(&self, boundary: usize, forward: bool) -> Selection {
        self.find_from(boundary, forward, false)
            .or_else(|| self.find_from(boundary, !forward, false))
            .unwrap_or(Selection::All {
                end: self.doc.len(),
            })
    }

    pub(crate) fn between(&self, anchor: usize, head: usize, bias: Option<bool>) -> Selection {
        let d = anchor as isize - head as isize;
        let forward = match bias {
            Some(bias) if d == 0 => bias,
            _ => d >= 0,
        };
        let mut head = head;
        let mut anchor = anchor;
        if !self.in_inline_content(head) {
            match self
                .find_from_pos(head, forward, true)
                .or_else(|| self.find_from_pos(head, !forward, true))
            {
                Some(found) => head = found.head(),
                None => return self.near(head, forward),
            }
        }
        if !self.in_inline_content(anchor) {
            if d == 0 {
                anchor = head;
            } else {
                anchor = self
                    .find_from_pos(anchor, !forward, true)
                    .or_else(|| self.find_from_pos(anchor, forward, true))
                    .map_or(head, |found| found.anchor());
                if (anchor < head) != (d < 0) {
                    anchor = head;
                }
            }
        }
        Selection::new(anchor, head)
    }

    fn with_offsets_of(&self, original: &Selection, resolved: Selection) -> Selection {
        let (anchor, head) = (original.anchor_end(), original.head_end());
        if anchor.inner == 0 && head.inner == 0 {
            return resolved;
        }
        let Selection::Text { .. } = resolved else {
            return resolved;
        };
        let drawn = self.drawn();
        let keep = |was: TextEnd, now: usize| {
            if was.pos == now {
                drawn.clamp(was)
            } else {
                TextEnd::at(now)
            }
        };
        Selection::ends(keep(anchor, resolved.anchor()), keep(head, resolved.head()))
    }

    pub(crate) fn at_start(&self) -> Selection {
        self.find_from(0, true, false).unwrap_or(Selection::All {
            end: self.doc.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_off_the_root_marker() {
        assert_eq!(clamp_position(0, 10), 1);
        assert_eq!(clamp_position(11, 10), 10);
        assert_eq!(clamp_position(5, 10), 5);
    }

    #[test]
    fn range_is_ordered() {
        let s = Selection::new(7, 3);
        assert!(s.is_backward());
        assert_eq!(s.range(), Range::new(3, 7));
        assert_eq!(s.collapsed(Collapse::ToHead), Selection::caret(3));
        assert_eq!(s.collapsed(Collapse::ToEnd), Selection::caret(7));
        assert!(s.visible());
    }

    #[test]
    fn a_node_selection_stands_before_and_after_its_node() {
        let s = Selection::node(4);
        assert_eq!((s.anchor(), s.head(), s.from(), s.to()), (4, 5, 4, 5));
        assert!(!s.is_collapsed());
        assert!(!s.is_backward());
        assert!(!s.visible());
        assert_eq!(s.node_pos(), Some(4));
        assert_eq!(
            s.bookmark(),
            RecordedSelection::Node {
                pos: 4,
                level: None
            }
        );
    }

    #[test]
    fn everything_is_the_legal_range() {
        let s = Selection::All { end: 9 };
        assert_eq!(s.range(), Range::new(1, 9));
        assert!(!s.is_collapsed());
        assert!(!s.visible());
        assert_eq!(s.bookmark(), RecordedSelection::All);
    }
}
