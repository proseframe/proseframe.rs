use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::model::TableId;
use crate::view::layout::{BlockLayout, DecorationKind, Rect};
use crate::view::shaper::{FontId, GlyphId, GlyphIndex, PaintGlyphs};
use crate::view::tables::TablePainting;
use crate::view::theme::Color;

use super::motion::{BlockRole, Follow, Offset, Piece, PieceKind, Reflow, SourceGlyph, shifted};
use super::timing::{Eval, ReflowTuning};

/// Which page a place is said of: the page as it was before the change,
/// or as it is after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The page before the change (where the motion starts).
    Before,
    /// The page after it (where the motion ends).
    After,
}

/// One glyph to draw at one progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphDraw {
    /// The block it is drawn with: its block on the page after (a
    /// stand-in index for one an edit removed, [`super::BlockMotion::index`]).
    pub block: usize,
    /// Its character's byte in the block's text; for text an edit took
    /// out ([`super::PieceKind::Delete`]), in the text of its block on the
    /// page before ([`Reflow::glyph_before`]).
    pub byte_index: usize,
    /// The shaped line it is drawn from: an index into [`Reflow::lines`].
    pub line: usize,
    /// Where it is in that line.
    pub at: GlyphIndex,
    /// The glyph index in its font (`GlyphId(0)` from a shaper that does
    /// not name its glyphs; see [`crate::extension::shaper::GlyphDetail`]).
    pub glyph: GlyphId,
    /// The face.
    pub font: FontId,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// x of the glyph origin, document space.
    pub x: f32,
    /// y of the baseline, document space.
    pub y: f32,
    /// The ink with the opacity applied to its alpha.
    pub color: Color,
    /// The opacity alone, 0..1: what multiplies the ink's alpha, for a
    /// front end that inks a glyph its own way.
    pub opacity: f32,
    /// A color glyph (it takes no ink: fade it by `opacity`).
    pub is_emoji: bool,
    /// The glyph it draws: an index into [`Reflow::glyphs`], for
    /// [`Reflow::glyph_before`].
    pub source: usize,
}

/// One block at one progress.
#[derive(Clone, Debug)]
pub struct BlockAt {
    /// The block's index.
    pub index: usize,
    /// The layout its box is painted from ([`super::BlockMotion::paint`]).
    pub layout: Rc<BlockLayout>,
    /// Its box's top-left, document space.
    pub origin: (f32, f32),
    /// Its opacity.
    pub alpha: f32,
    /// What it does.
    pub role: BlockRole,
}

/// An inline atom of a block in pieces, at one progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AtomAt {
    /// The block.
    pub block: usize,
    /// The atom's character offset in the block.
    pub offset: usize,
    /// Its cell, document space.
    pub bounds: Rect,
    /// Its opacity.
    pub opacity: f32,
}

/// A placeholder's room at one progress ([`Moment::placeholders`]): where
/// the host draws what it shows in it while the page moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaceholderAt {
    /// The block it is on, or stands in place of.
    pub block: usize,
    /// The application's key ([`crate::engine::hidden::Placeholder::key`]).
    pub key: u64,
    /// True for a band in place of blocks, false for room on a line.
    pub band: bool,
    /// Its room now, document space: as the layout gives it at rest
    /// ([`crate::extension::layout::PlaceholderBox::rect`]), moved.
    pub rect: Rect,
    /// How opaque to draw what is in it.
    pub opacity: f32,
}

/// A rule or a code background of a piece, at one progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecorationAt {
    /// Where, document space.
    pub rect: Rect,
    /// What it is, which is also its color.
    pub kind: DecorationKind,
    /// Its opacity.
    pub opacity: f32,
    pub(crate) radius: f32,
    pub(crate) wave: Option<crate::view::rules::Wave>,
}

/// A table at one progress.
#[derive(Clone, Debug, PartialEq)]
pub struct TableAt {
    /// Which table.
    pub id: TableId,
    /// Its frame, header washes and hairlines, document space.
    pub painting: TablePainting,
    /// Its opacity.
    pub opacity: f32,
}

/// A gap of the presentation at one progress ([`Moment::gaps`]): where a
/// host draws what it shows in the gap (a header above a block, a drop
/// indicator) while the page moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapAt {
    /// Its index in the presentation's gaps before the change, when it was
    /// open then.
    pub before: Option<usize>,
    /// Its index in the presentation's gaps after the change, when it is
    /// open then.
    pub after: Option<usize>,
    /// Its frame now, document space: it rides with the block below it
    /// (above it, at the end of the page) and its height runs from what it
    /// was to what it is, 0 for a gap only one page has.
    pub rect: Rect,
    /// How opaque to draw what is in it: 1 for a gap on both pages; a gap
    /// that opens fades in, one that closes fades out, on the timeline of
    /// blocks shown and hidden whole ([`super::ReflowTuning::blocks`]).
    pub opacity: f32,
}

