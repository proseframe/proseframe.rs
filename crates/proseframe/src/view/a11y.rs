use std::rc::Rc;

use crate::model::InstanceId;
use crate::model::atoms::SENTINEL;
use unicode_segmentation::UnicodeSegmentation;

use crate::engine::hidden::BlockHiding;
use crate::view::inline::InlineRole;
use crate::view::layout::{
    BlockLayout, CellPosition, DocumentLayout, LaidOutAtom, LaidOutDrawn, LaidOutToken, Rect,
    SpokenBlock, block_offset_in, preview_in, token_in,
};
use crate::view::shaper::LineFragment;

#[cfg(feature = "internals")]
/// An inline container a frame exposes that its view names for assistive
/// technology ([`crate::extension::inline::InlineNodeView::accessible_name`]):
/// what an adapter would expose as a named element over the node's
/// characters in the runs ([`TextRunNode`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct NamedInline {
    /// The instance.
    pub id: crate::model::InstanceId,
    /// The block it stands in.
    pub block: usize,
    /// Its document range, tokens included.
    pub range: crate::model::Range,
    /// What to call it.
    pub name: String,
    /// What it is ([`crate::extension::inline::InlineNodeView::accessible_role`]).
    pub role: InlineRole,
    /// Where it is drawn, one rectangle per row, in document space.
    pub rows: Vec<Rect>,
}

#[cfg(feature = "internals")]
/// The inline containers of `inline` (a frame's
/// [`crate::extension::frame::Prepared::inline`], prepared from `doc`) whose
/// views name them, in document order. An atom is read through its own
/// text already.
pub fn named_inlines(
    doc: &crate::model::Document,
    inline: &[Rc<crate::view::inline::ExposedInline>],
    typography: &crate::view::typography::Typography,
) -> Vec<NamedInline> {
    inline
        .iter()
        .filter_map(|node| {
            let container = node.node.as_ref()?;
            let info = node.info(typography);
            let name = node.view.accessible_name(&info, doc)?;
            Some(NamedInline {
                id: node.id.clone(),
                block: node.block,
                range: container.range(),
                name,
                role: node.view.accessible_role(&info, doc),
                rows: node.geometry.rows.iter().map(|row| row.line).collect(),
            })
        })
        .collect()
}

/// A named inline as an element of the platform's accessibility tree:
/// a node of its own, with its view's name and role, whose children are
/// the runs ([`TextRunNode`]) of its characters and the named inlines
/// inside it, standing among the editor node's children where its text
/// is read ([`crate::extension::a11y::A11ySnapshot::children`]).
///
/// # Why the runs go inside it
///
/// This is how a browser exposes a link or a `doc-biblioref` inside an
/// editable region, and the shape AccessKit's text model is built for:
/// `accesskit_consumer` finds a text input's runs through any node that
/// is not one (`text_node_filter` excludes such a node and keeps looking
/// among its children), so the selection, the caret and word and line
/// moves read on across the element as through plain text, while a
/// screen reader walking the elements finds it with its name. A sibling
/// node with its own bounds and no runs would be read twice (its name,
/// then its characters as text) and would put nothing at the caret.
///
/// Its runs are cut at its edges ([`TextRunNode`]s of a row are numbered
/// along the row and linked as one line either way), so each holds only
/// its characters, and they are consecutive in
/// [`crate::extension::a11y::A11ySnapshot::runs`]. An atom is not one:
/// it is a single character read as its own fallback text.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct InlineA11yNode {
    /// The instance: what a front end builds the node's id from.
    pub id: InstanceId,
    /// The block it stands in.
    pub block: usize,
    /// What to call it ([`crate::extension::inline::InlineNodeView::accessible_name`]).
    pub name: String,
    /// What it is ([`crate::extension::inline::InlineNodeView::accessible_role`]).
    pub role: InlineRole,
    /// The smallest rectangle around its runs, in the coordinates the runs
    /// are in. A node wrapped over two rows covers both. `None` when its
    /// block is not laid out, as its runs have no geometry then.
    pub bounds: Option<Rect>,
    /// Its runs, the ones of named inlines inside it included: indices
    /// into the snapshot's runs.
    pub runs: std::ops::Range<usize>,
    /// Its children in reading order: its runs, and the named inlines
    /// inside it in place of theirs.
    pub children: Vec<A11yChild>,
}

/// A child in the accessibility tree the editor exposes: of the editor's
/// node ([`crate::extension::a11y::A11ySnapshot::children`]) or of a named
/// inline's ([`InlineA11yNode::children`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum A11yChild {
    /// The run at this index of the snapshot's runs.
    Run(usize),
    /// The named inline at this index of the snapshot's inlines.
    Inline(usize),
}

/// AccessKit's `word_starts` are `u8` indices, so a run holds at most this
/// many characters (as in egui).
pub const MAX_CHARS_PER_RUN: usize = 255;

