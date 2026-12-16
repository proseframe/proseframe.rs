use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;

use crate::model::TableId;
use crate::view::glyphs::{locate_paint_row, row_glyphs_at};
use crate::view::layout::{BlockLayout, DecorationKind, DocumentLayout, Place, Rect};
use crate::view::shaper::{FontId, GlyphId, GlyphIndex, PaintGlyphs};
use crate::view::tables::{TableBox, TablePainting};
use crate::view::theme::{Color, Theme};
use crate::view::typography::Typography;

use super::moment::{Drawn, Moment};

/// The page just before a change of what is hidden or of the
/// presentation, recorded by the layout
/// ([`DocumentLayout::set_reflow_snapshots`],
/// [`DocumentLayout::take_reflow_snapshot`]).
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The [`DocumentLayout::reflow_changes`] count the change brought.
    pub change: u64,
    /// Where each block's box was, in document space.
    pub places: Vec<Place>,
    /// Each block's height, measured or estimated.
    pub heights: Vec<f32>,
    /// Whether each block took no room of its own: hidden whole (a band
    /// may stand in its place), or in a node the presentation collapsed.
    pub whole: Vec<bool>,
    /// The layout of each block that had one.
    pub layouts: Vec<Option<Rc<BlockLayout>>>,
    /// The content's height between the paddings
    /// ([`DocumentLayout::content_height`]).
    pub content_height: f32,
    /// Every table: its frame, header washes and hairlines as they were.
    pub tables: Vec<TableShot>,
    /// Each block's identity across edits ([`BlockLayout::key`]): what a
    /// block the change did not touch is found by on the page after an
    /// edit ([`DocumentLayout::animate_next_edit`]).
    pub keys: Vec<u64>,
    /// Each block's marker position.
    pub starts: Vec<usize>,
    /// Each block's text length, in characters.
    pub chars: Vec<usize>,
    pub(crate) letters: Vec<Option<u64>>,
    /// The gaps the presentation opened ([`crate::view::presentation`]),
    /// as they were placed.
    pub gaps: Vec<GapShot>,
    /// The document changed after this page was recorded, by an edit the
    /// host asked to animate ([`DocumentLayout::animate_next_edit`]): the
    /// page after is matched to this one by its text rather than by
    /// block and byte.
    pub edited: bool,
    /// The keys of the blocks whose content an edit changed since this page
    /// was recorded, sorted: a block whose key is here is matched by its
    /// text, every other block whose key survives is the same block.
    pub rewritten: Vec<u64>,
}

impl Snapshot {
    pub(super) fn shows(&self, index: usize) -> bool {
        !self.whole[index] && self.layouts[index].is_some()
    }

    pub(super) fn in_band(&self, k: f32, band: (f32, f32)) -> impl Iterator<Item = usize> + '_ {
        (0..self.places.len()).filter(move |&index| {
            let top = self.places[index].y + k;
            self.shows(index) && top < band.1 && top + self.heights[index] > band.0
        })
    }
}

/// One gap of the presentation as a [`Snapshot`] recorded it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapShot {
    /// Its index in the presentation's gaps.
    pub gap: usize,
    /// Its frame, document space ([`DocumentLayout::gap_frames`]).
    pub frame: Rect,
    /// The block above it that takes room, `None` at the top of the page.
    pub above: Option<usize>,
    /// The block below it that takes room, `None` at the end of the page.
    pub below: Option<usize>,
}

/// One table as a [`Snapshot`] recorded it.
#[derive(Clone, Debug)]
pub struct TableShot {
    /// Which table.
    pub id: TableId,
    /// Every block of every cell was hidden: it drew nothing.
    pub hidden: bool,
    /// What it drew, document space.
    pub painting: TablePainting,
    /// The first block of its first cell: what it moves with.
    pub first_block: Option<usize>,
}

impl TableShot {
    /// A table as it is placed now.
    pub fn of(table: &TableBox) -> TableShot {
        TableShot {
            id: table.id.clone(),
            hidden: table.hidden,
            painting: table.painting(),
            first_block: first_block(table),
        }
    }
}

fn first_block(table: &TableBox) -> Option<usize> {
    table
        .cells
        .iter()
        .filter_map(|cell| cell.blocks.first().copied())
        .min()
}

/// How a piece moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceKind {
    /// Keeps its row: slides from its old place to its new one.
    Slide,
    /// Moves to a later row: leaves its old line to the right and enters
    /// its new one from the left.
    Down,
    /// Moves to an earlier row: leaves its old line to the left and
    /// enters its new one from the right.
    Up,
    /// Hidden by the change: fades out where it was, riding with the
    /// piece before it on its row.
    Hide,
    /// Shown by the change: fades in where it is, riding with the piece
    /// before it on its row.
    Show,
    /// A row of a block hidden whole by the change: fades out.
    FoldOut,
    /// A row of a block shown whole by the change: fades in.
    FoldIn,
    /// Left over from a motion this one took over before it ended, and
    /// not on the page before or after this change (a word an earlier
    /// change was still fading out, the copy of a line change still on
    /// its old line): fades out from where it was drawn, moving as what
    /// it follows moves ([`Piece::follows`]).
    Leftover,
    /// Text an edit put in ([`DocumentLayout::animate_next_edit`]), or
    /// whose glyphs it changed: fades in where it is, riding with the
    /// piece before it on its row, as shown words do.
    Insert,
    /// Text an edit took out, or the old glyphs of text whose glyphs it
    /// changed: fades out where it was, riding with the piece before it on
    /// its row, as hidden words do. It is not in the document after the
    /// change: its glyphs' bytes are the page before's, and
    /// [`super::Moment::range`] has no box for it.
    Delete,
}

/// What a [`PieceKind::Leftover`] piece or a [`BlockRole::Leftover`]
/// block moves with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// Nothing: it fades where it is.
    Nothing,
    /// A glyph of this motion: an index into [`Reflow::glyphs`].
    Glyph(usize),
    /// A block of this motion: an index into [`Reflow::blocks`].
    Block(usize),
}

/// A stretch of glyphs that moves as one: on one row before and one row
/// after (the same one for a fade), with the same offset from each
/// other, drawn from one shaped line.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// The block it is drawn with: its block on the page after (a
    /// stand-in index for one an edit removed); for text an edit took
    /// out, the block of the page after it rides with.
    pub block: usize,
    /// How it moves.
    pub kind: PieceKind,
    /// Its glyphs: a range of [`Reflow::glyphs`].
    pub glyphs: Range<usize>,
    /// The row it was on before and the one it is on after.
    pub rows: (usize, usize),
    /// How far it moves, after less before. For a word that fades, how
    /// far the piece it rides with moves along the row (x) and its
    /// block's shift (y).
    pub moves: (f32, f32),
    /// Its block's vertical shift, after less before (for a block that
    /// fades whole, the shift of the block above that stays). After an
    /// edit, how far the line it leaves moves.
    pub shift: f32,
    /// How far the line it enters moves while it does: a piece changing
    /// lines enters riding with it, and so does text shown or put in.
    /// [`Piece::shift`] but after an edit that moves text from one block
    /// to another, whose two lines move apart.
    pub enter_shift: f32,
    /// The shaped line its glyphs are drawn from: an index into
    /// [`Reflow::lines`]. `None` for a piece of inline atoms alone.
    pub line: Option<usize>,
    /// The rules and code backgrounds under and over its glyphs, which
    /// move with it: a range of [`Reflow::decorations`].
    pub decorations: Range<usize>,
    /// Its opacity when the motion starts: 1, but for a leftover.
    pub opacity: f32,
    /// What a leftover moves with ([`Follow::Nothing`] for every other
    /// kind).
    pub follows: Follow,
}