/// Where a stretch of a range is drawn at one progress ([`Moment::range`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeAt {
    /// The block.
    pub block: usize,
    /// The stretch's box: as wide as its characters, as tall as its row,
    /// document space.
    pub rect: Rect,
    /// How opaque its characters are drawn.
    pub opacity: f32,
}

/// A motion at one progress: everything it draws then, and where any
/// place of either page is drawn then.
///
/// A front end's [`super::Driver`] keeps the moment of the frame it last
/// drew ([`super::Driver::moment`]), and an extension reads it while it
/// paints ([`crate::extension::Canvas::reflow`]) to make drawings of its own
/// follow the text: [`Moment::range`] for a stretch of text (a highlight,
/// a comment's underline), [`Moment::row`] for a row of either page (a
/// margin note beside a line), [`Moment::point`] for any place (an
/// annotation's anchor). Proseframe makes nobody's drawings follow; that
/// is the extension's call.
///
/// Built with [`Moment::new`] from a [`Reflow`] for anyone drawing the
/// motion their own way. Cheap to clone.
#[derive(Clone, Debug)]
pub struct Moment {
    reflow: Rc<Reflow>,
    tuning: ReflowTuning,
    eval: Eval,
    start: Eval,
}

impl Moment {
    /// `reflow` at progress `p` (0..1) under `tuning`.
    pub fn new(reflow: Rc<Reflow>, p: f32, tuning: &ReflowTuning) -> Moment {
        let timeline = reflow.timeline(tuning);
        Moment {
            eval: Eval::new(p, &timeline, tuning),
            start: Eval::new(0.0, &timeline, tuning),
            tuning: tuning.clone(),
            reflow,
        }
    }

    /// The same motion at progress `p`.
    #[must_use]
    pub fn at(&self, p: f32) -> Moment {
        Moment::new(self.reflow.clone(), p, &self.tuning)
    }

    /// The progress, 0..1.
    pub fn progress(&self) -> f32 {
        self.eval.p
    }

    /// The motion.
    pub fn reflow(&self) -> &Rc<Reflow> {
        &self.reflow
    }

    /// The numbers it is evaluated with.
    pub fn tuning(&self) -> &ReflowTuning {
        &self.tuning
    }

    /// Every glyph the motion draws now, block by block, into `out`
    /// (cleared first). Glyphs fully faded are left out.
    pub fn glyphs(&self, out: &mut Vec<GlyphDraw>) {
        out.clear();
        let reflow = &*self.reflow;
        for (p, piece) in reflow.pieces.iter().enumerate() {
            let Some(line) = piece.line else {
                continue;
            };
            for g in piece.glyphs.clone() {
                let glyph = &reflow.glyphs[g];
                if glyph.atom.is_some() || glyph.placeholder.is_some() {
                    continue;
                }
                self.copies(p, g, |x, y, alpha, _| {
                    if alpha <= 0.0 {
                        return;
                    }
                    out.push(GlyphDraw {
                        block: piece.block,
                        byte_index: glyph.byte_index,
                        line,
                        at: glyph.at,
                        glyph: glyph.glyph,
                        font: glyph.font,
                        font_size: glyph.font_size,
                        x,
                        y,
                        color: Color {
                            a: glyph.ink.a * alpha,
                            ..glyph.ink
                        },
                        opacity: alpha,
                        is_emoji: glyph.is_emoji,
                        source: g,
                    });
                });
            }
        }
    }

    /// The inline atoms of the blocks in pieces, where they are now (the
    /// atoms of a block that moves as one or fades whole are its own, at
    /// its box's place). Atoms fully faded are left out.
    pub fn atoms(&self) -> Vec<AtomAt> {
        let reflow = &*self.reflow;
        let mut out = Vec::new();
        for (p, piece) in reflow.pieces.iter().enumerate() {
            if matches!(
                piece.kind,
                PieceKind::FoldIn | PieceKind::FoldOut | PieceKind::Leftover | PieceKind::Delete
            ) {
                continue;
            }
            for g in piece.glyphs.clone() {
                let glyph = &reflow.glyphs[g];
                let Some(offset) = glyph.atom else {
                    continue;
                };
                self.copies(p, g, |x, y, alpha, _| {
                    if alpha > 0.0 {
                        out.push(AtomAt {
                            block: piece.block,
                            offset,
                            bounds: glyph.cell(x, y),
                            opacity: alpha,
                        });
                    }
                });
            }
        }
        out
    }