/// One `TextRun` node's data.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRunNode {
    /// Block index.
    pub block: usize,
    /// The block's identity across edits ([`crate::extension::layout::BlockLayout::key`]):
    /// what a node id should be built from, with the row and the chunk,
    /// so a node keeps naming the same text when blocks are added or
    /// removed above it. The index does not.
    pub block_key: u64,
    /// Row within the block.
    pub row: usize,
    /// Chunk within the row (0 unless the row was split).
    pub chunk: usize,
    /// Chunks in the row.
    pub chunks_in_row: usize,
    /// Character offset of the run's first character within its block
    /// (for a run starting with drawn text, the offset of the character
    /// after the drawn run's gap).
    pub char_start: usize,
    /// Characters in the run (the value's characters, drawn ones and a
    /// trailing `\n` on rows that end at a hard break or a paragraph
    /// included).
    pub char_len: usize,
    /// The text, with a trailing `\n` on rows that end at a hard break,
    /// and on the last run of a block that ends a paragraph
    /// ([`Self::ends_paragraph`]).
    pub value: String,
    /// UTF-8 length of each character.
    pub character_lengths: Vec<u8>,
    /// Character indices at which words start.
    pub word_starts: Vec<u8>,
    /// Where the run's characters are drawn: only for a run of a laid-out
    /// block. A block that is not laid out has its text in the runs and
    /// no geometry (this module's "Blocks that are not laid out").
    pub geometry: Option<RunGeometry>,
    /// Where the run's block sits in a table, when it is a cell's.
    pub table: Option<TablePosition>,
    /// The marker the run's block shows before it (`3.`, `c.`, `iv.`,
    /// `•`), on the first run of a list item only; `None` on every other
    /// run. It follows the item's numbering and marker style, as the
    /// painted marker does, and front ends announce it as the run's
    /// description.
    pub marker: Option<String>,
    /// The run's characters that are drawn text ([`crate::engine::drawn`])
    /// rather than the block's, as ranges of character indices into the
    /// value, ascending, each with the offset into its drawn run of its
    /// first character ([`DrawnChars`]). Empty for a run with none. Each
    /// is read like any other text; it has no position of its own in the
    /// document, so [`TextRunNode::block_offset`] maps it to its run's
    /// position and the offset into the run.
    pub drawn: Vec<DrawnChars>,
    /// Whether the run's characters read right to left. A row whose text
    /// changes direction is split into runs at each change, so every run
    /// has one direction; its value stays in the text's order. A front end
    /// sets it as the run's text direction (AccessKit's `text_direction`).
    pub right_to_left: bool,
    /// Whether the value's last character is the `\n` that ends its
    /// block's paragraph (see this module's "Line and paragraph ends").
    /// That `\n` is no character of the block: it has no width, and the
    /// index of it and the index after it both stand at the block's end
    /// ([`Self::block_offset`]).
    pub ends_paragraph: bool,
}

/// Where a [`TextRunNode`]'s characters are drawn. A front end sets all
/// of it or none of it: AccessKit treats a run's positions and widths as
/// optional, and indexes them when they are set, so a run with characters
/// and empty lists panics inside the platform's callback.
#[derive(Clone, Debug, PartialEq)]
pub struct RunGeometry {
    /// Where each character starts in the run's direction: its left edge
    /// from the run's left edge, or for a run that reads right to left
    /// ([`TextRunNode::right_to_left`]) its right edge from the run's right
    /// edge, as AccessKit reads them.
    pub character_positions: Vec<f32>,
    /// Advance of each character.
    pub character_widths: Vec<f32>,
    /// The run's bounds in window coordinates.
    pub bounds: Rect,
}

/// A stretch of a [`TextRunNode`]'s characters that is drawn text
/// ([`crate::engine::drawn`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawnChars {
    /// Character indices into the run's value.
    pub chars: std::ops::Range<usize>,
    /// The offset into its drawn run of the first of them: 0, unless the
    /// row starts among the run's characters (the run wrapped) or a
    /// preview cut it.
    pub inner: usize,
}

impl TextRunNode {
    /// The block offset character index `index` of the run stands at
    /// (`0..=char_len`), and the offset into the drawn run there: for an
    /// index among a drawn run's characters, or at either edge of it, the
    /// run's position and how far in; for any other, `(offset, 0)`.
    pub fn block_offset(&self, index: usize) -> (usize, usize) {
        let index = if self.ends_paragraph {
            index.min(self.char_len - 1)
        } else {
            index
        };
        let mut drawn_before = 0;
        for drawn in &self.drawn {
            let range = &drawn.chars;
            if index < range.start {
                break;
            }
            if index <= range.end {
                return (
                    self.char_start + range.start - drawn_before,
                    drawn.inner + index - range.start,
                );
            }
            drawn_before += range.len();
        }
        (self.char_start + index - drawn_before, 0)
    }

    /// The character index of block offset `offset`, `inner` characters
    /// into the drawn run at that position (0 before it). Assumes the
    /// offset is the run's: from [`Self::char_start`] to
    /// `char_start + block_chars()`.
    pub fn character_index(&self, offset: usize, inner: usize) -> usize {
        let mut drawn_before = 0;
        for drawn in &self.drawn {
            let range = &drawn.chars;
            let gap = self.char_start + range.start - drawn_before;
            if offset < gap {
                break;
            }
            if offset == gap {
                return range.start + inner.saturating_sub(drawn.inner).min(range.len());
            }
            drawn_before += range.len();
        }
        let index = (offset + drawn_before).saturating_sub(self.char_start);
        if self.ends_paragraph {
            index.min(self.char_len - 1)
        } else {
            index
        }
    }