/// A glyph of a piece where the piece rests: its new place for a piece
/// that is visible after the change, its old one for one hidden by it
/// (and, for a leftover, where it was drawn when the motion started).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceGlyph {
    /// The glyph index in its font.
    pub glyph: GlyphId,
    /// The face.
    pub font: FontId,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// x of the glyph origin, document space as it is after the change.
    pub x: f32,
    /// y of the baseline, the same space.
    pub y: f32,
    /// The ink, as the shaped run draws it.
    pub ink: Color,
    /// A color glyph.
    pub is_emoji: bool,
    /// Its character's byte in the block's text.
    pub byte_index: usize,
    /// How many glyphs before it in the block stand for the same byte (a
    /// cluster of several glyphs): with the block and the byte, what the
    /// glyph is found by on either page.
    pub cluster: u32,
    /// Where it is in its piece's shaped line ([`Piece::line`]).
    pub at: GlyphIndex,
    /// Its character's advance on the row.
    pub advance: f32,
    /// How far above the baseline its row's top is.
    pub above: f32,
    /// Its row's height.
    pub line_height: f32,
    /// An inline atom stands here rather than a glyph: its character
    /// offset in the block. Its cell is `advance` wide and the row tall.
    pub atom: Option<usize>,
    /// The room of an inline placeholder stands here rather than a glyph
    /// ([`crate::engine::hidden::Placeholder`]): its key. Its cell is
    /// `advance` wide and the row tall; nothing is drawn in it
    /// ([`super::Moment::placeholders`] says where it is, for the host).
    pub placeholder: Option<u64>,
}

impl SourceGlyph {
    /// Its character's cell on its row with the glyph origin at `(x, y)`.
    pub fn cell(&self, x: f32, y: f32) -> Rect {
        Rect::new(x, y - self.above, self.advance, self.line_height)
    }
}

/// A rule (an underline, a strikethrough) or the background behind inline
/// code that moves with a piece: where it is when the piece rests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PieceDecoration {
    /// Document space, with the piece at rest.
    pub rect: Rect,
    /// What it is, which is also its color.
    pub kind: DecorationKind,
    pub(crate) radius: f32,
    pub(crate) wave: Option<crate::view::rules::Wave>,
}

/// What a block does during the motion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockRole {
    /// Moves as one (or stays): its text drawn as laid out.
    Moves,
    /// Its box moves as one and its text, inline atoms and inline
    /// decorations in pieces.
    Pieces,
    /// Hidden whole by the change: fades out.
    FadesOut,
    /// Shown whole by the change: fades in.
    FadesIn,
    /// Left over from a motion this one took over, hidden before and after
    /// this change: fades out from where it was drawn, moving with the
    /// block it follows ([`BlockMotion::follows`]).
    Leftover,
}

/// One block in the motion: its layout and where its box goes.
#[derive(Clone, Debug)]
pub struct BlockMotion {
    /// The block's index on the page after; for a block an edit removed, an
    /// index past the last block of that page, its own in this motion.
    pub index: usize,
    /// The layout it is drawn from (the one before the change for a
    /// block that fades out or leaves the band).
    pub layout: Rc<BlockLayout>,
    /// Its layout before the change, when it was visible then.
    pub before: Option<Rc<BlockLayout>>,
    /// The layout its box is painted from: `layout`, but for a block in
    /// pieces, whose inline decorations move with the pieces and so are
    /// left out of it.
    pub paint: Rc<BlockLayout>,
    /// What it does.
    pub role: BlockRole,
    /// Its box's top-left at the start, document space after the change.
    pub from: (f32, f32),
    /// Its box's top-left at the end.
    pub to: (f32, f32),
    /// Its opacity at the start: 0 for a block that fades in, 1 for one
    /// that moves or fades out, what it was drawn at for a leftover.
    pub opacity: f32,
    /// The rules of a block drawn glyph by glyph that fades, relative to
    /// its box, when the text system's own are lost with the line it
    /// shaped ([`After::rules`]).
    pub rules: Vec<crate::view::layout::RunDecoration>,
    /// What a leftover moves with: an index into [`Reflow::blocks`].
    pub follows: Option<usize>,
    /// Its index on the page before the change, when it was on it: its
    /// own index but after an edit, which numbers blocks again
    /// ([`DocumentLayout::animate_next_edit`]). A block an edit removed
    /// has an `index` past the last block of the page after, so every
    /// block of a motion has an index of its own.
    pub index_before: Option<usize>,
}

/// One gap of the presentation in the motion ([`crate::view::presentation`]):
/// as it was and as it is, matched by the block below it. A gap on both
/// pages moves with that block and changes height; one only after opens,
/// one only before closes ([`super::Moment::gaps`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GapMotion {
    /// Its index in the presentation's gaps before the change and its
    /// frame then (document space after the change), when it was open.
    pub before: Option<(usize, Rect)>,
    /// Its index in the presentation's gaps after the change and its frame
    /// then, when it is open.
    pub after: Option<(usize, Rect)>,
    /// The block it rides with, an index of the page after (a removed
    /// block's stand-in after an edit): the block below it, or above it at
    /// the end of the page.
    pub rides: Option<usize>,
    /// It rides on the top of the block below (true), or on the bottom of
    /// the block above (false, at the end of the page).
    pub on_top: bool,
}

/// One table in the motion: its painting before and after the change.
#[derive(Clone, Debug)]
pub struct TableMotion {
    /// Which table.
    pub id: TableId,
    /// What it drew before (or, taking over a motion, was drawn as when
    /// this one started), `None` when it was hidden.
    pub from: Option<TablePainting>,
    /// What it draws after, `None` when it is hidden.
    pub to: Option<TablePainting>,
    /// Its opacity at the start.
    pub opacity: f32,
    /// The block it moves with when its painting does not change shape:
    /// its first cell's first block, an index of the document.
    pub first_block: Option<usize>,
}

/// The page after the change, as [`Reflow::new`] needs it.
#[derive(Clone, Copy, Debug)]
pub struct After<'a> {
    /// The scroll the frame after the change settled on.
    pub scroll: f32,
    /// The document-space band (after the change) the motion draws in:
    /// the frame's viewport and overscan. Blocks outside it before and
    /// after are left out.
    pub band: (f32, f32),
    /// The colors the glyphs are inked in.
    pub theme: &'a Theme,
    /// A view fitted to its content: its height before and after.
    pub fitted: Option<(f32, f32)>,
    /// Draw the underline and strikethrough rules of text painted glyph
    /// by glyph: true for a shaper that draws its own
    /// ([`crate::extension::shaper::Shaper::draws_decorations`]), whose rules
    /// are part of the shaped line and are lost when glyphs are painted
    /// one at a time.
    pub rules: bool,
    /// The motion this one takes over, drawn where it was when the change
    /// came: the new motion starts from there instead of from the page
    /// the change was made to, and a spring keeps the velocity it had.
    pub interrupted: Option<&'a Moment>,
}