    /// The placeholders the motion draws ([`crate::engine::hidden::Placeholder`]),
    /// where their room is now and how opaque, for a host that draws in
    /// them to follow the text. Room on a line rides its piece as an
    /// inline atom does (two copies while it changes lines, each at its
    /// own opacity); room in a block that moves as one, or fades whole,
    /// and a band in place of hidden blocks, ride their block's box.
    /// Room fully faded is left out.
    pub fn placeholders(&self) -> Vec<PlaceholderAt> {
        let reflow = &*self.reflow;
        let mut out = Vec::new();
        for (p, piece) in reflow.pieces.iter().enumerate() {
            for g in piece.glyphs.clone() {
                let glyph = &reflow.glyphs[g];
                let Some(key) = glyph.placeholder else {
                    continue;
                };
                self.copies(p, g, |x, y, alpha, _| {
                    if alpha > 0.0 {
                        out.push(PlaceholderAt {
                            block: piece.block,
                            key,
                            band: false,
                            rect: glyph.cell(x, y),
                            opacity: alpha,
                        });
                    }
                });
            }
        }
        for (b, block) in reflow.blocks.iter().enumerate() {
            if block.role == BlockRole::Pieces {
                continue;
            }
            let alpha = self.block_alpha(b);
            if alpha <= 0.0 {
                continue;
            }
            let (x, y) = self.origin(b, &self.eval);
            let layout = &block.layout;
            if layout.hiding.whole {
                if let Some(band) = &layout.hiding.band
                    && layout.height > 0.0
                {
                    out.push(PlaceholderAt {
                        block: block.index,
                        key: band.key,
                        band: true,
                        rect: Rect::new(x, y, layout.width, layout.height),
                        opacity: alpha,
                    });
                }
                continue;
            }
            for laid in &layout.placeholders {
                if laid.placeholders == 0 {
                    continue;
                }
                let Some((row, x0, x1)) = layout.atom_box(laid.offset) else {
                    continue;
                };
                out.push(PlaceholderAt {
                    block: block.index,
                    key: laid.placeholder.key,
                    band: false,
                    rect: Rect::new(
                        x + layout.text_x + x0,
                        y + layout.text_y + layout.row_top(row),
                        x1 - x0,
                        layout.style.line_height,
                    ),
                    opacity: alpha,
                });
            }
        }
        out
    }

    /// The rules and code backgrounds of the pieces, where they are now.
    pub fn decorations(&self) -> Vec<DecorationAt> {
        let reflow = &*self.reflow;
        let mut out = Vec::new();
        for (p, piece) in reflow.pieces.iter().enumerate() {
            if piece.decorations.is_empty() {
                continue;
            }
            let Some(g) = piece.glyphs.clone().next() else {
                continue;
            };
            let rest = (reflow.glyphs[g].x, reflow.glyphs[g].y);
            self.copies(p, g, |x, y, alpha, _| {
                if alpha <= 0.0 {
                    return;
                }
                let (dx, dy) = (x - rest.0, y - rest.1);
                for d in &reflow.decorations[piece.decorations.clone()] {
                    out.push(DecorationAt {
                        rect: Rect::new(d.rect.x + dx, d.rect.y + dy, d.rect.width, d.rect.height),
                        kind: d.kind,
                        opacity: alpha,
                        radius: d.radius,
                        wave: d.wave,
                    });
                }
            });
        }
        out
    }

    /// Where each block's box is now, and how opaque.
    pub fn blocks(&self) -> Vec<BlockAt> {
        (0..self.reflow.blocks.len())
            .map(|b| self.block_at(b))
            .collect()
    }

    /// Where block `index` (of the document) is now, if the motion draws
    /// it.
    pub fn block(&self, index: usize) -> Option<BlockAt> {
        let b = self.reflow.blocks.iter().position(|m| m.index == index)?;
        Some(self.block_at(b))
    }

    fn block_at(&self, b: usize) -> BlockAt {
        let block = &self.reflow.blocks[b];
        BlockAt {
            index: block.index,
            layout: block.paint.clone(),
            origin: self.origin(b, &self.eval),
            alpha: self.block_alpha(b),
            role: block.role,
        }
    }

    /// The height of a view fitted to its content, now.
    pub fn height(&self) -> Option<f32> {
        let (from, to) = self.reflow.height?;
        let carry = self.reflow.height_offset.at(self.eval.carry);
        Some(lerp(from, to, self.eval.vertical) + carry.1)
    }