    /// How many of the run's characters are the block's own: `char_len`
    /// less the drawn ones and the paragraph's `\n`.
    pub fn block_chars(&self) -> usize {
        self.char_len
            - usize::from(self.ends_paragraph)
            - self
                .drawn
                .iter()
                .map(|drawn| drawn.chars.len())
                .sum::<usize>()
    }
}

fn drawn_in(src: &Source<'_>, a: usize, b: usize) -> Vec<DrawnChars> {
    src.drawn
        .iter()
        .filter(|run| !run.preview)
        .filter_map(|run| {
            let laid = run.laid();
            let (s, e) = (laid.start.max(a), laid.end.min(b));
            (s < e).then(|| DrawnChars {
                chars: s - a..e - a,
                inner: run.inner + s - laid.start,
            })
        })
        .collect()
}

/// What a run announces about the table cell it is in.
///
/// # Attribution, and what is missing
///
/// The role and property mapping is gpui-kit's
/// (`crates/base/src/table.rs`, Apache-2.0; see the crate's `NOTICE`):
/// `Role::Table` with `row_count` / `column_count`, `Role::RowGroup` for
/// a header or body group, `Role::Row` with `row_index`,
/// `Role::ColumnHeader` and `Role::Cell` with `column_index`.
///
/// **The nesting is not copied**, because this GPUI rev cannot express
/// it: `A11ySubtreeBuilder` offers `push_child`, which is `push_leaf` —
/// every synthetic node becomes a child of the element's own node and
/// there is no way to open a group and put nodes inside it. A flat
/// `Role::Table` / `Role::Row` / `Role::Cell` chain of leaves would be a
/// tree with the wrong shape *and* would put non-`TextRun` children
/// under a `MultilineTextInput`, which is what
/// `accesskit_consumer::supports_text_ranges` tests: losing it means
/// VoiceOver reads no selection at all.
///
/// So the position rides on the runs that are already there. Every run
/// of a cell carries AccessKit's own `row_index`, `column_index`,
/// `row_span` and `column_span`, and the **first** run of each cell
/// carries a `description` — "row 2, column 3", with "column header"
/// in front of a header cell and the table's size in front of its
/// top-left one. VoiceOver reads a node's description after its value,
/// so moving the caret into a cell announces the text and then where it
/// is.
///
/// What a GPUI change would have to offer: a `push_group` / `pop` on
/// `A11ySubtreeBuilder` (the underlying `A11yNodeBuilder` already has
/// `push` and `pop`; only the public wrapper is leaf-only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TablePosition {
    /// Rows in the table.
    pub rows: usize,
    /// Columns in the table.
    pub columns: usize,
    /// The cell's origin row, zero-based (AccessKit's `row_index`).
    pub row: usize,
    /// The cell's origin column, zero-based.
    pub column: usize,
    /// Rows the cell covers.
    pub row_span: usize,
    /// Columns the cell covers.
    pub column_span: usize,
    /// Whether it is a header cell (gpui-kit's `Role::ColumnHeader`).
    pub header: bool,
    /// The spoken position, on the first run of the cell only.
    pub description: Option<String>,
}

impl TablePosition {
    fn describe(cell: &CellPosition) -> String {
        let mut out = String::new();
        if cell.starts_table {
            out.push_str(&format!(
                "table, {} rows, {} columns, ",
                cell.rows, cell.columns
            ));
        }
        if cell.header {
            out.push_str("column header, ");
        }
        out.push_str(&format!("row {}, column {}", cell.row + 1, cell.column + 1));
        if cell.row_span > 1 {
            out.push_str(&format!(", spans {} rows", cell.row_span));
        }
        if cell.column_span > 1 {
            out.push_str(&format!(", spans {} columns", cell.column_span));
        }
        out
    }