/// One change of what is hidden, matched: every block, piece and table
/// that moves, and where from and to.
///
/// Built by a front end's [`super::Driver`]; build one yourself with
/// [`Reflow::new`] to draw the motion your own way, and evaluate it at
/// any progress with [`Moment::new`]: its glyphs ([`Moment::glyphs`]),
/// blocks ([`Moment::blocks`]), atoms, decorations, tables and height.
#[derive(Clone, Debug)]
pub struct Reflow {
    /// The blocks the motion draws, in document order (leftovers last).
    pub blocks: Vec<BlockMotion>,
    /// The pieces, block by block (leftovers last).
    pub pieces: Vec<Piece>,
    /// Every piece's glyphs, where the piece rests.
    pub glyphs: Vec<SourceGlyph>,
    /// The shaped lines the glyphs are drawn from.
    pub lines: Vec<PaintGlyphs>,
    /// The pieces' rules and code backgrounds.
    pub decorations: Vec<PieceDecoration>,
    /// The tables in the band, before and after.
    pub tables: Vec<TableMotion>,
    /// More words shown than hidden: the words' timeline is mirrored.
    pub words_growing: bool,
    /// More blocks shown whole than hidden: the blocks' timeline is
    /// mirrored.
    pub blocks_growing: bool,
    /// Some block was hidden or shown whole: the page slides on the
    /// blocks' timeline.
    pub folds: bool,
    /// A view fitted to its content: its height before and after.
    pub height: Option<(f32, f32)>,
    /// The gaps the presentation opens, before and after.
    pub gaps: Vec<GapMotion>,
    /// After an edit ([`DocumentLayout::animate_next_edit`]): which
    /// document positions of the page before are which of the page after.
    /// `None` when the document did not change.
    pub edit: Option<Rc<super::EditMap>>,
    pub(crate) starts: BTreeMap<usize, usize>,
    pub(crate) glyph_origins: Vec<Option<(usize, usize, u32)>>,
    pub(crate) glyph_piece: Vec<usize>,
    pub(crate) block_pieces: HashMap<usize, Vec<usize>>,
    pub(crate) glyph_offsets: Vec<Offset>,
    pub(crate) block_offsets: Vec<Offset>,
    pub(crate) height_offset: Offset,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Offset {
    pub dx: f32,
    pub dy: f32,
    pub da: f32,
    pub vx: f32,
    pub vy: f32,
}

impl Offset {
    pub(crate) fn at(&self, carry: (f32, f32, f32)) -> (f32, f32, f32) {
        (
            self.dx * carry.0 + self.vx * carry.1,
            self.dy * carry.0 + self.vy * carry.1,
            self.da * carry.2,
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct RowGlyph {
    pub(super) row: usize,
    pub(super) line: Option<usize>,
    pub(super) at: GlyphIndex,
    pub(super) glyph: GlyphId,
    pub(super) font: FontId,
    pub(super) font_size: f32,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) byte_index: usize,
    pub(super) is_emoji: bool,
    pub(super) advance: f32,
    pub(super) above: f32,
    pub(super) line_height: f32,
    pub(super) atom: Option<usize>,
    pub(super) placeholder: Option<u64>,
}

pub(super) fn glyphs_of(layout: &BlockLayout, origin: (f32, f32)) -> Vec<RowGlyph> {
    let mut out = Vec::new();
    if layout.hiding.whole {
        return out;
    }
    let chars: Vec<usize> = layout.text.char_indices().map(|(b, _)| b).collect();
    let char_of = |byte: usize| chars.partition_point(|b| *b < byte);
    let line_height = layout.style.line_height;
    for row in 0..layout.rows() {
        let line =
            locate_paint_row(layout.paint.iter().map(|p| (p.row, p.rows())), row).map(|(i, _)| i);
        let row_top = origin.1 + layout.text_y + layout.row_top(row);
        let baseline = layout.baseline_y(origin.1, row);
        let fragment = layout.fragment_at_row(row);
        let advance = |c: usize| {
            fragment
                .and_then(|f| {
                    let i = c.checked_sub(f.char_range.start)?;
                    Some((f.xs.get(i + 1)? - f.xs.get(i)?).abs())
                })
                .unwrap_or(0.0)
        };
        let start = out.len();
        let mut walk = row_glyphs_at(layout, origin.0, origin.1, row);
        while let Some(g) = walk.next() {
            out.push(RowGlyph {
                row,
                line: line.map(|_| walk.last_line()),
                at: walk.last_index(),
                glyph: g.glyph,
                font: g.font,
                font_size: g.font_size,
                x: g.x,
                y: g.y,
                byte_index: g.byte_index,
                is_emoji: g.is_emoji,
                advance: advance(char_of(g.byte_index)),
                above: g.y - row_top,
                line_height,
                atom: None,
                placeholder: None,
            });
        }
        let atoms = layout
            .atoms
            .iter()
            .map(|atom| (atom.offset, Some(atom.offset), None));
        let rooms = layout
            .placeholders
            .iter()
            .filter(|laid| laid.placeholders != 0)
            .map(|laid| (laid.offset, None, Some(laid.placeholder.key)));
        for (offset, atom, placeholder) in atoms.chain(rooms) {
            let Some((cell_row, x0, x1)) = layout.atom_box(offset) else {
                continue;
            };
            if cell_row != row {
                continue;
            }
            let Some(byte) = chars.get(offset).copied() else {
                continue;
            };
            let x = origin.0 + layout.text_x + x0;
            let cell = RowGlyph {
                row,
                line,
                at: GlyphIndex::default(),
                glyph: GlyphId(0),
                font: FontId(0),
                font_size: layout.style.font_size,
                x,
                y: baseline,
                byte_index: byte,
                is_emoji: false,
                advance: (x1 - x0).max(0.0),
                above: baseline - row_top,
                line_height,
                atom,
                placeholder,
            };
            let at = start + out[start..].partition_point(|g| g.x <= x);
            out.insert(at, cell);
        }
    }
    out
}

const PLACEHOLDER_CLUSTER: u32 = u32::MAX;

pub(super) fn keys(glyphs: &[RowGlyph]) -> Vec<(usize, u32)> {
    let mut out = Vec::with_capacity(glyphs.len());
    let mut last: Option<(usize, u32)> = None;
    for g in glyphs {
        let byte = g.byte_index;
        if g.placeholder.is_some() {
            out.push((byte, PLACEHOLDER_CLUSTER));
            continue;
        }
        let k = match last {
            Some((b, k)) if b == byte => k + 1,
            _ => 0,
        };
        last = Some((byte, k));
        out.push((byte, k));
    }
    out
}

pub(super) struct Inks<'a> {
    layout: &'a BlockLayout,
    ends: Vec<usize>,
    theme: &'a Theme,
}

impl<'a> Inks<'a> {
    pub(super) fn new(layout: &'a BlockLayout, theme: &'a Theme) -> Inks<'a> {
        let mut end = 0;
        let ends = layout
            .runs
            .iter()
            .map(|run| {
                end += run.len;
                end
            })
            .collect();
        Inks {
            layout,
            ends,
            theme,
        }
    }