    /// The tables, where they are now.
    pub fn tables(&self) -> Vec<TableAt> {
        let reflow = &*self.reflow;
        let e = &self.eval;
        let moved = |index: Option<usize>, rest: (f32, f32)| -> f32 {
            index
                .and_then(|i| reflow.blocks.iter().position(|m| m.index == i))
                .map_or(0.0, |b| self.origin(b, e).1 - rest.1)
        };
        let rest_of = |index: Option<usize>, page: Page| -> (f32, f32) {
            index
                .and_then(|i| reflow.blocks.iter().find(|m| m.index == i))
                .map_or((0.0, 0.0), |m| match page {
                    Page::Before => m.from,
                    Page::After => m.to,
                })
        };
        let mut out = Vec::new();
        for table in &reflow.tables {
            let (painting, opacity) = match (&table.from, &table.to) {
                (Some(from), Some(to)) if same_shape(from, to) => (
                    lerp_painting(from, to, e.vertical),
                    1.0 - (1.0 - table.opacity) * e.carry.2,
                ),
                (Some(from), None) => (
                    shifted(
                        from,
                        moved(table.first_block, rest_of(table.first_block, Page::Before)),
                    ),
                    table.opacity * (1.0 - e.blocks),
                ),
                (None, Some(to)) => (
                    shifted(
                        to,
                        moved(table.first_block, rest_of(table.first_block, Page::After)),
                    ),
                    e.blocks,
                ),
                (_, Some(to)) => (
                    shifted(
                        to,
                        moved(table.first_block, rest_of(table.first_block, Page::After)),
                    ),
                    1.0,
                ),
                (None, None) => continue,
            };
            out.push(TableAt {
                id: table.id.clone(),
                painting,
                opacity: opacity.clamp(0.0, 1.0),
            });
        }
        out
    }

    /// The gaps the presentation opens ([`crate::view::presentation`]),
    /// before and after the change, where they are now and how opaque
    /// what is drawn in them should be: a gap on both pages moves with the
    /// block below it and changes height, one that opens grows from
    /// nothing and fades in, one that closes shrinks to nothing and fades
    /// out. A gap is matched across the change by the block below it, so
    /// after an edit a header drawn in a gap stays with the text it heads.
    pub fn gaps(&self) -> Vec<GapAt> {
        let reflow = &*self.reflow;
        let e = &self.eval;
        let mut out = Vec::with_capacity(reflow.gaps.len());
        for gap in &reflow.gaps {
            let (before, after) = (gap.before.map(|(_, r)| r), gap.after.map(|(_, r)| r));
            let (Some(rest), from_rect, to_rect) = (after.or(before), before, after) else {
                continue;
            };
            let (from_rect, to_rect) = (from_rect.unwrap_or(rest), to_rect.unwrap_or(rest));
            let height = lerp(
                before.map_or(0.0, |r| r.height),
                after.map_or(0.0, |r| r.height),
                e.vertical,
            )
            .max(0.0);
            let x = lerp(from_rect.x, to_rect.x, e.vertical);
            let width = lerp(from_rect.width, to_rect.width, e.vertical);
            let ride = gap
                .rides
                .and_then(|i| reflow.blocks.iter().position(|m| m.index == i));
            let rect = match ride {
                Some(b) => {
                    let block = &reflow.blocks[b];
                    let now = self.origin(b, e);
                    let carry = now.1 - lerp(block.from.1, block.to.1, e.vertical);
                    let (h_from, h_to) = (
                        block.before.as_ref().unwrap_or(&block.layout).height,
                        block.layout.height,
                    );
                    let (off_from, off_to) = if gap.on_top {
                        (
                            before.map(|r| block.from.1 - r.bottom()),
                            after.map(|r| block.to.1 - r.bottom()),
                        )
                    } else {
                        (
                            before.map(|r| r.y - (block.from.1 + h_from)),
                            after.map(|r| r.y - (block.to.1 + h_to)),
                        )
                    };
                    let (off_from, off_to) = (
                        off_from.or(off_to).unwrap_or(0.0),
                        off_to.or(off_from).unwrap_or(0.0),
                    );
                    let (h0, h1) = (
                        before.map_or(0.0, |r| r.height),
                        after.map_or(0.0, |r| r.height),
                    );
                    let ((top0, bottom0), (top1, bottom1)) = if gap.on_top {
                        let (b0, b1) = (block.from.1 - off_from, block.to.1 - off_to);
                        ((b0 - h0, b0), (b1 - h1, b1))
                    } else {
                        let (t0, t1) =
                            (block.from.1 + h_from + off_from, block.to.1 + h_to + off_to);
                        ((t0, t0 + h0), (t1, t1 + h1))
                    };
                    let top = lerp(top0, top1, e.vertical) + carry;
                    let bottom = lerp(bottom0, bottom1, e.vertical) + carry;
                    Rect::new(x, top, width, (bottom - top).max(0.0))
                }
                None => Rect::new(x, rest.bottom() - height, width, height),
            };
            let opacity = match (before, after) {
                (Some(_), Some(_)) => 1.0,
                (None, Some(_)) => e.blocks,
                _ => 1.0 - e.blocks,
            };
            out.push(GapAt {
                before: gap.before.map(|(i, _)| i),
                after: gap.after.map(|(i, _)| i),
                rect,
                opacity: opacity.clamp(0.0, 1.0),
            });
        }
        out
    }