    /// The position a block's runs announce.
    pub fn of(cell: &CellPosition) -> TablePosition {
        TablePosition {
            rows: cell.rows,
            columns: cell.columns,
            row: cell.row,
            column: cell.column,
            row_span: cell.row_span,
            column_span: cell.column_span,
            header: cell.header,
            description: cell.starts_cell.then(|| TablePosition::describe(cell)),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Source<'a> {
    key: u64,
    text: &'a str,
    atoms: &'a [LaidOutAtom],
    tokens: &'a [LaidOutToken],
    hiding: &'a BlockHiding,
    drawn: &'a [LaidOutDrawn],
    rtl: bool,
    visual: Option<&'a crate::view::layout::bidi::Visual>,
}

impl<'a> Source<'a> {
    pub(crate) fn of_layout(layout: &'a BlockLayout) -> Source<'a> {
        Source {
            key: layout.key,
            text: &layout.text,
            atoms: &layout.atoms,
            tokens: &layout.tokens,
            hiding: &layout.hiding,
            drawn: &layout.drawn,
            rtl: layout.visual.rtl,
            visual: Some(&layout.visual),
        }
    }

    pub(crate) fn of_spoken(spoken: &'a SpokenBlock) -> Source<'a> {
        Source {
            key: spoken.key,
            text: &spoken.text,
            atoms: &spoken.atoms,
            tokens: &spoken.tokens,
            hiding: &spoken.hiding,
            drawn: &spoken.drawn,
            rtl: spoken.rtl,
            visual: None,
        }
    }

    fn cell(&self, frag: &LineFragment, c: usize) -> (f32, f32) {
        if let Some(visual) = self.visual {
            let (left, right) =
                crate::view::layout::bidi::char_edges(frag, visual.row(frag.row), c);
            return (left, right - left);
        }
        let i = c - frag.char_range.start;
        (frag.xs[i], frag.xs[i + 1] - frag.xs[i])
    }

    fn row_end(&self, frag: &LineFragment) -> f32 {
        match self.visual {
            Some(visual) => crate::view::layout::bidi::caret_x(
                frag,
                visual.row(frag.row),
                frag.char_range.end,
                true,
            ),
            None => frag.width(),
        }
    }

    fn directions(&self, frag: &LineFragment) -> Vec<bool> {
        let chars = frag.char_range.clone();
        if let Some(visual) = self.visual {
            let runs = visual.row(frag.row);
            return chars
                .map(|c| crate::view::layout::bidi::char_is_rtl(runs, c))
                .collect();
        }
        let row = self.text.get(frag.byte_range.clone()).unwrap_or_default();
        if !self.rtl && !crate::view::layout::bidi::has_rtl_text(row) {
            return vec![false; chars.len()];
        }
        crate::view::layout::bidi::rtl_chars(self.text, self.rtl, frag.byte_range.clone(), chars)
    }

    fn token(&self, offset: usize) -> Option<&'a LaidOutToken> {
        token_in(self.tokens, offset)
    }

    fn block_offset(&self, laid: usize) -> usize {
        block_offset_in(self.drawn, laid).0
    }

    pub(crate) fn open_tokens(&self) -> impl Iterator<Item = &'a LaidOutToken> {
        self.tokens
            .iter()
            .filter(|token| token.role == crate::model::TokenRole::Open && token.node.is_some())
    }
}

fn spoken_atom<'a>(src: &Source<'a>, offset: usize, c: char) -> Option<&'a str> {
    if c != SENTINEL {
        return None;
    }
    let atom = src.atoms.iter().find(|a| a.offset == offset)?;
    let text = truncate_bytes(&atom.text, MAX_CHARS_PER_RUN);
    (!text.is_empty()).then_some(text)
}

fn spoken_token<'a>(src: &Source<'a>, offset: usize, c: char) -> Option<&'a str> {
    if c != SENTINEL {
        return None;
    }
    let text = src.token(offset)?.text.as_deref()?;
    let text = truncate_bytes(text, MAX_CHARS_PER_RUN);
    (!text.is_empty()).then_some(text)
}

fn word_char(src: &Source<'_>, offset: usize, c: char) -> char {
    use crate::engine::segmentation::{TOKEN_BOUNDARY, TOKEN_JOINED};
    if c != SENTINEL {
        return c;
    }
    match src.token(offset) {
        None => c,
        Some(token)
            if token.paired() && token.boundary == crate::model::TokenBoundary::Distinct =>
        {
            TOKEN_BOUNDARY
        }
        Some(_) => TOKEN_JOINED,
    }
}

fn truncate_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

crate::model::pub_for_internals_item! {
    /// Build the run data for the laid-out blocks. `blocks` are `(index, block
    /// origin in window coordinates, layout)`.
    #[cfg_attr(not(feature = "internals"), allow(dead_code))]
    pub fn text_runs(blocks: &[(usize, (f32, f32), Rc<BlockLayout>)]) -> Vec<TextRunNode> {
        text_runs_with_tables(blocks, |_| None)
    }
}

