use crate::view::layout::{AtomByteMap, BlockLayout};
use crate::view::shaper::{FontId, GlyphId, GlyphIndex, ShapedLineData};

/// One glyph of a row with its baseline origin in document space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PositionedGlyph {
    /// The glyph index in its font.
    pub glyph: GlyphId,
    /// The face; resolve it with [`BlockLayout::fonts`] or
    /// [`crate::extension::layout::DocumentLayout::font_face`].
    pub font: FontId,
    /// Font size in logical pixels: its run's, which is smaller than the
    /// block's for a superscript set at a size of its own.
    pub font_size: f32,
    /// x of the glyph origin, document space.
    pub x: f32,
    /// y of the baseline, document space (the glyph's own vertical offset
    /// included).
    pub y: f32,
    /// UTF-8 byte index of the glyph's character in the block text
    /// ([`BlockLayout::text`]), whatever string the shaper was given. The
    /// hyphen drawn at the end of a hyphenated row
    /// ([`crate::view::typography::Hyphenation`]) stands for no character
    /// of the text: it is a glyph of the row's last character. A letter drawn
    /// in another case as several characters
    /// ([`crate::view::typography::TextCase`], `ß` as `SS`) has each of their
    /// glyphs as its own.
    pub byte_index: usize,
    /// A color glyph; it has no outline worth cutting.
    pub is_emoji: bool,
}

crate::model::pub_for_internals_item! {
    /// Which paint line holds a row and which of its wrapped rows it is:
    /// `(index into the paint lines, sub-row)`. `paint_rows` are `(first row,
    /// rows)` per paint line, in order.
    pub fn locate_paint_row(
        paint_rows: impl IntoIterator<Item = (usize, usize)>,
        row: usize,
    ) -> Option<(usize, usize)> {
        paint_rows
            .into_iter()
            .enumerate()
            .find(|(_, (first, rows))| row >= *first && row < first + rows)
            .map(|(i, (first, _))| (i, row - first))
    }
}

/// The glyphs of one row, a paint line at a time: left to right on a row
/// of left-to-right text, and on a row with right-to-left text each
/// directional run's glyphs, the runs in the text's order.
///
/// An explicit iterator rather than a stack of `flat_map`s: this runs
/// over every affected row of every frame that changes, so `next` is a
/// plain loop over the run and glyph indices with one comparison per
/// glyph and no allocation.
#[derive(Debug)]
pub struct RowGlyphs<'a> {
    layout: Option<&'a BlockLayout>,
    lines: std::ops::Range<usize>,
    block_left: f32,
    line: Option<&'a dyn ShapedLineData>,
    end: GlyphIndex,
    at: GlyphIndex,
    run_len: usize,
    text_left: f32,
    row_start_x: f32,
    baseline: f32,
    font_size: f32,
    start_byte: usize,
    bytes: Option<&'a AtomByteMap>,
    row_end: usize,
    row_last: usize,
    #[cfg(feature = "reflow")]
    last: GlyphIndex,
}

impl RowGlyphs<'_> {
    fn empty() -> RowGlyphs<'static> {
        RowGlyphs {
            layout: None,
            lines: 0..0,
            block_left: 0.0,
            line: None,
            end: GlyphIndex::default(),
            at: GlyphIndex::default(),
            run_len: 0,
            text_left: 0.0,
            row_start_x: 0.0,
            baseline: 0.0,
            font_size: 0.0,
            start_byte: 0,
            bytes: None,
            row_end: usize::MAX,
            row_last: 0,
            #[cfg(feature = "reflow")]
            last: GlyphIndex::default(),
        }
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn last_index(&self) -> GlyphIndex {
        self.last
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn last_line(&self) -> usize {
        self.lines.start
    }

    fn next_line(&mut self) -> bool {
        let Some(layout) = self.layout else {
            return false;
        };
        if self.lines.start + 1 >= self.lines.end {
            return false;
        }
        self.lines.start += 1;
        let Some(paint_line) = layout.paint.get(self.lines.start) else {
            return false;
        };
        let line = paint_line.line.data();
        if line.runs() == 0 {
            return self.next_line();
        }
        self.line = Some(line);
        self.at = GlyphIndex::default();
        self.end = GlyphIndex::END;
        self.run_len = line.run_len(0);
        self.text_left = self.block_left + layout.text_x + layout.line_left(paint_line);
        self.row_start_x = 0.0;
        self.start_byte = paint_line.start_byte;
        #[cfg(feature = "reflow")]
        {
            self.last = self.at;
        }
        true
    }

    #[inline]
    fn byte(&self, glyph: usize) -> Option<usize> {
        let shaped = self.start_byte + glyph;
        let real = match self.bytes {
            None => Some(shaped),
            Some(map) => map.real_byte(shaped),
        };
        real.map(|byte| {
            if byte >= self.row_end {
                self.row_last
            } else {
                byte
            }
        })
    }
}