    /// Where the characters of `range` (document positions) are drawn
    /// now: one box per stretch of them that moves as one, with its
    /// opacity. Characters hidden on both pages are not drawn and have no
    /// box (the room of a placeholder standing for them is
    /// [`Moment::placeholders`]); a block the motion does not draw is left
    /// out.
    pub fn range(&self, range: Range<usize>) -> Vec<RangeAt> {
        let reflow = &*self.reflow;
        let mut out: Vec<RangeAt> = Vec::new();
        for (b, block) in reflow.blocks.iter().enumerate() {
            let Some(&marker) = reflow.starts.get(&block.index) else {
                continue;
            };
            let first = marker + 1;
            let layout = &block.layout;
            let start = range.start.saturating_sub(first).min(layout.char_count);
            let end = range.end.saturating_sub(first).min(layout.char_count);
            if start >= end || range.end <= first {
                continue;
            }
            let at = out.len();
            if block.role == BlockRole::Moves {
                let origin = self.origin(b, &self.eval);
                for frag in &layout.fragments {
                    let lo = start.max(frag.char_range.start);
                    let hi = end.min(frag.char_range.end);
                    if lo >= hi {
                        continue;
                    }
                    let runs = layout.visual.row(frag.row);
                    for (x0, x1) in crate::view::layout::bidi::spans(frag, runs, lo..hi) {
                        let (x0, x1) = (x0.min(x1), x0.max(x1));
                        if x1 - x0 <= 0.0 {
                            continue;
                        }
                        out.push(RangeAt {
                            block: block.index,
                            rect: Rect::new(
                                origin.0 + layout.text_x + x0,
                                origin.1 + layout.text_y + layout.row_top(frag.row),
                                x1 - x0,
                                layout.style.line_height,
                            ),
                            opacity: 1.0,
                        });
                    }
                }
                continue;
            }
            let bytes: Vec<usize> = layout.text.char_indices().map(|(i, _)| i).collect();
            let (byte_start, byte_end) = (
                bytes.get(start).copied().unwrap_or(layout.text.len()),
                bytes.get(end).copied().unwrap_or(layout.text.len()),
            );
            for &p in reflow.pieces_of_block(block.index) {
                let piece = &reflow.pieces[p];
                if matches!(piece.kind, PieceKind::Delete | PieceKind::Leftover)
                    && reflow.edit.is_some()
                {
                    continue;
                }
                for g in piece.glyphs.clone() {
                    let glyph = &reflow.glyphs[g];
                    if glyph.placeholder.is_some()
                        || glyph.byte_index < byte_start
                        || glyph.byte_index >= byte_end
                    {
                        continue;
                    }
                    self.copies(p, g, |x, y, alpha, _| {
                        if alpha > 0.0 {
                            merge_into(
                                &mut out,
                                at,
                                RangeAt {
                                    block: block.index,
                                    rect: glyph.cell(x, y),
                                    opacity: alpha,
                                },
                            );
                        }
                    });
                }
            }
        }
        out
    }

    /// Where row `row` of block `index` on `page` is now: the row's box on
    /// that page, moved as the block's box has moved. `index` is the
    /// block's index on that page, which after an edit is not the same on
    /// both ([`super::BlockMotion::index_before`]). `None` for a block the
    /// motion does not draw, one that page does not show, or a row it
    /// does not have.
    pub fn row(&self, page: Page, index: usize, row: usize) -> Option<Rect> {
        let b = self.reflow.blocks.iter().position(|m| match page {
            Page::Before => m.index_before == Some(index),
            Page::After => m.index == index,
        })?;
        let layout = self.page_layout(b, page)?;
        if row >= layout.rows() {
            return None;
        }
        let origin = self.origin(b, &self.eval);
        Some(Rect::new(
            origin.0 + layout.text_x,
            origin.1 + layout.text_y + layout.row_top(row),
            layout.text_width,
            layout.style.line_height,
        ))
    }