/// `text_runs` with each block's place in a table, if it has one.
///
/// The view passes [`crate::extension::layout::DocumentLayout::cell_position`]; a caller
/// with no tables passes `|_| None`, which is what `text_runs` is.
///
/// Without the document's schema it cannot tell a block atom from an empty
/// paragraph, so a block atom here has a run with no text, as an empty
/// paragraph does; the view's snapshot
/// ([`crate::extension::a11y::A11ySnapshot`]) has none for it.
pub fn text_runs_with_tables(
    blocks: &[(usize, (f32, f32), Rc<BlockLayout>)],
    cell_of: impl FnMut(usize) -> Option<CellPosition>,
) -> Vec<TextRunNode> {
    let blocks: Vec<ExposedBlock<'_>> = blocks
        .iter()
        .map(|(index, origin, layout)| ExposedBlock::Laid(*index, *origin, layout))
        .collect();
    exposed_text(&blocks, cell_of, |_| None, |_, _| Vec::new(), |_| false).runs
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InlineSpan {
    pub(crate) id: InstanceId,
    pub(crate) laid: std::ops::Range<usize>,
    pub(crate) name: String,
    pub(crate) role: InlineRole,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ExposedText {
    pub(crate) runs: Vec<TextRunNode>,
    pub(crate) inlines: Vec<InlineA11yNode>,
    pub(crate) children: Vec<A11yChild>,
}

pub(crate) enum ExposedBlock<'a> {
    Laid(usize, (f32, f32), &'a BlockLayout),
    Text(usize, &'a SpokenBlock),
}

#[derive(Debug)]
pub(crate) struct CachedRuns {
    table: Option<TablePosition>,
    spans: Vec<InlineSpan>,
    runs: Vec<TextRunNode>,
    laid: Vec<std::ops::Range<usize>>,
}

pub(crate) fn exposed_text(
    blocks: &[ExposedBlock<'_>],
    mut cell_of: impl FnMut(usize) -> Option<CellPosition>,
    mut marker_of: impl FnMut(usize) -> Option<String>,
    mut named: impl FnMut(usize, &Source<'_>) -> Vec<InlineSpan>,
    mut atom: impl FnMut(&BlockLayout) -> bool,
) -> ExposedText {
    let mut out = Out::default();
    let mut text = ExposedText::default();
    let mut block_ends: Vec<usize> = Vec::new();
    for block in blocks {
        let first = out.runs.len();
        if first > 0 && block_ends.last() != Some(&(first - 1)) {
            block_ends.push(first - 1);
        }
        let (index, spans) = match *block {
            ExposedBlock::Laid(index, origin, layout) => {
                if atom(layout) {
                    continue;
                }
                let table = cell_of(index).as_ref().map(TablePosition::of);
                let src = Source::of_layout(layout);
                let spans = named(index, &src);
                block_runs(
                    &mut out,
                    index,
                    &src,
                    Some((origin, layout)),
                    table.as_ref(),
                    &spans,
                );
                (index, spans)
            }
            ExposedBlock::Text(index, spoken) => {
                if spoken.atom {
                    continue;
                }
                let table = cell_of(index).as_ref().map(TablePosition::of);
                let src = Source::of_spoken(spoken);
                let spans = named(index, &src);
                let cached = spoken
                    .runs
                    .borrow()
                    .as_ref()
                    .filter(|cached| cached.table == table && cached.spans == spans)
                    .cloned();
                let cached = cached.unwrap_or_else(|| {
                    let mut own = Out::default();
                    block_runs(&mut own, index, &src, None, table.as_ref(), &spans);
                    let cached = Rc::new(CachedRuns {
                        table,
                        spans: spans.clone(),
                        runs: own.runs,
                        laid: own.laid,
                    });
                    *spoken.runs.borrow_mut() = Some(Rc::clone(&cached));
                    cached
                });
                out.runs.extend(cached.runs.iter().map(|run| TextRunNode {
                    block: index,
                    ..run.clone()
                }));
                out.laid.extend(cached.laid.iter().cloned());
                (index, spans)
            }
        };
        if let Some(run) = out.runs.get_mut(first) {
            run.marker = marker_of(index);
        }
        nest(&out, first, index, spans, &mut text);
    }
    for &run in &block_ends {
        end_paragraph(&mut out.runs[run]);
    }
    text.runs = out.runs;
    text
}

fn block_runs(
    out: &mut Out,
    index: usize,
    src: &Source<'_>,
    laid: Option<((f32, f32), &BlockLayout)>,
    table: Option<&TablePosition>,
    spans: &[InlineSpan],
) {
    if src.hiding.whole {
        let bounds = laid.map(|((bx, by), layout)| Rect::new(bx, by, layout.width, layout.height));
        if let Some(run) = band_run(index, src, bounds) {
            out.runs.push(run);
            out.laid.push(0..0);
        }
        return;
    }
    let mut cuts: Vec<usize> = spans
        .iter()
        .flat_map(|span| [span.laid.start, span.laid.end])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let preview = preview_in(src.drawn);
    let unlaid;
    let rows: &[LineFragment] = match laid {
        Some((_, layout)) => &layout.fragments,
        None => {
            unlaid = unlaid_lines(src);
            &unlaid
        }
    };
    for frag in rows {
        let previewed = preview.as_ref().is_some_and(|preview| {
            preview.start < frag.char_range.end && frag.char_range.start < preview.end
        });
        let pieces = if previewed || !src.hiding.spans.is_empty() {
            hidden_row_pieces(src, frag)
        } else {
            vec![row_piece(src, frag)]
        };
        let place = laid.map(|((bx, by), layout)| RowPlace {
            left: bx + layout.text_x,
            top: by + layout.text_y + layout.row_top(frag.row),
            height: layout.style.line_height,
        });
        emit_row(out, index, src, frag, place, table, &pieces, &cuts);
    }
}

fn unlaid_lines(src: &Source<'_>) -> Vec<LineFragment> {
    let mut lines = Vec::new();
    let (mut byte, mut char_start) = (0, 0);
    let mut row = 0;
    let mut line = |range: (usize, usize, usize, usize), hard_break: bool, row: &mut usize| {
        let (bs, be, cs, ce) = range;
        lines.push(LineFragment {
            byte_range: bs..be,
            char_range: cs..ce,
            xs: vec![0.0; ce - cs + 1],
            row: *row,
            hard_break,
        });
        *row += 1;
    };
    for (i, (b, c)) in src.text.char_indices().enumerate() {
        if c == '\n' && !src.hiding.hides(i) {
            line((byte, b, char_start, i), true, &mut row);
            byte = b + 1;
            char_start = i + 1;
        }
    }
    let chars = char_start + src.text[byte..].chars().count();
    line((byte, src.text.len(), char_start, chars), false, &mut row);
    lines
}

fn end_paragraph(run: &mut TextRunNode) {
    if let Some(geometry) = &mut run.geometry {
        let x = match (
            geometry.character_positions.last(),
            geometry.character_widths.last(),
        ) {
            (Some(position), Some(width)) => position + width,
            _ => 0.0,
        };
        geometry.character_positions.push(x);
        geometry.character_widths.push(0.0);
    }
    run.value.push('\n');
    run.character_lengths.push(1);
    run.char_len += 1;
    run.ends_paragraph = true;
}

#[derive(Default)]
struct Out {
    runs: Vec<TextRunNode>,
    laid: Vec<std::ops::Range<usize>>,
}

fn nest(out: &Out, first: usize, block: usize, mut spans: Vec<InlineSpan>, text: &mut ExposedText) {
    if spans.is_empty() {
        text.children
            .extend((first..out.runs.len()).map(A11yChild::Run));
        return;
    }
    spans.sort_by_key(|span| (span.laid.start, std::cmp::Reverse(span.laid.end)));
    let mut opened = vec![false; spans.len()];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for (i, laid) in out.laid.iter().enumerate().skip(first) {
        let bounds = out.runs[i]
            .geometry
            .as_ref()
            .map(|geometry| geometry.bounds);
        let holds = |span: &InlineSpan| {
            !laid.is_empty() && span.laid.start <= laid.start && laid.end <= span.laid.end
        };
        while stack.last().is_some_and(|&(span, _)| !holds(&spans[span])) {
            stack.pop();
        }
        for (s, span) in spans.iter().enumerate() {
            if opened[s] || !holds(span) {
                continue;
            }
            opened[s] = true;
            let node = text.inlines.len();
            text.inlines.push(InlineA11yNode {
                id: span.id.clone(),
                block,
                name: span.name.clone(),
                role: span.role,
                bounds,
                runs: i..i,
                children: Vec::new(),
            });
            match stack.last() {
                Some(&(_, parent)) => text.inlines[parent].children.push(A11yChild::Inline(node)),
                None => text.children.push(A11yChild::Inline(node)),
            }
            stack.push((s, node));
        }
        match stack.last() {
            Some(&(_, node)) => text.inlines[node].children.push(A11yChild::Run(i)),
            None => text.children.push(A11yChild::Run(i)),
        }
        for &(_, node) in &stack {
            let node = &mut text.inlines[node];
            node.runs.end = i + 1;
            node.bounds = match (node.bounds, bounds) {
                (Some(a), Some(b)) => Some(union(a, b)),
                (a, b) => a.or(b),
            };
        }
    }
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

struct Piece {
    start: usize,
    chars: usize,
    x: f32,
    value: String,
    lengths: Vec<u8>,
    positions: Vec<f32>,
    widths: Vec<f32>,
    rtl: Vec<bool>,
    word_starts: Vec<usize>,
}

fn row_piece(src: &Source<'_>, frag: &LineFragment) -> Piece {
    let text = &src.text[frag.byte_range.clone()];
    let mut value = String::with_capacity(text.len() + 1);
    let mut lengths = Vec::with_capacity(frag.char_range.len() + 1);
    let mut positions = Vec::with_capacity(frag.char_range.len() + 1);
    let mut widths = Vec::with_capacity(frag.char_range.len() + 1);
    let mut rtl = src.directions(frag);
    for (i, c) in text.chars().enumerate() {
        let offset = frag.char_range.start + i;
        match spoken_atom(src, offset, c).or_else(|| spoken_token(src, offset, c)) {
            Some(text) => {
                value.push_str(text);
                lengths.push(text.len() as u8);
            }
            None => {
                value.push(c);
                lengths.push(c.len_utf8() as u8);
            }
        }
        let (left, width) = src.cell(frag, offset);
        positions.push(left);
        widths.push(width);
    }
    let words: String = text
        .chars()
        .enumerate()
        .map(|(i, c)| word_char(src, frag.char_range.start + i, c))
        .collect();
    let mut word_starts: Vec<usize> = Vec::new();
    let mut chars_before = 0;
    for word in words.split_word_bounds() {
        if crate::engine::segmentation::is_word(word) {
            word_starts.push(chars_before);
        }
        chars_before += word.chars().count();
    }
    if frag.hard_break {
        value.push('\n');
        lengths.push(1);
        positions.push(src.row_end(frag));
        widths.push(0.0);
        rtl.push(rtl.last().copied().unwrap_or(src.rtl));
    }
    Piece {
        start: frag.char_range.start,
        chars: frag.char_range.len(),
        x: 0.0,
        value,
        lengths,
        positions,
        widths,
        rtl,
        word_starts,
    }
}

fn band_run(index: usize, src: &Source<'_>, bounds: Option<Rect>) -> Option<TextRunNode> {
    let band = src.hiding.band.as_ref()?;
    let label = truncate_bytes(&band.label, MAX_CHARS_PER_RUN);
    if label.is_empty() {
        return None;
    }
    Some(TextRunNode {
        block: index,
        block_key: src.key,
        row: 0,
        chunk: 0,
        chunks_in_row: 1,
        char_start: 0,
        char_len: 1,
        value: label.to_owned(),
        character_lengths: vec![label.len() as u8],
        word_starts: vec![0],
        geometry: bounds.map(|bounds| RunGeometry {
            character_positions: vec![0.0],
            character_widths: vec![bounds.width],
            bounds,
        }),
        table: None,
        marker: None,
        drawn: Vec::new(),
        right_to_left: src.rtl,
        ends_paragraph: false,
    })
}

fn hidden_row_pieces(src: &Source<'_>, frag: &LineFragment) -> Vec<Piece> {
    let (s, e) = (frag.char_range.start, frag.char_range.end);
    let label_at = |offset: usize| {
        src.hiding
            .placeholder_at(offset)
            .filter(|placeholder| placeholder.extent() > 0.0)
            .map(|placeholder| truncate_bytes(&placeholder.label, MAX_CHARS_PER_RUN))
    };
    let preview = preview_in(src.drawn).unwrap_or_default();
    let shown = |offset: usize| {
        (!src.hiding.hides(offset) || label_at(offset).is_some()) && !preview.contains(&offset)
    };
    let mut stretches: Vec<(usize, usize)> = Vec::new();
    let mut i = s;
    while i < e {
        if !shown(i) {
            i += 1;
            continue;
        }
        let from = i;
        while i < e && shown(i) {
            i += 1;
        }
        stretches.push((from, i));
    }
    if stretches.is_empty() {
        stretches.push((s, s));
    }
    let chars: Vec<char> = src.text.chars().skip(s).take(e - s).collect();
    let directions = src.directions(frag);
    let last = stretches.len() - 1;
    let mut pieces: Vec<Piece> = Vec::with_capacity(stretches.len());
    for (n, &(from, to)) in stretches.iter().enumerate() {
        let mut piece = Piece {
            start: from,
            chars: to - from,
            x: frag.xs[from - s],
            value: String::new(),
            lengths: Vec::new(),
            positions: Vec::new(),
            widths: Vec::new(),
            rtl: Vec::new(),
            word_starts: Vec::new(),
        };
        let mut words = String::new();
        for offset in from..to {
            let c = chars[offset - s];
            let spoken = match label_at(offset).or_else(|| spoken_atom(src, offset, c)) {
                Some(text) => Some((text, SENTINEL)),
                None => spoken_token(src, offset, c).map(|text| (text, word_char(src, offset, c))),
            };
            match spoken {
                Some((text, word)) => {
                    piece.value.push_str(text);
                    piece.lengths.push(text.len() as u8);
                    words.push(word);
                }
                None => {
                    piece.value.push(c);
                    piece.lengths.push(c.len_utf8() as u8);
                    words.push(word_char(src, offset, c));
                }
            }
            let (left, width) = src.cell(frag, offset);
            piece.positions.push(left);
            piece.widths.push(width);
            piece.rtl.push(directions[offset - s]);
        }
        let mut chars_before = 0;
        for word in words.split_word_bounds() {
            if crate::engine::segmentation::is_word(word) {
                piece.word_starts.push(chars_before);
            }
            chars_before += word.chars().count();
        }
        if n == last && frag.hard_break {
            piece.value.push('\n');
            piece.lengths.push(1);
            piece.positions.push(src.row_end(frag));
            piece.widths.push(0.0);
            let rtl = piece.rtl.last().copied().unwrap_or(src.rtl);
            piece.rtl.push(rtl);
        }
        pieces.push(piece);
    }
    pieces
}

#[derive(Clone, Copy)]
struct RowPlace {
    left: f32,
    top: f32,
    height: f32,
}

#[allow(clippy::too_many_arguments)]
fn emit_row(
    out: &mut Out,
    index: usize,
    src: &Source<'_>,
    frag: &LineFragment,
    place: Option<RowPlace>,
    table: Option<&TablePosition>,
    pieces: &[Piece],
    cuts: &[usize],
) {
    let mut segments: Vec<(usize, usize, usize)> = Vec::new();
    for (p, piece) in pieces.iter().enumerate() {
        let total = piece.lengths.len();
        if total == 0 {
            segments.push((p, 0, 0));
            continue;
        }
        let mut edges = vec![0];
        edges.extend(
            cuts.iter()
                .filter_map(|&cut| cut.checked_sub(piece.start))
                .filter(|&cut| 0 < cut && cut < total),
        );
        edges.extend((1..total).filter(|&i| piece.rtl.get(i) != piece.rtl.get(i - 1)));
        edges.sort_unstable();
        edges.dedup();
        edges.push(total);
        for pair in edges.windows(2) {
            let mut cs = pair[0];
            while cs < pair[1] {
                let ce = (cs + MAX_CHARS_PER_RUN).min(pair[1]);
                segments.push((p, cs, ce));
                cs = ce;
            }
        }
    }
    let chunks_in_row = segments.len();
    let mut byte = (usize::MAX, 0);
    for (chunk, &(p, cs, ce)) in segments.iter().enumerate() {
        let piece = &pieces[p];
        if byte.0 != p {
            byte = (p, 0);
        }
        let byte_len: usize = piece.lengths[cs..ce].iter().map(|&l| l as usize).sum();
        let value = piece.value[byte.1..byte.1 + byte_len].to_owned();
        byte.1 += byte_len;
        let words = piece.word_starts.partition_point(|&w| w < cs)
            ..piece.word_starts.partition_point(|&w| w < ce);
        let laid = piece.start + cs;
        let right_to_left = piece.rtl.get(cs).copied().unwrap_or(src.rtl);
        let geometry = place.map(|place| {
            let lefts = &piece.positions[cs..ce];
            let widths = &piece.widths[cs..ce];
            let x0 = lefts
                .iter()
                .copied()
                .reduce(f32::min)
                .unwrap_or_else(|| piece.positions.get(cs).copied().unwrap_or(piece.x));
            let x1 = lefts
                .iter()
                .zip(widths)
                .map(|(left, width)| left + width)
                .reduce(f32::max)
                .unwrap_or(x0);
            let character_positions = if right_to_left {
                lefts
                    .iter()
                    .zip(widths)
                    .map(|(left, width)| x1 - (left + width))
                    .collect()
            } else {
                lefts.iter().map(|p| p - x0).collect()
            };
            RunGeometry {
                character_positions,
                character_widths: widths.to_vec(),
                bounds: Rect::new(place.left + x0, place.top, x1 - x0, place.height),
            }
        });
        out.runs.push(TextRunNode {
            block: index,
            block_key: src.key,
            row: frag.row,
            chunk,
            chunks_in_row,
            char_start: src.block_offset(laid),
            drawn: drawn_in(src, laid, piece.start + ce.min(piece.chars)),
            char_len: ce - cs,
            value,
            character_lengths: piece.lengths[cs..ce].to_vec(),
            word_starts: piece.word_starts[words]
                .iter()
                .map(|&w| (w - cs) as u8)
                .collect(),
            geometry,
            table: table.cloned().map(|mut t| {
                if !(frag.row == 0 && chunk == 0) {
                    t.description = None;
                }
                t
            }),
            marker: None,
            right_to_left,
            ends_paragraph: false,
        });
        out.laid.push(laid..piece.start + ce);
    }
}

/// Summary numbers for reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
#[doc(hidden)]
pub struct A11yStats {
    /// `TextRun` nodes.
    pub runs: usize,
    /// Characters over all runs.
    pub characters: usize,
    /// Rows that needed more than one chunk.
    pub chunked_rows: usize,
}

/// Count runs, characters and chunked rows.
#[doc(hidden)]
pub fn stats(runs: &[TextRunNode]) -> A11yStats {
    A11yStats {
        runs: runs.len(),
        characters: runs.iter().map(|r| r.character_lengths.len()).sum(),
        chunked_rows: runs
            .iter()
            .filter(|r| r.chunks_in_row > 1 && r.chunk == 0)
            .count(),
    }
}

/// A document position expressed the way AccessKit wants it: a run node
/// and a character index inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunPosition {
    /// Index into the run list `text_runs` produced.
    pub run: usize,
    /// Character index within that run.
    pub character_index: usize,
}

pub(crate) fn run_position_at(
    runs: &[TextRunNode],
    block: usize,
    offset: usize,
    inner: usize,
) -> Option<RunPosition> {
    let at = (offset, inner);
    let mut last: Option<RunPosition> = None;
    for (i, run) in runs.iter().enumerate() {
        if run.block != block {
            continue;
        }
        let first = run.block_offset(0);
        let end = run.block_offset(run.char_len);
        if first <= at && at < end {
            return Some(RunPosition {
                run: i,
                character_index: run.character_index(offset, inner),
            });
        }
        if first <= at {
            last = Some(RunPosition {
                run: i,
                character_index: run.character_index(offset, inner).min(run.char_len),
            });
        } else if last.is_none() {
            last = Some(RunPosition {
                run: i,
                character_index: 0,
            });
        }
    }
    last
}

/// The inverse of `run_position`: a run and a character index inside it
/// back to a document position.
///
/// What an accessibility client hands back when it moves the selection —
/// it names a node and an index into that node's value, and the editor
/// works in document positions. `run` indexes `runs`, so an adapter's
/// only share of the mapping is turning its platform's node id into that
/// index, which is the one part that cannot be neutral.
///
/// The `+ 1` is the block marker: a block occupies one position before
/// its first character ([`crate::extension::layout::DocumentLayout::block_start`] is
/// the marker's position), so the block's text starts one past it.
///
/// `None` when `run` is not a run of this list. An index past the run's
/// last character is clamped to its end rather than running into the next
/// block.
pub fn document_position(
    runs: &[TextRunNode],
    run: usize,
    character_index: usize,
    layout: &DocumentLayout,
) -> Option<usize> {
    document_end(runs, run, character_index, layout).map(|end| end.pos)
}

pub(crate) fn document_end(
    runs: &[TextRunNode],
    run: usize,
    character_index: usize,
    layout: &DocumentLayout,
) -> Option<crate::engine::drawn::TextEnd> {
    let run = runs.get(run)?;
    let (offset, inner) = run.block_offset(character_index.min(run.char_len));
    Some(crate::engine::drawn::TextEnd::new(
        layout.block_start(run.block) + 1 + offset,
        inner,
    ))
}

fn clamped_run_position(
    runs: &[TextRunNode],
    block: usize,
    offset: usize,
    inner: usize,
) -> Option<RunPosition> {
    if let Some(p) = run_position_at(runs, block, offset, inner) {
        return Some(p);
    }
    runs.first()?;
    if let Some(run) = runs.iter().position(|run| run.block > block) {
        return Some(RunPosition {
            run,
            character_index: 0,
        });
    }
    let last = runs.len() - 1;
    Some(RunPosition {
        run: last,
        character_index: runs[last].char_len,
    })
}

pub(crate) fn selection_runs_at(
    runs: &[TextRunNode],
    anchor: (usize, usize, usize),
    focus: (usize, usize, usize),
) -> Option<(RunPosition, RunPosition)> {
    Some((
        clamped_run_position(runs, anchor.0, anchor.1, anchor.2)?,
        clamped_run_position(runs, focus.0, focus.1, focus.2)?,
    ))
}