    fn at(&self, byte: usize) -> Color {
        let i = self.ends.partition_point(|end| *end <= byte);
        match self.layout.runs.get(i).or(self.layout.runs.last()) {
            Some(run) => run.ink(
                run.code || self.layout.style.mono,
                self.theme.text,
                self.theme.marks(),
            ),
            None => self.theme.text,
        }
    }
}

pub(super) fn source(g: &RowGlyph, key: (usize, u32), inks: &Inks<'_>) -> SourceGlyph {
    SourceGlyph {
        glyph: g.glyph,
        font: g.font,
        font_size: g.font_size,
        x: g.x,
        y: g.y,
        ink: inks.at(g.byte_index),
        is_emoji: g.is_emoji,
        byte_index: key.0,
        cluster: key.1,
        at: g.at,
        advance: g.advance,
        above: g.above,
        line_height: g.line_height,
        atom: g.atom,
        placeholder: g.placeholder,
    }
}

pub(super) const SAME_MOVE: f32 = 0.5;

#[derive(Clone, Copy)]
pub(super) struct Side<'a> {
    pub(super) layout: &'a Rc<BlockLayout>,
    pub(super) origin: (f32, f32),
}

#[derive(Clone, Copy)]
pub(super) struct Placed<'a> {
    pub(super) block: usize,
    pub(super) side: Side<'a>,
    pub(super) row: usize,
    pub(super) glyph: &'a RowGlyph,
    pub(super) key: (usize, u32),
}

fn placed<'a>(
    block: usize,
    side: Side<'a>,
    glyphs: &'a [RowGlyph],
    keys: &'a [(usize, u32)],
) -> impl Iterator<Item = Placed<'a>> {
    glyphs.iter().zip(keys).map(move |(glyph, &key)| Placed {
        block,
        side,
        row: glyph.row,
        glyph,
        key,
    })
}

pub(super) trait PieceRows {
    const EDIT: bool;
    fn kind(&self, a: usize, b: usize) -> PieceKind;
    fn old_row(&self, a: usize) -> (usize, f32);
    fn new_row(&self, b: usize) -> (usize, f32);
    fn host(&self, o: usize, pieces: &[Piece], piece_of_old: &[Option<usize>]) -> Option<usize>;
}

struct OneBlock {
    index: usize,
    shift: f32,
}

impl PieceRows for OneBlock {
    const EDIT: bool = false;

    fn kind(&self, a: usize, b: usize) -> PieceKind {
        match b.cmp(&a) {
            std::cmp::Ordering::Equal => PieceKind::Slide,
            std::cmp::Ordering::Greater => PieceKind::Down,
            std::cmp::Ordering::Less => PieceKind::Up,
        }
    }

    fn old_row(&self, a: usize) -> (usize, f32) {
        (a, self.shift)
    }

    fn new_row(&self, b: usize) -> (usize, f32) {
        (b, self.shift)
    }

    fn host(&self, _: usize, _: &[Piece], _: &[Option<usize>]) -> Option<usize> {
        Some(self.index)
    }
}

pub(super) struct Build<'a> {
    pub(super) theme: &'a Theme,
    pub(super) typography: &'a Typography,
    pub(super) rules: bool,
    pub(super) lines: HashMap<(usize, usize), usize>,
}

impl Reflow {
    /// Match the page before a change of what is hidden (`before`,
    /// scrolled to `before_scroll`) with `layout` as it is after, in the
    /// band `after` names. `None` when nothing moves, or when the
    /// document's blocks are not the ones the snapshot recorded.
    ///
    /// With [`After::interrupted`], the motion takes over that one: it
    /// starts every glyph, block, table and the height where they were
    /// drawn, fades out what that motion still drew and this one has no
    /// place for, and (on a spring) keeps their velocities.
    pub fn new(
        before: &Snapshot,
        before_scroll: f32,
        layout: &mut DocumentLayout,
        after: After<'_>,
    ) -> Option<Reflow> {
        if before.edited {
            return Reflow::from_edit(before, before_scroll, layout, after);
        }
        let count = layout.block_count();
        if before.places.len() != count
            || before.whole.len() != count
            || before.layouts.len() != count
        {
            return None;
        }
        let k = after.scroll - before_scroll;
        let hidden = layout.hidden().clone();
        let typography = layout.typography().clone();
        let drawn = after.interrupted.map(|moment| Drawn::of(moment, k));

        let mut play: BTreeMap<usize, Option<(Place, Rc<BlockLayout>)>> = BTreeMap::new();
        for (index, place, block) in layout.laid_out_places_in(after.band.0..after.band.1) {
            play.insert(index, Some((place, block)));
        }
        for index in before.in_band(k, after.band) {
            play.entry(index).or_insert(None);
        }
        if let Some(drawn) = &drawn {
            for index in drawn.block_indices().filter(|&index| index < count) {
                play.entry(index).or_insert(None);
            }
        }

        let mut out = Reflow::empty(after.fitted, None);
        let mut build = Build::new(&after, &typography);
        let (mut shown, mut hidden_glyphs) = (0usize, 0usize);
        let (mut folded_in, mut folded_out) = (0usize, 0usize);
        for (index, after_entry) in play {
            out.starts.insert(index, layout.block_start(index));
            let whole_before = before.whole[index];
            let whole_after = hidden.hides_block(index) || layout.is_collapsed(index);
            let before_origin = (before.places[index].x, before.places[index].y + k);
            let glyph_level = drawn.as_ref().is_some_and(|d| d.glyph_level(index));
            let motion = match (whole_before, whole_after) {
                (false, false) => match (after_entry, &before.layouts[index]) {
                    (Some((place, la)), Some(lb))
                        if la.renderer.is_none()
                            && ((!Rc::ptr_eq(lb, &la) && lb.hiding != la.hiding)
                                || glyph_level) =>
                    {
                        let (s, h) = out.pieces_of(
                            &mut build,
                            index,
                            Side {
                                layout: lb,
                                origin: before_origin,
                            },
                            Side {
                                layout: &la,
                                origin: (place.x, place.y),
                            },
                            place.y - before_origin.1,
                        );
                        shown += s;
                        hidden_glyphs += h;
                        let (from, to) = ((place.x, before_origin.1), (place.x, place.y));
                        build.motion(index, BlockRole::Pieces, la, Some(lb.clone()), from, to)
                    }
                    (Some((place, la)), lb) => {
                        let (from, to) = ((place.x, before_origin.1), (place.x, place.y));
                        build.motion(index, BlockRole::Moves, la, lb.clone(), from, to)
                    }
                    (None, Some(lb)) => {
                        let to = (before_origin.0, layout.block_top(index));
                        build.motion(
                            index,
                            BlockRole::Moves,
                            lb.clone(),
                            Some(lb.clone()),
                            before_origin,
                            to,
                        )
                    }
                    (None, None) => continue,
                },
                (true, false) => {
                    let Some((place, la)) = after_entry else {
                        continue;
                    };
                    let shift = anchor_shift(before, &hidden, layout, k, index);
                    folded_in += 1;
                    let to = (place.x, place.y);
                    out.fold(&mut build, index, PieceKind::FoldIn, &la, to, shift);
                    build.motion(
                        index,
                        BlockRole::FadesIn,
                        la,
                        None,
                        (to.0, to.1 - shift),
                        to,
                    )
                }
                (false, true) => {
                    let Some(lb) = before.layouts[index].clone() else {
                        continue;
                    };
                    let shift = anchor_shift(before, &hidden, layout, k, index);
                    folded_out += 1;
                    out.fold(
                        &mut build,
                        index,
                        PieceKind::FoldOut,
                        &lb,
                        before_origin,
                        shift,
                    );
                    let to = (before_origin.0, before_origin.1 + shift);
                    build.motion(
                        index,
                        BlockRole::FadesOut,
                        lb.clone(),
                        Some(lb),
                        before_origin,
                        to,
                    )
                }
                (true, true)
                    if let (Some((place, la)), Some(lb)) =
                        (after_entry.clone(), &before.layouts[index])
                        && la.hiding.band.is_some()
                        && lb.hiding.band.is_some() =>
                {
                    let (from, to) = ((place.x, before_origin.1), (place.x, place.y));
                    build.motion(index, BlockRole::Moves, la, Some(lb.clone()), from, to)
                }
                (true, true) => {
                    let Some(block) = drawn.as_ref().and_then(|drawn| drawn.block(index)) else {
                        continue;
                    };
                    let (layout, at) = (block.layout.clone(), block.origin);
                    BlockMotion {
                        opacity: block.alpha,
                        ..build.motion(index, BlockRole::Leftover, layout, None, at, at)
                    }
                }
            };
            out.blocks.push(motion);
        }
        out.words_growing = shown > hidden_glyphs;
        out.blocks_growing = folded_in > folded_out;
        out.folds = folded_in + folded_out > 0;
        out.tables_of(before, layout, after.band, k, drawn.as_ref());
        out.gaps = super::edit::gap_motions(&before.gaps, k, &layout.gap_frames_between(), Some);
        out.settle(drawn.as_ref())
    }