    /// Where the point `(x, y)` of `page` (document space) is now: moved
    /// as the box of the block it is in has moved (the nearest block above
    /// it when it is between blocks). Unmoved when the motion draws no
    /// block of that page.
    pub fn point(&self, page: Page, x: f32, y: f32) -> (f32, f32) {
        let reflow = &*self.reflow;
        let mut best: Option<(usize, f32)> = None;
        for (b, block) in reflow.blocks.iter().enumerate() {
            let Some(layout) = self.page_layout(b, page) else {
                continue;
            };
            let top = match page {
                Page::Before => block.from.1,
                Page::After => block.to.1,
            };
            if y >= top + layout.height && best.is_some_and(|(_, t)| t > top) {
                continue;
            }
            let contains = y >= top && y < top + layout.height;
            let above = top <= y;
            match best {
                _ if contains => {
                    best = Some((b, top));
                    break;
                }
                Some((_, t)) if above && top > t => best = Some((b, top)),
                None => best = Some((b, top)),
                _ => {}
            }
        }
        let Some((b, _)) = best else {
            return (x, y);
        };
        let block = &reflow.blocks[b];
        let rest = match page {
            Page::Before => block.from,
            Page::After => block.to,
        };
        let now = self.origin(b, &self.eval);
        (x + now.0 - rest.0, y + now.1 - rest.1)
    }

    fn page_layout(&self, b: usize, page: Page) -> Option<&Rc<BlockLayout>> {
        let block = &self.reflow.blocks[b];
        match (page, block.role) {
            (Page::Before, BlockRole::FadesIn) | (Page::After, BlockRole::FadesOut) => None,
            (Page::After, BlockRole::Leftover) => None,
            (Page::Before, _) => block.before.as_ref().or(Some(&block.layout)),
            (Page::After, _) => Some(&block.layout),
        }
    }

    fn origin(&self, b: usize, e: &Eval) -> (f32, f32) {
        let block = &self.reflow.blocks[b];
        if block.role == BlockRole::Leftover {
            let (fx, fy) = block.follows.map_or((0.0, 0.0), |f| self.moved_block(f, e));
            return (block.from.0 + fx, block.from.1 + fy);
        }
        let carry = self
            .reflow
            .block_offsets
            .get(b)
            .map_or((0.0, 0.0, 0.0), |o| o.at(e.carry));
        (
            lerp(block.from.0, block.to.0, e.vertical) + carry.0,
            lerp(block.from.1, block.to.1, e.vertical) + carry.1,
        )
    }

    fn moved_block(&self, b: usize, e: &Eval) -> (f32, f32) {
        let now = self.origin(b, e);
        let then = self.origin(b, &self.start);
        (now.0 - then.0, now.1 - then.1)
    }

    fn block_alpha(&self, b: usize) -> f32 {
        let block = &self.reflow.blocks[b];
        let e = &self.eval;
        let carry = self
            .reflow
            .block_offsets
            .get(b)
            .map_or(0.0, |o| o.at(e.carry).2);
        let alpha = match block.role {
            BlockRole::Moves | BlockRole::Pieces => 1.0 + carry,
            BlockRole::FadesOut => 1.0 - e.blocks + carry,
            BlockRole::FadesIn => e.blocks + carry,
            BlockRole::Leftover => block.opacity * e.carry.2,
        };
        alpha.clamp(0.0, 1.0)
    }

    pub(crate) fn copies(&self, p: usize, g: usize, mut f: impl FnMut(f32, f32, f32, bool)) {
        self.copies_at(p, g, &self.eval, &mut f);
    }

    fn copies_at(&self, p: usize, g: usize, e: &Eval, f: &mut dyn FnMut(f32, f32, f32, bool)) {
        let reflow = &*self.reflow;
        let piece = &reflow.pieces[p];
        let glyph = &reflow.glyphs[g];
        let carry = reflow
            .glyph_offsets
            .get(g)
            .map_or((0.0, 0.0, 0.0), |o| o.at(e.carry));
        let mut primary = |(ox, oy): (f32, f32), alpha: f32| {
            f(
                glyph.x + ox + carry.0,
                glyph.y + oy + carry.1,
                (alpha + carry.2).clamp(0.0, 1.0),
                true,
            );
        };
        let (dx, dy) = piece.moves;
        let s = piece.shift;
        let enter = piece.enter_shift;
        match piece.kind {
            PieceKind::Slide => primary((-dx * (1.0 - e.along), -dy * (1.0 - e.vertical)), 1.0),
            PieceKind::Down | PieceKind::Up => {
                let dir = if piece.kind == PieceKind::Down {
                    1.0
                } else {
                    -1.0
                };
                primary(
                    (-dx + dir * e.travel * e.leave, -dy + s * e.vertical),
                    1.0 - e.leave_fade,
                );
                f(
                    glyph.x - dir * e.travel * (1.0 - e.enter),
                    glyph.y - enter * (1.0 - e.vertical),
                    e.enter_fade,
                    false,
                );
            }
            PieceKind::Hide | PieceKind::Delete => {
                primary((dx * e.along, s * e.vertical), 1.0 - e.words);
            }
            PieceKind::Show | PieceKind::Insert => {
                primary(
                    (-dx * (1.0 - e.along), -enter * (1.0 - e.vertical)),
                    e.words,
                );
            }
            PieceKind::FoldOut => primary((0.0, s * e.vertical), 1.0 - e.blocks),
            PieceKind::FoldIn => primary((0.0, -s * (1.0 - e.vertical)), e.blocks),
            PieceKind::Leftover => {
                let (fx, fy) = self.followed(piece, e);
                f(glyph.x + fx, glyph.y + fy, piece.opacity * e.carry.2, true);
            }
        }
    }