impl Iterator for RowGlyphs<'_> {
    type Item = PositionedGlyph;

    fn next(&mut self) -> Option<PositionedGlyph> {
        loop {
            let line = self.line?;
            if self.at >= self.end {
                if self.next_line() {
                    continue;
                }
                return None;
            }
            if self.at.glyph >= self.run_len {
                self.at = GlyphIndex {
                    run: self.at.run + 1,
                    glyph: 0,
                };
                if self.at.run >= line.runs() {
                    if self.next_line() {
                        continue;
                    }
                    return None;
                }
                self.run_len = line.run_len(self.at.run);
                self.font_size = line.run_font_size(self.at.run);
                continue;
            }
            let glyph = line.glyph(self.at)?;
            #[cfg(feature = "reflow")]
            {
                self.last = self.at;
            }
            self.at.glyph += 1;
            let Some(byte_index) = self.byte(glyph.byte_index) else {
                continue;
            };
            return Some(PositionedGlyph {
                glyph: glyph.id,
                font: glyph.font,
                font_size: self.font_size,
                x: self.text_left + glyph.x - self.row_start_x,
                y: self.baseline + glyph.y,
                byte_index,
                is_emoji: glyph.is_emoji,
            });
        }
    }
}

/// The glyphs of `row` of a block whose top is at document-space
/// `block_top`, left to right. Empty for a row that has no glyphs (an
/// empty row, a row index past the block).
///
/// A block holding inline atoms is shaped from a *substituted* string
/// (each sentinel replaced by no-break spaces), as is a block drawn in
/// another case (its letters in that case), so the byte index a shaper
/// hands back indexes that string. It is mapped back through
/// [`BlockLayout::atom_bytes`] and the placeholder glyphs — which stand
/// for no character of the block — are dropped, so `byte_index` is
/// always an index into [`BlockLayout::text`].
pub fn row_glyphs(layout: &BlockLayout, block_top: f32, row: usize) -> RowGlyphs<'_> {
    row_glyphs_at(layout, 0.0, block_top, row)
}

/// [`row_glyphs`] for a block whose box is not at x 0: a **table cell's**
/// blocks are placed by the grid, so their glyph origins carry the
/// cell's left edge ([`crate::extension::layout::DocumentLayout::block_left`]) as
/// well as the block's own text inset.
pub fn row_glyphs_at(
    layout: &BlockLayout,
    block_left: f32,
    block_top: f32,
    row: usize,
) -> RowGlyphs<'_> {
    let Some((i, sub_row)) = locate_paint_row(layout.paint.iter().map(|p| (p.row, p.rows())), row)
    else {
        return RowGlyphs::empty();
    };
    let Some(paint_line) = layout.paint.get(i) else {
        return RowGlyphs::empty();
    };
    let same_row = layout.paint[i..]
        .iter()
        .take_while(|line| line.row == paint_line.row && line.rows() == 1)
        .count()
        .max(1);
    let bytes = (!layout.atom_bytes.is_identity()).then_some(&layout.atom_bytes);
    let (row_end, row_last) = layout
        .fragment_at_row(row)
        .and_then(|frag| {
            let last = layout.text[frag.byte_range.clone()]
                .char_indices()
                .next_back()?
                .0;
            Some((frag.byte_range.end, frag.byte_range.start + last))
        })
        .unwrap_or((usize::MAX, 0));
    let line = paint_line.line.data();
    let boundaries = line.wrap_boundaries();
    let at = sub_row
        .checked_sub(1)
        .map(|k| boundaries[k])
        .unwrap_or_default();
    let end = boundaries.get(sub_row).copied().unwrap_or(GlyphIndex::END);
    let row_start_x = line
        .glyph(at)
        .filter(|_| sub_row > 0)
        .map(|glyph| glyph.x)
        .unwrap_or(0.0);
    RowGlyphs {
        layout: Some(layout),
        lines: i..i + same_row,
        block_left,
        line: Some(line),
        end,
        at,
        run_len: line.run_len(at.run),
        text_left: block_left + layout.text_x + layout.line_left(paint_line),
        row_start_x,
        baseline: layout.baseline_y(block_top, row),
        font_size: line.run_font_size(at.run),
        start_byte: paint_line.start_byte,
        bytes,
        row_end,
        row_last,
        #[cfg(feature = "reflow")]
        last: at,
    }
}