    pub(super) fn empty(height: Option<(f32, f32)>, edit: Option<Rc<super::EditMap>>) -> Reflow {
        Reflow {
            blocks: Vec::new(),
            pieces: Vec::new(),
            glyphs: Vec::new(),
            lines: Vec::new(),
            decorations: Vec::new(),
            tables: Vec::new(),
            words_growing: false,
            blocks_growing: false,
            folds: false,
            height,
            gaps: Vec::new(),
            edit,
            starts: BTreeMap::new(),
            glyph_origins: Vec::new(),
            glyph_piece: Vec::new(),
            block_pieces: HashMap::new(),
            glyph_offsets: Vec::new(),
            block_offsets: Vec::new(),
            height_offset: Offset::default(),
        }
    }

    pub(super) fn settle(mut self, drawn: Option<&Drawn>) -> Option<Reflow> {
        if let Some(drawn) = drawn {
            self.take_over(drawn);
        }
        self.glyph_piece = vec![0; self.glyphs.len()];
        for (p, piece) in self.pieces.iter().enumerate() {
            for g in piece.glyphs.clone() {
                self.glyph_piece[g] = p;
            }
            self.block_pieces.entry(piece.block).or_default().push(p);
        }
        self.moves().then_some(self)
    }

    pub(super) fn moves(&self) -> bool {
        let still = |(x, y): (f32, f32)| x.abs() < 0.01 && y.abs() < 0.01;
        self.folds
            || self.pieces.iter().any(|p| {
                !matches!(p.kind, PieceKind::Slide) || !still(p.moves) || p.shift.abs() >= 0.01
            })
            || self
                .blocks
                .iter()
                .any(|b| (b.from.0 - b.to.0).abs() >= 0.01 || (b.from.1 - b.to.1).abs() >= 0.01)
            || self
                .height
                .is_some_and(|(from, to)| (from - to).abs() >= 0.01)
            || self.tables.iter().any(|t| t.from != t.to)
            || self
                .gaps
                .iter()
                .any(|g| g.before.map(|(_, r)| r) != g.after.map(|(_, r)| r))
            || self
                .glyph_offsets
                .iter()
                .chain(&self.block_offsets)
                .chain(std::iter::once(&self.height_offset))
                .any(|o| *o != Offset::default())
    }

    pub(super) fn line(
        &mut self,
        build: &mut Build<'_>,
        layout: &Rc<BlockLayout>,
        line: Option<usize>,
    ) -> Option<usize> {
        let line = line?;
        let key = (Rc::as_ptr(layout) as usize, line);
        if let Some(i) = build.lines.get(&key) {
            return Some(*i);
        }
        let glyphs = layout.paint.get(line)?.line.clone();
        self.lines.push(glyphs);
        let i = self.lines.len() - 1;
        build.lines.insert(key, i);
        Some(i)
    }

    pub(super) fn fold(
        &mut self,
        build: &mut Build<'_>,
        index: usize,
        kind: PieceKind,
        layout: &Rc<BlockLayout>,
        origin: (f32, f32),
        shift: f32,
    ) {
        let inks = Inks::new(layout, build.theme);
        let glyphs = glyphs_of(layout, origin);
        let keys = keys(&glyphs);
        let mut i = 0;
        while i < glyphs.len() {
            let row = glyphs[i].row;
            let start = self.glyphs.len();
            let line = self.line(build, layout, glyphs[i].line);
            while i < glyphs.len() && glyphs[i].row == row {
                self.glyphs.push(source(&glyphs[i], keys[i], &inks));
                i += 1;
            }
            let at = self.decorations.len();
            self.pieces.push(Piece {
                block: index,
                kind,
                glyphs: start..self.glyphs.len(),
                rows: (row, row),
                moves: (0.0, shift),
                shift,
                enter_shift: shift,
                line,
                decorations: at..at,
                opacity: 1.0,
                follows: Follow::Nothing,
            });
        }
    }