    fn followed(&self, piece: &Piece, e: &Eval) -> (f32, f32) {
        match piece.follows {
            Follow::Nothing => (0.0, 0.0),
            Follow::Block(b) => self.moved_block(b, e),
            Follow::Glyph(g) => {
                let p = self.reflow.glyph_piece.get(g).copied().unwrap_or(0);
                let place = |e: &Eval| {
                    let mut at = None;
                    self.copies_at(p, g, e, &mut |x, y, _, primary| {
                        if primary && at.is_none() {
                            at = Some((x, y));
                        }
                    });
                    at.unwrap_or((0.0, 0.0))
                };
                let (now, then) = (place(e), place(&self.start));
                (now.0 - then.0, now.1 - then.1)
            }
        }
    }
}

fn merge_into(out: &mut Vec<RangeAt>, from: usize, next: RangeAt) {
    if let Some(last) = out[from..].last_mut()
        && (last.rect.y - next.rect.y).abs() < 0.5
        && (last.rect.height - next.rect.height).abs() < 0.5
        && (last.opacity - next.opacity).abs() < 0.01
        && next.rect.x <= last.rect.right() + 0.5
        && next.rect.right() >= last.rect.x - 0.5
    {
        let left = last.rect.x.min(next.rect.x);
        let right = last.rect.right().max(next.rect.right());
        last.rect = Rect::new(left, last.rect.y, right - left, last.rect.height);
        return;
    }
    out.push(next);
}

fn same_shape(a: &TablePainting, b: &TablePainting) -> bool {
    a.headers.len() == b.headers.len() && a.rules.len() == b.rules.len()
}

fn lerp_rect(a: &Rect, b: &Rect, t: f32) -> Rect {
    Rect::new(
        lerp(a.x, b.x, t),
        lerp(a.y, b.y, t),
        lerp(a.width, b.width, t),
        lerp(a.height, b.height, t),
    )
}

fn lerp_painting(a: &TablePainting, b: &TablePainting, t: f32) -> TablePainting {
    TablePainting {
        frame: lerp_rect(&a.frame, &b.frame, t),
        headers: a
            .headers
            .iter()
            .zip(&b.headers)
            .map(|(a, b)| lerp_rect(a, b, t))
            .collect(),
        rules: a
            .rules
            .iter()
            .zip(&b.rules)
            .map(|(a, b)| lerp_rect(a, b, t))
            .collect(),
    }
}

pub(crate) fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

#[derive(Clone, Debug)]
pub(crate) struct DrawnGlyph {
    pub block: usize,
    pub x: f32,
    pub y: f32,
    pub alpha: f32,
    pub vx: f32,
    pub vy: f32,
    pub source: SourceGlyph,
    pub line: Option<PaintGlyphs>,
}

#[derive(Clone, Debug)]
pub(crate) struct DrawnBlock {
    pub origin: (f32, f32),
    pub alpha: f32,
    pub vx: f32,
    pub vy: f32,
    pub role: BlockRole,
    pub layout: Rc<BlockLayout>,
}

#[derive(Debug, Default)]
pub(crate) struct Drawn {
    glyphs: HashMap<(usize, usize, u32), DrawnGlyph>,
    extra: Vec<DrawnGlyph>,
    blocks: HashMap<usize, DrawnBlock>,
    shifts: HashMap<usize, Offset>,
    glyph_blocks: HashSet<usize>,
    height: Option<(f32, f32)>,
    tables: HashMap<TableId, (TablePainting, f32)>,
}

const VELOCITY_MS: f32 = 1.0;