    pub(super) fn pieces_of(
        &mut self,
        build: &mut Build<'_>,
        index: usize,
        before_side: Side<'_>,
        after_side: Side<'_>,
        shift: f32,
    ) -> (usize, usize) {
        let before = glyphs_of(before_side.layout, before_side.origin);
        let after = glyphs_of(after_side.layout, after_side.origin);
        let before_keys = keys(&before);
        let after_keys = keys(&after);
        let mut by_key: Vec<((usize, u32), usize)> = before_keys
            .iter()
            .enumerate()
            .map(|(i, key)| (*key, i))
            .collect();
        by_key.sort_unstable();
        let lookup = |key: (usize, u32)| {
            by_key
                .binary_search_by_key(&key, |(k, _)| *k)
                .ok()
                .map(|at| by_key[at].1)
        };
        let mut kept = vec![false; before.len()];
        let new: Vec<(Placed<'_>, Option<usize>)> = placed(index, after_side, &after, &after_keys)
            .map(|at| {
                let pair = lookup(at.key);
                if let Some(bi) = pair {
                    kept[bi] = true;
                }
                (at, pair)
            })
            .collect();
        let old: Vec<(Placed<'_>, bool)> = placed(index, before_side, &before, &before_keys)
            .zip(kept)
            .collect();
        self.glyph_pieces(build, &OneBlock { index, shift }, &new, &old)
    }

    pub(super) fn glyph_pieces<'a, R: PieceRows>(
        &mut self,
        build: &mut Build<'_>,
        rows: &R,
        new: &[(Placed<'a>, Option<usize>)],
        old: &[(Placed<'a>, bool)],
    ) -> (usize, usize) {
        let (shown_kind, hidden_kind) = if R::EDIT {
            (PieceKind::Insert, PieceKind::Delete)
        } else {
            (PieceKind::Show, PieceKind::Hide)
        };
        let first_piece = self.pieces.len();
        let mut rests: Vec<(Side<'a>, usize)> = Vec::new();
        let mut inks: HashMap<usize, Inks<'_>> = HashMap::new();
        let mut piece_of_old: Vec<Option<usize>> = vec![None; old.len()];
        let (mut shown, mut hidden) = (0, 0);
        let mut current: Option<(usize, usize, usize)> = None;
        let mut previous_old: Option<usize> = None;
        let mut last_slide: Option<(usize, f32)> = None;
        for (ng, pair) in new {
            let b = ng.row;
            if last_slide.is_some_and(|(row, _)| row != b) {
                last_slide = None;
            }
            let p = match *pair {
                Some(o) => {
                    let og = &old[o].0;
                    let a = og.row;
                    let moves = (ng.glyph.x - og.glyph.x, ng.glyph.y - og.glyph.y);
                    let continues = current.is_some_and(|(p, ca, cb)| {
                        let piece = &self.pieces[p];
                        matches!(
                            piece.kind,
                            PieceKind::Slide | PieceKind::Down | PieceKind::Up
                        ) && (ca, cb) == (a, b)
                            && previous_old.is_some_and(|prev| prev + 1 == o)
                            && (piece.moves.0 - moves.0).abs() < SAME_MOVE
                            && (piece.moves.1 - moves.1).abs() < SAME_MOVE
                    });
                    if !continues {
                        let ((row_a, shift_a), (row_b, shift_b)) =
                            (rows.old_row(a), rows.new_row(b));
                        let line = self.line(build, ng.side.layout, ng.glyph.line);
                        self.start_piece(
                            ng.block,
                            rows.kind(a, b),
                            (row_a, row_b),
                            moves,
                            shift_a,
                            line,
                        );
                        let p = self.pieces.len() - 1;
                        self.pieces[p].enter_shift = shift_b;
                        rests.push((ng.side, ng.glyph.row));
                        current = Some((p, a, b));
                    }
                    let (p, _, _) = current.expect("a piece was just made or continued");
                    if self.pieces[p].kind == PieceKind::Slide {
                        last_slide = Some((b, self.pieces[p].moves.0));
                    }
                    if R::EDIT {
                        self.glyph_origins
                            .push(Some((og.block, og.key.0, og.key.1)));
                    }
                    piece_of_old[o] = Some(p);
                    previous_old = Some(o);
                    p
                }
                None => {
                    shown += 1;
                    let continues = current
                        .is_some_and(|(p, _, cb)| self.pieces[p].kind == shown_kind && cb == b);
                    if !continues {
                        let ride = if R::EDIT {
                            last_slide.map(|(_, along)| along)
                        } else {
                            current
                                .filter(|&(p, _, cb)| {
                                    cb == b && self.pieces[p].kind == PieceKind::Slide
                                })
                                .map(|(p, _, _)| self.pieces[p].moves.0)
                        };
                        let (row_b, shift_b) = rows.new_row(b);
                        let line = self.line(build, ng.side.layout, ng.glyph.line);
                        self.start_piece(
                            ng.block,
                            shown_kind,
                            (row_b, row_b),
                            (ride.unwrap_or(0.0), shift_b),
                            shift_b,
                            line,
                        );
                        rests.push((ng.side, ng.glyph.row));
                        current = Some((self.pieces.len() - 1, usize::MAX, b));
                    }
                    if R::EDIT {
                        self.glyph_origins.push(None);
                    }
                    previous_old = None;
                    current.expect("a piece was just made or continued").0
                }
            };
            self.push_glyph(build, p, ng, &mut inks);
        }

        let mut current: Option<(usize, usize)> = None;
        for (o, (og, kept)) in old.iter().enumerate() {
            if *kept {
                current = None;
                continue;
            }
            let Some(host) = rows.host(o, &self.pieces, &piece_of_old) else {
                continue;
            };
            hidden += 1;
            let a = og.row;
            let continues = current.is_some_and(|(p, ca)| {
                self.pieces[p].kind == hidden_kind && ca == a && self.pieces[p].block == host
            });
            if !continues {
                let ride = o
                    .checked_sub(1)
                    .filter(|&prev| old[prev].0.row == a)
                    .and_then(|prev| piece_of_old[prev])
                    .map(|p| &self.pieces[p])
                    .filter(|piece| piece.kind == PieceKind::Slide)
                    .map_or(0.0, |piece| piece.moves.0);
                let (row_a, shift_a) = rows.old_row(a);
                let line = self.line(build, og.side.layout, og.glyph.line);
                self.start_piece(
                    host,
                    hidden_kind,
                    (row_a, row_a),
                    (ride, shift_a),
                    shift_a,
                    line,
                );
                rests.push((og.side, og.glyph.row));
                current = Some((self.pieces.len() - 1, a));
            }
            if R::EDIT {
                self.glyph_origins
                    .push(Some((og.block, og.key.0, og.key.1)));
            }
            let (p, _) = current.expect("a piece was just made or continued");
            self.push_glyph(build, p, og, &mut inks);
        }

        let mut inline: HashMap<usize, Vec<crate::view::layout::RunDecoration>> = HashMap::new();
        for (offset, (side, row)) in rests.into_iter().enumerate() {
            let decorations = inline
                .entry(Rc::as_ptr(side.layout) as usize)
                .or_insert_with(|| build.inline(side.layout));
            self.cut_decorations(build, first_piece + offset, side, row, decorations);
        }
        (shown, hidden)
    }

    fn push_glyph<'i, 'a: 'i, 'b: 'i>(
        &mut self,
        build: &mut Build<'b>,
        p: usize,
        at: &Placed<'a>,
        inks: &mut HashMap<usize, Inks<'i>>,
    ) {
        let layout = at.side.layout;
        let inks = inks
            .entry(Rc::as_ptr(layout) as usize)
            .or_insert_with(|| Inks::new(layout, build.theme));
        self.glyphs.push(source(at.glyph, at.key, inks));
        self.pieces[p].glyphs.end = self.glyphs.len();
        if self.pieces[p].line.is_none() {
            self.pieces[p].line = self.line(build, layout, at.glyph.line);
        }
    }

    pub(super) fn cut_decorations(
        &mut self,
        build: &Build<'_>,
        p: usize,
        side: Side<'_>,
        row: usize,
        decorations: &[crate::view::layout::RunDecoration],
    ) {
        let piece = &self.pieces[p];
        let glyphs = &self.glyphs[piece.glyphs.clone()];
        let (Some(first), Some(last)) = (glyphs.first(), glyphs.last()) else {
            return;
        };
        let (lo, hi) = (
            first.x.min(last.x),
            (last.x + last.advance).max(first.x + first.advance),
        );
        let start = self.decorations.len();
        for d in decorations.iter().filter(|d| d.row == row) {
            let rect = Rect::new(
                side.origin.0 + d.rect.x,
                side.origin.1 + d.rect.y,
                d.rect.width,
                d.rect.height,
            );
            let slack = build.typography.code_inset + 0.5;
            let left = if rect.x >= lo - slack { rect.x } else { lo };
            let right = if rect.right() <= hi + slack {
                rect.right()
            } else {
                hi
            };
            if right - left > 0.5 {
                self.decorations.push(PieceDecoration {
                    rect: Rect::new(left, rect.y, right - left, rect.height),
                    kind: d.kind,
                    radius: d.radius,
                    wave: d.wave,
                });
            }
        }
        self.pieces[p].decorations = start..self.decorations.len();
    }

    pub(super) fn start_piece(
        &mut self,
        block: usize,
        kind: PieceKind,
        rows: (usize, usize),
        moves: (f32, f32),
        shift: f32,
        line: Option<usize>,
    ) {
        let at = self.decorations.len();
        self.pieces.push(Piece {
            block,
            kind,
            glyphs: self.glyphs.len()..self.glyphs.len(),
            rows,
            moves,
            shift,
            enter_shift: shift,
            line,
            decorations: at..at,
            opacity: 1.0,
            follows: Follow::Nothing,
        });
    }

    pub(super) fn tables_of(
        &mut self,
        before: &Snapshot,
        layout: &mut DocumentLayout,
        band: (f32, f32),
        k: f32,
        drawn: Option<&Drawn>,
    ) {
        let in_band = |p: &TablePainting| p.frame.y < band.1 && p.frame.bottom() > band.0;
        let mut seen: HashMap<TableId, usize> = HashMap::new();
        let collapsed: Vec<bool> = (0..layout.tables().len())
            .map(|t| layout.table_is_collapsed(t))
            .collect();
        for (t, table) in layout.tables().iter().enumerate() {
            let to = (!table.hidden && !collapsed[t])
                .then(|| table.painting())
                .filter(in_band);
            let index = self.tables.len();
            seen.insert(table.id.clone(), index);
            self.tables.push(TableMotion {
                id: table.id.clone(),
                from: None,
                to,
                opacity: 1.0,
                first_block: first_block(table),
            });
        }
        for shot in &before.tables {
            let from = (!shot.hidden)
                .then(|| shifted(&shot.painting, k))
                .filter(in_band);
            match seen.get(&shot.id) {
                Some(&i) => self.tables[i].from = from,
                None => self.tables.push(TableMotion {
                    id: shot.id.clone(),
                    from,
                    to: None,
                    opacity: 1.0,
                    first_block: shot.first_block,
                }),
            }
        }
        if let Some(drawn) = drawn {
            for table in &mut self.tables {
                if let Some((painting, alpha)) = drawn.table(&table.id) {
                    table.from = Some(painting.clone());
                    table.opacity = *alpha;
                }
            }
        }
        self.tables.retain(|t| t.from.is_some() || t.to.is_some());
    }

    pub(super) fn take_over(&mut self, drawn: &Drawn) {
        let edited = self.edit.is_some();
        let old_to_new: HashMap<usize, usize> = self
            .blocks
            .iter()
            .filter_map(|b| Some((b.index_before?, b.index)))
            .collect();
        self.glyph_offsets = vec![Offset::default(); self.glyphs.len()];
        let mut known: BTreeMap<(usize, usize, u32), usize> = BTreeMap::new();
        for piece in &self.pieces {
            for g in piece.glyphs.clone() {
                let glyph = &self.glyphs[g];
                let key = if edited {
                    match self.glyph_origins.get(g).copied().flatten() {
                        Some(key) => key,
                        None => continue,
                    }
                } else {
                    (piece.block, glyph.byte_index, glyph.cluster)
                };
                known.entry(key).or_insert(g);
                let (start, alpha) = start_of(piece, glyph);
                if let Some(was) = drawn.glyph(key) {
                    self.glyph_offsets[g] = Offset {
                        dx: was.x - start.0,
                        dy: was.y - start.1,
                        da: was.alpha - alpha,
                        vx: was.vx,
                        vy: was.vy,
                    };
                } else if alpha > 0.0
                    && let Some(shift) = drawn.block_shift(key.0)
                {
                    self.glyph_offsets[g] = Offset {
                        dx: shift.dx,
                        dy: shift.dy,
                        da: 0.0,
                        vx: shift.vx,
                        vy: shift.vy,
                    };
                }
            }
        }
        self.block_offsets = self
            .blocks
            .iter()
            .map(
                |block| match block.index_before.and_then(|i| drawn.block(i)) {
                    Some(was) if block.role != BlockRole::Leftover => Offset {
                        dx: was.origin.0 - block.from.0,
                        dy: was.origin.1 - block.from.1,
                        da: was.alpha - block.opacity,
                        vx: was.vx,
                        vy: was.vy,
                    },
                    _ => Offset::default(),
                },
            )
            .collect();
        let block_of: HashMap<usize, usize> = self
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.index, i))
            .collect();
        let mut leftover_lines: HashMap<usize, usize> = HashMap::new();
        for left in drawn.leftovers(&known) {
            let followed = followed_glyph(&known, left.block, left.source.byte_index);
            let Some(block) = old_to_new
                .get(&left.block)
                .copied()
                .or_else(|| (!edited).then_some(left.block))
                .or_else(|| {
                    let g = followed?;
                    self.pieces
                        .iter()
                        .find(|p| p.glyphs.contains(&g))
                        .map(|p| p.block)
                })
                .or_else(|| {
                    self.blocks
                        .iter()
                        .find(|b| b.role == BlockRole::Pieces)
                        .map(|b| b.index)
                })
            else {
                continue;
            };
            let follows = followed
                .map(Follow::Glyph)
                .or_else(|| block_of.get(&block).map(|&b| Follow::Block(b)))
                .unwrap_or(Follow::Nothing);
            let line = left.line.as_ref().map(|line| {
                let key = std::ptr::from_ref(line.data()).cast::<()>() as usize;
                *leftover_lines.entry(key).or_insert_with(|| {
                    self.lines.push(line.clone());
                    self.lines.len() - 1
                })
            });
            let start = self.glyphs.len();
            self.glyphs.push(SourceGlyph {
                x: left.x,
                y: left.y,
                ..left.source
            });
            self.glyph_offsets.push(Offset::default());
            if edited {
                self.glyph_origins.push(None);
            }
            let at = self.decorations.len();
            self.pieces.push(Piece {
                block,
                kind: PieceKind::Leftover,
                glyphs: start..start + 1,
                rows: (0, 0),
                moves: (0.0, 0.0),
                shift: 0.0,
                enter_shift: 0.0,
                line,
                decorations: at..at,
                opacity: left.alpha,
                follows,
            });
        }
        for i in 0..self.blocks.len() {
            if self.blocks[i].role != BlockRole::Leftover {
                continue;
            }
            let index = self.blocks[i].index;
            self.blocks[i].follows = (0..self.blocks.len())
                .filter(|&j| {
                    self.blocks[j].role != BlockRole::Leftover && self.blocks[j].index < index
                })
                .max_by_key(|&j| self.blocks[j].index);
        }
        let leftover_blocks: Vec<usize> = self
            .pieces
            .iter()
            .filter(|p| p.kind == PieceKind::Leftover)
            .map(|p| p.block)
            .collect();
        for block in &mut self.blocks {
            if block.role == BlockRole::Moves && leftover_blocks.contains(&block.index) {
                block.role = BlockRole::Pieces;
                block.paint = without_inline(&block.layout);
            }
        }
        if let (Some((from, _)), Some((height, velocity))) = (self.height, drawn.height()) {
            self.height_offset = Offset {
                dx: 0.0,
                dy: height - from,
                da: 0.0,
                vx: 0.0,
                vy: velocity,
            };
        }
    }

    /// What glyph `g` ([`Reflow::glyphs`]) was on the page before the
    /// change: its block and its character's byte there. After a change
    /// of what is hidden, its own block and byte (`None` for a leftover of
    /// a motion taken over); after an edit, where the edit found it
    /// (`None` for text the edit put in).
    pub fn glyph_before(&self, g: usize) -> Option<(usize, usize)> {
        if self.edit.is_some() {
            return self
                .glyph_origins
                .get(g)
                .copied()
                .flatten()
                .map(|(block, byte, _)| (block, byte));
        }
        let piece = &self.pieces[*self.glyph_piece.get(g)?];
        (piece.kind != PieceKind::Leftover).then(|| (piece.block, self.glyphs[g].byte_index))
    }

    /// The piece glyph `g` ([`Reflow::glyphs`]) is in: an index into
    /// [`Reflow::pieces`].
    pub fn piece_of_glyph(&self, g: usize) -> Option<usize> {
        self.glyph_piece.get(g).copied()
    }

    pub(crate) fn block_slot(&self, index: usize) -> Option<usize> {
        self.blocks.iter().position(|m| m.index == index)
    }

    pub(crate) fn pieces_of_block(&self, index: usize) -> &[usize] {
        self.block_pieces.get(&index).map_or(&[], Vec::as_slice)
    }

    /// The spans of this motion's parts under `tuning`, and which of them
    /// it has.
    pub fn timeline(&self, tuning: &super::ReflowTuning) -> super::Timeline {
        let mut timeline = tuning.timeline(self.words_growing, self.blocks_growing, self.folds);
        timeline.words = self.pieces.iter().any(|p| {
            matches!(
                p.kind,
                PieceKind::Hide
                    | PieceKind::Show
                    | PieceKind::Leftover
                    | PieceKind::Insert
                    | PieceKind::Delete
            )
        });
        timeline.line_changes = self
            .pieces
            .iter()
            .any(|p| matches!(p.kind, PieceKind::Down | PieceKind::Up));
        timeline
    }

    /// How long the motion takes under `tuning`, in milliseconds
    /// ([`super::ReflowTuning::length_ms`]).
    pub fn length_ms(&self, tuning: &super::ReflowTuning) -> f32 {
        tuning.length_ms(&self.timeline(tuning))
    }

    /// How long the motion takes under `tuning`.
    pub fn length(&self, tuning: &super::ReflowTuning) -> std::time::Duration {
        tuning.length(&self.timeline(tuning))
    }
}

pub(crate) fn start_of(piece: &Piece, glyph: &SourceGlyph) -> ((f32, f32), f32) {
    let (dx, dy) = piece.moves;
    let s = piece.shift;
    match piece.kind {
        PieceKind::Slide | PieceKind::Down | PieceKind::Up => ((glyph.x - dx, glyph.y - dy), 1.0),
        PieceKind::Hide | PieceKind::FoldOut | PieceKind::Delete => ((glyph.x, glyph.y), 1.0),
        PieceKind::Show | PieceKind::Insert => ((glyph.x - dx, glyph.y - piece.enter_shift), 0.0),
        PieceKind::FoldIn => ((glyph.x, glyph.y - s), 0.0),
        PieceKind::Leftover => ((glyph.x, glyph.y), piece.opacity),
    }
}

fn followed_glyph(
    known: &BTreeMap<(usize, usize, u32), usize>,
    block: usize,
    byte: usize,
) -> Option<usize> {
    let same_block = |(key, _): &(&(usize, usize, u32), &usize)| key.0 == block;
    known
        .range(..(block, byte, 0))
        .next_back()
        .filter(same_block)
        .or_else(|| known.range((block, byte, 0)..).next().filter(same_block))
        .map(|(_, &g)| g)
}

impl<'a> Build<'a> {
    pub(super) fn new(after: &After<'a>, typography: &'a Typography) -> Build<'a> {
        Build {
            theme: after.theme,
            typography,
            rules: after.rules,
            lines: HashMap::new(),
        }
    }

    pub(super) fn motion(
        &self,
        index: usize,
        role: BlockRole,
        layout: Rc<BlockLayout>,
        before: Option<Rc<BlockLayout>>,
        from: (f32, f32),
        to: (f32, f32),
    ) -> BlockMotion {
        let fades = matches!(
            role,
            BlockRole::FadesIn | BlockRole::FadesOut | BlockRole::Leftover
        );
        BlockMotion {
            index,
            paint: if role == BlockRole::Pieces {
                without_inline(&layout)
            } else {
                layout.clone()
            },
            rules: if fades {
                self.block_rules(&layout)
            } else {
                Vec::new()
            },
            layout,
            before,
            role,
            from,
            to,
            opacity: if role == BlockRole::FadesIn { 0.0 } else { 1.0 },
            follows: None,
            index_before: Some(index),
        }
    }

    pub(super) fn inline(&self, layout: &BlockLayout) -> Vec<crate::view::layout::RunDecoration> {
        let mut out = layout.decorations.clone();
        if self.rules {
            out.extend(layout.rules(self.typography));
        }
        out
    }

    pub(super) fn block_rules(
        &self,
        layout: &BlockLayout,
    ) -> Vec<crate::view::layout::RunDecoration> {
        if self.rules {
            layout.rules(self.typography)
        } else {
            Vec::new()
        }
    }
}

pub(super) fn without_inline(layout: &Rc<BlockLayout>) -> Rc<BlockLayout> {
    if layout.decorations.is_empty() {
        return layout.clone();
    }
    let mut bare = BlockLayout::clone(layout);
    bare.decorations.clear();
    Rc::new(bare)
}

pub(crate) fn shifted(painting: &TablePainting, dy: f32) -> TablePainting {
    let move_rect = |r: &Rect| Rect::new(r.x, r.y + dy, r.width, r.height);
    TablePainting {
        frame: move_rect(&painting.frame),
        headers: painting.headers.iter().map(move_rect).collect(),
        rules: painting.rules.iter().map(move_rect).collect(),
    }
}

fn anchor_shift(
    before: &Snapshot,
    hidden: &crate::engine::hidden::Hidden,
    layout: &mut DocumentLayout,
    k: f32,
    index: usize,
) -> f32 {
    (0..index)
        .rev()
        .find(|&j| !before.whole[j] && !hidden.hides_block(j) && !layout.is_collapsed(j))
        .map_or(0.0, |j| layout.block_top(j) - (before.places[j].y + k))
}