impl Drawn {
    pub(crate) fn of(moment: &Moment, k: f32) -> Drawn {
        let reflow = &*moment.reflow;
        let length = reflow.length_ms(&moment.tuning).max(1.0);
        let p = moment.eval.p;
        let earlier_p = (p - VELOCITY_MS / length).max(0.0);
        let dt = (p - earlier_p) * length;
        let earlier = moment.at(earlier_p);
        let velocity = |now: f32, then: f32| if dt > 0.0 { (now - then) / dt } else { 0.0 };
        let mut drawn = Drawn::default();
        for (pi, piece) in reflow.pieces.iter().enumerate() {
            let line = piece.line.map(|l| reflow.lines[l].clone());
            for g in piece.glyphs.clone() {
                let mut now = Vec::new();
                moment.copies_at(pi, g, &moment.eval, &mut |x, y, a, _| now.push((x, y, a)));
                let mut then = Vec::new();
                earlier.copies_at(pi, g, &earlier.eval, &mut |x, y, a, _| then.push((x, y, a)));
                let glyph = reflow.glyphs[g];
                let key = (piece.block, glyph.byte_index, glyph.cluster);
                let gone = piece.kind == PieceKind::Delete;
                let mut copies: Vec<DrawnGlyph> = now
                    .iter()
                    .zip(&then)
                    .map(|(n, t)| DrawnGlyph {
                        block: piece.block,
                        x: n.0,
                        y: n.1 + k,
                        alpha: n.2,
                        vx: velocity(n.0, t.0),
                        vy: velocity(n.1, t.1),
                        source: glyph,
                        line: line.clone(),
                    })
                    .collect();
                copies.sort_by(|a, b| b.alpha.total_cmp(&a.alpha));
                let mut copies = copies.into_iter();
                if gone {
                    drawn.extra.extend(copies.filter(|c| c.alpha > 0.01));
                    continue;
                }
                if let Some(first) = copies.next() {
                    match drawn.glyphs.get(&key) {
                        Some(had) if had.alpha >= first.alpha => drawn.extra.push(first),
                        _ => {
                            if let Some(had) = drawn.glyphs.insert(key, first) {
                                drawn.extra.push(had);
                            }
                        }
                    }
                }
                drawn.extra.extend(copies.filter(|c| c.alpha > 0.01));
            }
        }
        for (b, block) in reflow.blocks.iter().enumerate() {
            let now = moment.origin(b, &moment.eval);
            let then = earlier.origin(b, &earlier.eval);
            let (vx, vy) = (velocity(now.0, then.0), velocity(now.1, then.1));
            if block.role == BlockRole::Moves {
                drawn.shifts.insert(
                    block.index,
                    Offset {
                        dx: now.0 - block.to.0,
                        dy: now.1 - block.to.1,
                        da: 0.0,
                        vx,
                        vy,
                    },
                );
            } else {
                drawn.glyph_blocks.insert(block.index);
            }
            drawn.blocks.insert(
                block.index,
                DrawnBlock {
                    origin: (now.0, now.1 + k),
                    alpha: moment.block_alpha(b),
                    vx,
                    vy,
                    role: block.role,
                    layout: block.layout.clone(),
                },
            );
        }
        if let (Some(now), Some(then)) = (moment.height(), earlier.height()) {
            drawn.height = Some((now, velocity(now, then)));
        }
        for table in moment.tables() {
            drawn
                .tables
                .insert(table.id, (shifted(&table.painting, k), table.opacity));
        }
        drawn
    }

    pub(crate) fn block_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.blocks
            .iter()
            .filter(|(_, b)| b.alpha > 0.0 || b.role == BlockRole::Moves)
            .map(|(i, _)| *i)
    }

    pub(crate) fn glyph_level(&self, index: usize) -> bool {
        self.glyph_blocks.contains(&index)
    }

    pub(crate) fn block(&self, index: usize) -> Option<&DrawnBlock> {
        self.blocks
            .get(&index)
            .filter(|b| b.alpha > 0.0 || b.role != BlockRole::Leftover)
    }

    pub(crate) fn block_shift(&self, index: usize) -> Option<Offset> {
        self.shifts.get(&index).copied()
    }

    pub(crate) fn glyph(&self, key: (usize, usize, u32)) -> Option<&DrawnGlyph> {
        self.glyphs.get(&key)
    }

    pub(crate) fn height(&self) -> Option<(f32, f32)> {
        self.height
    }

    pub(crate) fn table(&self, id: &TableId) -> Option<&(TablePainting, f32)> {
        self.tables.get(id)
    }

    pub(crate) fn leftovers<'a>(
        &'a self,
        known: &'a std::collections::BTreeMap<(usize, usize, u32), usize>,
    ) -> impl Iterator<Item = &'a DrawnGlyph> + 'a {
        self.glyphs
            .iter()
            .filter(|(key, g)| g.alpha > 0.01 && !known.contains_key(key))
            .map(|(_, g)| g)
            .chain(self.extra.iter().filter(|g| g.alpha > 0.01))
    }
}
