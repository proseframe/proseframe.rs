use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use crate::model::atoms::SENTINEL;
use crate::model::inline::TokenRole;
use crate::model::schema::BlockContent;
use crate::model::{
    Annotated, AttrValue, Block, ChangeMark, Document, InstanceId, ListNumbering, ListStyle, Mark,
    Payload, Schema, TableId, TokenBoundary, TokenSide, builtin,
};

use crate::engine::drawn::{Drawn, DrawnPreview, DrawnRun, TextEnd};
use crate::engine::hidden::{BlockHiding, Hidden, Hiding, Placeholder};
use crate::view::extension::{
    AtomInfo, BlockChange, BlockInfo, BlockParts, BlockRenderer, ColoredRange, InlineRenderer,
    MeasureText, Part, PartsBlock, ShaperText, TextBlock, TextColors,
};
use crate::view::inline::{
    InlineKind, InlineNodeInfo, InlineNodeView, NO_ATTRS, RendererView, Slack,
};
use crate::view::look::{Inked, Look, MarkRow, MarkedRun};
use crate::view::node::{
    self, ExposedNode, Insets, InsetsInvalidator, NodeInfo, NodeRef, NodeView, QuoteView,
};
use crate::view::shaper::{
    FontFace, FontId, LineFragment, PaintLine, RunPosition, ShapeRequest, ShapedMarker, Shaper,
    StyledRun,
};
use crate::view::tables::{self, TableBox};
use crate::view::theme::{Color, Theme};
use crate::view::typography::{BlockStyle, FontFeatures, LineStyle, Typography};

mod aligned;
pub(crate) mod bidi;
mod cased;
mod counted;
mod drawn;
mod hung;
mod hyphenated;
mod image;
mod presented;
mod spaced;
mod spoken;
mod starts;
mod tabbed;
mod wrapped;

pub use drawn::LaidOutDrawn;
pub(crate) use drawn::{block_offset_in, preview_in};
pub(crate) use spoken::SpokenBlock;
use spoken::{BlockText, Looked};

pub use image::NodeImage;

const ATOM_PLACEHOLDER: char = '\u{00A0}';

/// An inline atom in a laid-out block: what it is, where its sentinel is
/// and how wide the layout made it.
#[derive(Clone)]
pub struct LaidOutAtom {
    /// Character offset of the sentinel within the block's text.
    pub offset: usize,
    /// The atom's id (its family is `id.family()`).
    pub id: InstanceId,
    /// Its metadata.
    pub meta: Payload,
    /// Its fallback text: the `text` metadata, else the family name.
    pub text: String,
    /// What the view's own chip measured to: the fallback text at
    /// [`crate::view::typography::ChipStyle::text_scale`] plus the padding.
    pub default_width: f32,
    /// The width the chip or the renderer asked for, before it was
    /// rounded to a whole number of placeholders.
    pub requested_width: f32,
    /// How many placeholder characters the sentinel was shaped as.
    pub placeholders: usize,
    /// The application's renderer for this family, if one is registered;
    /// `None` draws the view's default chip.
    pub renderer: Option<Rc<dyn InlineRenderer>>,
    /// What the atom is measured and painted through
    /// ([`crate::extension::inline`], "Atoms"): the view registered for its
    /// family, else the one its renderer is wrapped in; `None` for the
    /// view's default chip.
    pub view: Option<Rc<dyn InlineNodeView>>,
}

impl std::fmt::Debug for LaidOutAtom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaidOutAtom")
            .field("offset", &self.offset)
            .field("id", &self.id)
            .field("text", &self.text)
            .field("requested_width", &self.requested_width)
            .field("placeholders", &self.placeholders)
            .field("renderer", &self.renderer.is_some())
            .field("view", &self.view.is_some())
            .finish()
    }
}

/// A boundary token of an inline container in a laid-out block
/// ([`crate::extension::inline`]): what its node's view asked for and the room
/// the layout gave it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct LaidOutToken {
    /// Character offset of the token within the block's text.
    pub offset: usize,
    /// The instance it is a token of (its node's type is `id.family()`).
    pub id: InstanceId,
    /// Which boundary it is.
    pub role: TokenRole,
    /// The node's characters in the block, its open token through its
    /// close, when the token pairs; `None` for a broken token, which is
    /// given no room.
    pub node: Option<Range<usize>>,
    /// The width the node's view asked for
    /// ([`crate::extension::inline::InlineNodeView::token_width`]); 0 for a
    /// broken token and for a type with no view.
    pub asked: f32,
    /// The width of one placeholder in the token's run font: the step the
    /// room is rounded up in.
    pub unit: f32,
    /// How many placeholder characters the token was shaped as: the
    /// smallest number at least [`Self::asked`] wide, never wider than a
    /// row.
    pub placeholders: usize,
    /// Where the rest of the room beyond [`Self::asked`] goes.
    pub slack: Slack,
    /// Whether the node's rows may break inside it
    /// ([`crate::extension::inline::InlineNodeView::wrap_inside`]).
    pub wrap_inside: bool,
    /// Whether a row may break just after the room
    /// ([`crate::extension::inline::InlineNodeView::break_after`]): its last
    /// placeholder is then shaped as a space. False for a token with no
    /// room.
    pub break_after: bool,
    /// True for a token that costs a press to cross and shows nothing
    /// when crossed: no room, and no change drawn while the caret is
    /// inside ([`crate::extension::inline`], "Invisible stops").
    pub invisible_stop: bool,
    /// What crossing it costs the caret, as its type declares
    /// ([`crate::model::InlineSpec::boundaries`]): the default
    /// [`TokenBoundary::Distinct`] for a broken token's, which folds
    /// either way ([`crate::engine::stops`]).
    pub boundary: TokenBoundary,
    /// What it reads as in the accessibility runs
    /// ([`crate::extension::inline::InlineNodeView::token_text`]); `None` reads
    /// as nothing.
    pub text: Option<String>,
    /// True for a token that costs a press to cross, has no room, and is
    /// shown only by its view's look while the caret is inside, which the
    /// view is held to ([`crate::extension::inline`], "Invisible stops").
    pub needs_caret_look: bool,
    /// Its node's attributes as its view was told them at this layout,
    /// shared by both tokens; `None` for a broken token and a type with no
    /// view. A change to them lays the block out again.
    pub attrs: Option<Rc<BTreeMap<String, AttrValue>>>,
}

impl LaidOutToken {
    /// True when the token pairs with its partner in the derived tree.
    pub fn paired(&self) -> bool {
        self.node.is_some()
    }

    /// Where the chrome goes inside a room from `x0` to `x1`: the asked
    /// width (or the whole room, when a row could not hold the asked
    /// width), with the slack placed as [`Self::slack`] says.
    pub fn chrome_in(&self, x0: f32, x1: f32) -> (f32, f32) {
        let room = (x1 - x0).max(0.0);
        let width = self.asked.clamp(0.0, room);
        let rest = room - width;
        let outer_first = self.role == TokenRole::Open;
        let start = match (self.slack, outer_first) {
            (Slack::Outer, true) | (Slack::Inner, false) => x0 + rest,
            (Slack::Outer, false) | (Slack::Inner, true) => x0,
            (Slack::Split, _) => x0 + rest / 2.0,
        };
        (start, start + width)
    }
}

/// A boundary token's room on its line, in document space
/// ([`DocumentLayout::token_room`]).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TokenRoom {
    /// The token's position in the document.
    pub pos: usize,
    /// The instance it is a token of.
    pub id: InstanceId,
    /// Which boundary it is.
    pub role: TokenRole,
    /// The block it is on.
    pub block: usize,
    /// The room the layout gave it: whole placeholders, a row tall.
    pub room: Rect,
    /// The part of the room the chrome takes: as wide as asked (or as the
    /// room, when the room is narrower), placed by the slack.
    pub chrome: Rect,
    /// The width the node's view asked for.
    pub asked: f32,
}

/// An inline placeholder in a laid-out block: room held on the line in
/// place of hidden text ([`crate::engine::hidden::Placeholder`]).
#[derive(Clone, Debug, PartialEq)]
pub struct LaidOutPlaceholder {
    /// Character offset, within the block's text, of the hidden run's
    /// first character, which the placeholder is shaped in place of.
    pub offset: usize,
    /// The hidden run it stands for, as character offsets in the block's
    /// text (clipped to it).
    pub span: Range<usize>,
    /// What the application asked for.
    pub placeholder: Placeholder,
    /// How many placeholder characters the room was shaped as.
    pub placeholders: usize,
}

/// A placeholder on screen: room the layout held in place of hidden text
/// ([`crate::engine::hidden::Placeholder`]), for an extension to paint and
/// to take clicks on.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceholderBox {
    /// Where, in document space: the room on its line, a row tall, or the
    /// band between blocks, the block's width.
    pub rect: Rect,
    /// The run of hidden text it stands for, in document positions.
    pub range: crate::model::Range,
    /// The block it is on, or stands in place of.
    pub block: usize,
    /// True for a band in place of blocks, false for room on a line.
    pub band: bool,
    /// What the application asked for, its label and key included.
    pub placeholder: Placeholder,
}

/// A part of a laid-out block ([`crate::extension::BlockParts`]):
/// where its text starts, its first row and the room held above it for
/// its header.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidOutPart {
    /// Character offset, within the block's laid-out text, of the part's
    /// first character.
    pub offset: usize,
    /// The part's first row.
    pub first_row: usize,
    /// The header room, relative to the block's top-left corner: the
    /// block's text width, as tall as the part asked, just above the
    /// part's first row.
    pub header: Rect,
    /// The application's key for the part.
    pub key: u64,
    pub(crate) above: f32,
    pub(crate) lift: f32,
}

/// A part's header room on screen ([`crate::extension::BlockParts`]),
/// for an extension to paint the header into and take clicks on. The room
/// reads nothing to assistive technology: whoever paints the header
/// exposes it.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderBox {
    /// Where, in document space.
    pub rect: Rect,
    /// The block the part is in.
    pub block: usize,
    /// The document position of the part's first character.
    pub position: usize,
    /// The application's key for the part.
    pub key: u64,
}

/// Which character a caret belongs to where its position has two places.
///
/// A position at a soft wrap belongs to two rows: the end of the upper row
/// and the start of the lower one. `Downstream` (the default) draws it at
/// the start of the lower row; `Upstream` draws it at the end of the
/// upper row, which is what clicking past the end of a wrapped row gives,
/// as CoreText and browsers do. A position where a row changes direction
/// (an English word, then a Hebrew one) has two places on the row:
/// `Downstream` draws it at the leading edge of the character after it,
/// `Upstream` at the trailing edge of the character before it, which is
/// where the next letter of that character's direction would be typed.
/// Affinity is view state: the engine only ever sees the position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Affinity {
    /// At the start of the row after the wrap.
    #[default]
    Downstream,
    /// At the end of the row before the wrap.
    Upstream,
}

/// Where a caret is, in rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaretRow {
    /// Block index.
    pub block: usize,
    /// Row within the block.
    pub row: usize,
    /// x of the caret within the content column.
    pub x: f32,
    /// Document-space y of the row's top.
    pub y: f32,
    /// The row's height.
    pub line_height: f32,
}

/// An axis-aligned rectangle in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Rect {
    /// A rectangle.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// Right edge.
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    /// Bottom edge.
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// The rectangle moved by `(dx, dy)`.
    #[must_use]
    pub fn translated(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.width, self.height)
    }

    /// True when `other` lies within this rectangle (edges inclusive, with
    /// a small tolerance).
    pub fn contains_rect(&self, other: &Rect) -> bool {
        const EPS: f32 = 0.01;
        other.x >= self.x - EPS
            && other.y >= self.y - EPS
            && other.right() <= self.right() + EPS
            && other.bottom() <= self.bottom() + EPS
    }
}

/// A row of a block, as the geometry queries name one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowRef {
    /// Block index.
    pub block: usize,
    /// Row within the block.
    pub row: usize,
}

/// A glyph-box-tall rectangle of a range on one row, with block metadata:
/// the rectangle is `ascent + descent` tall at the row's font, not
/// line-height tall, and it knows the block it is in and whether it
/// starts at the block's left edge, so a shape drawn around a range can
/// run its padding out to the paragraph edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphRect {
    /// The rectangle in document space.
    pub rect: Rect,
    /// Which row of which block.
    pub row: RowRef,
    /// The block's left edge (its text inset), in document space.
    pub block_left: f32,
    /// The block's right edge (the content width), in document space.
    pub block_right: f32,
    /// Left edge of the block's first line: `block_left` plus the
    /// first-line indent it was laid out with
    /// ([`BlockLayout::first_line_indent`]), or `block_left` in a
    /// right-to-left paragraph, whose first line is set in from the right.
    pub first_line_left: f32,
    /// The piece starts at its row's left edge, within 1.5 pixels: at
    /// `first_line_left` on the first row of the paragraph or of one of its
    /// parts, at `block_left` on any other.
    pub starts_block: bool,
}

/// One visual row of a range: where the range's text is on it, and the
/// row's metrics, which is what a drawing placed against the text needs.
///
/// A highlight fills [`RangeRow::line`]; an underline, a strikethrough, a
/// bracket or a badge is placed against [`RangeRow::baseline`] and the
/// glyph box [`RangeRow::ink`]. Pieces of the range that touch on one row of
/// one block are merged into one, so a range beside an inline atom or across
/// a run boundary is still one row; a range across a soft wrap or a block
/// boundary is one per row, in document order, and a range across a change
/// of direction can be several on one row, left to right. An empty block
/// inside the range has no row at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RangeRow {
    /// Which row of which block.
    pub row: RowRef,
    /// The range's extent on the row, the row's line height tall, in
    /// document space.
    pub line: Rect,
    /// The same extent, `ascent + descent` tall and centered in the line
    /// height: the glyph box.
    pub ink: Rect,
    /// Document-space y of the row's baseline.
    pub baseline: f32,
    /// The font ascent of the block's text at its size.
    pub ascent: f32,
    /// The font descent of the block's text at its size.
    pub descent: f32,
    /// The block's font size.
    pub font_size: f32,
}

/// The layout facts of one block an extension measures against
/// (block index, indent, column width, rows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockGeometry {
    /// Block index.
    pub index: usize,
    /// Top of the block in document space.
    pub top: f32,
    /// Height of the block, gaps included.
    pub height: f32,
    /// Left edge of the text (the block's indent).
    pub left: f32,
    /// Right edge of the text column.
    pub right: f32,
    /// Top of the first row relative to `top`.
    pub text_top: f32,
    /// Rows in the block (at least 1).
    pub rows: usize,
    /// The row height.
    pub line_height: f32,
    /// Font ascent at the block's size.
    pub ascent: f32,
    /// Font descent at the block's size.
    pub descent: f32,
}

/// A quad the view fills for part of a block's text, in coordinates
/// relative to the block's top-left corner. One per row a run covers, so
/// a wrapped inline-code run gets one per row.
///
/// It is geometry, not color: the view picks the color from the theme
/// at paint time ([`DecorationKind`] says which). Computed by the layout
/// from the per-character x positions, so it exists with the monospace
/// shaper and can be asserted headlessly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunDecoration {
    /// The quad, relative to the block's top-left corner.
    pub rect: Rect,
    /// The row it is on.
    pub row: usize,
    /// What it is for.
    pub kind: DecorationKind,
    pub(crate) radius: f32,
    pub(crate) wave: Option<crate::view::rules::Wave>,
}

/// What a [`RunDecoration`] is for, which is also what color the view
/// fills it with.
///
/// The three rules exist only for a shaper that answers `false` to
/// [`crate::extension::shaper::Shaper::draws_decorations`]; a shaper whose text
/// system paints its own lines carries the rules inside them and the
/// layout emits none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorationKind {
    /// The background behind an inline code run
    /// ([`crate::view::Theme::code_background`]).
    Code,
    /// An underline under a run, below the baseline
    /// ([`crate::view::Theme::decoration`]).
    Underline,
    /// The underline under a hyperlink, in the link's own ink
    /// ([`crate::view::Theme::link`]). A run that is both a link and
    /// underlined gets this one rule, which is the color GPUI bakes.
    LinkUnderline,
    /// A rule struck through a run ([`crate::view::Theme::decoration`]).
    Strikethrough,
}

/// A shaped list marker with its text.
#[derive(Debug, Clone, Default)]
pub struct Marker {
    /// The marker text (`•`, `3.`).
    pub text: String,
    /// The shaped marker.
    pub shaped: ShapedMarker,
}

fn run_covering<'a>(text: &str, runs: &'a [StyledRun]) -> impl Fn(usize) -> StyledRun + 'a {
    let mut ends: Vec<(usize, StyledRun)> = Vec::with_capacity(runs.len());
    let mut byte = 0usize;
    let mut chars = 0usize;
    for run in runs {
        let end = (byte + run.len).min(text.len());
        chars += text.get(byte..end).unwrap_or("").chars().count();
        byte = end;
        ends.push((chars, *run));
    }
    move |offset: usize| {
        let i = ends.partition_point(|(end, _)| *end <= offset);
        ends.get(i)
            .or_else(|| ends.last())
            .map(|(_, run)| *run)
            .unwrap_or_default()
    }
}

/// Maps a byte index in the text a block was *shaped* from back to the
/// block's real text.
///
/// A block holding inline atoms is shaped with each sentinel replaced by
/// a run of no-break spaces ([`BlockLayout::atoms`]), so a glyph after the
/// first atom carries a byte index into that substituted string, and the
/// placeholders are enumerated as characters of their own. A block drawn
/// in another case ([`crate::view::typography::TextCase`]) is shaped from
/// its letters in that case, where one letter may become several (`ß` as
/// `SS`). This is the inverse: the real byte index a shaped one stands for
/// (every character a letter became stands for that letter), and `None`
/// for a placeholder, which stands for no character.
///
/// Both sides are **absolute offsets in their own string**: the block is
/// substituted and shaped whole, so a caller holding an index relative to
/// one paint line shifts it by that line's `start_byte` *before* asking,
/// and the answer is already an index into [`BlockLayout::text`], never
/// something to shift again ([`crate::extension::glyphs`]).
///
/// Empty for a block shaped from its own text, where the two strings are
/// the same and [`Self::real_byte`] is the identity.
#[derive(Clone, Debug, Default)]
pub struct AtomByteMap {
    entries: Vec<(usize, Option<usize>)>,
}

impl AtomByteMap {
    fn push(&mut self, shaped: usize, real: Option<usize>) {
        self.entries.push((shaped, real));
    }

    /// True when the block was shaped from its own text.
    #[inline]
    pub fn is_identity(&self) -> bool {
        self.entries.is_empty()
    }

    /// The real byte index a shaped one stands for: itself when the map
    /// is the identity, `None` for a placeholder byte or one that starts
    /// no character of the shaped text.
    #[inline]
    pub fn real_byte(&self, shaped: usize) -> Option<usize> {
        if self.entries.is_empty() {
            return Some(shaped);
        }
        match self.entries.binary_search_by_key(&shaped, |(s, _)| *s) {
            Ok(i) => self.entries[i].1,
            Err(_) => None,
        }
    }
}

pub(crate) fn part_lift(parts: &[LaidOutPart], row: usize) -> f32 {
    let at = parts.partition_point(|part| part.first_row <= row);
    at.checked_sub(1).map_or(0.0, |i| parts[i].lift)
}

fn parts_room(parts: &[LaidOutPart]) -> f32 {
    parts.last().map_or(0.0, |part| part.lift)
}

fn row_at_in(parts: &[LaidOutPart], line_height: f32, rows: usize, y: f32) -> usize {
    let last = rows.saturating_sub(1);
    #[expect(clippy::cast_sign_loss, reason = "clamped to be non-negative first")]
    let row_of = |y: f32| (y / line_height).floor().max(0.0) as usize;
    if parts.is_empty() {
        return row_of(y).min(last);
    }
    let mut first = 0;
    let mut lift = 0.0;
    let mut end = rows;
    for (i, part) in parts.iter().enumerate() {
        let room_top = part.first_row as f32 * line_height + part.lift - part.above;
        if y < room_top {
            end = part.first_row;
            break;
        }
        first = part.first_row;
        lift = part.lift;
        end = parts.get(i + 1).map_or(rows, |next| next.first_row);
    }
    row_of(y - lift)
        .clamp(first, end.saturating_sub(1).max(first))
        .min(last)
}

fn shown_extra_at(
    shown: &[(usize, crate::engine::drawn::DrawnRun)],
    drawn: &[LaidOutDrawn],
    offset: usize,
) -> usize {
    let Some(extra) = shown
        .iter()
        .find(|(at, run)| at + run.replaces == offset)
        .map(|(_, run)| run.len().saturating_sub(run.replaces))
        .filter(|&extra| extra > 0)
    else {
        return 0;
    };
    let laid = drawn
        .iter()
        .any(|run| run.offset == offset && !run.preview && run.inner == 0 && run.len == extra);
    if laid { extra } else { 0 }
}

fn ask_parts(
    providers: &[(String, Rc<dyn BlockParts>)],
    doc: &Document,
    index: usize,
    block: &Block,
    chars: usize,
) -> Rc<[Part]> {
    if providers.is_empty() || chars == 0 {
        return Rc::from(Vec::new());
    }
    let asked = PartsBlock {
        index,
        block,
        document: doc,
    };
    let mut parts: Vec<Part> = Vec::new();
    for (_, provider) in providers {
        for part in provider.parts(&asked) {
            if part.offset < chars && !parts.iter().any(|kept| kept.offset == part.offset) {
                parts.push(part);
            }
        }
    }
    parts.sort_by_key(|part| part.offset);
    Rc::from(parts)
}

fn estimated_height(
    style: &BlockStyle,
    (chars, parts): (usize, &[Part]),
    width: f32,
    avg_char_width: f32,
    body_size: f32,
) -> f32 {
    let available = (width - style.indent).max(1.0);
    let scale = style.font_size / body_size;
    let indent = Indent::of(style, available);
    let rows_of = |n: usize| {
        let wide = n as f32 * avg_char_width * scale + indent.first;
        if wide <= available {
            1.0
        } else {
            1.0 + ((wide - available) / (available - indent.rest).max(1.0)).ceil()
        }
    };
    if parts.is_empty() {
        return style.gap_before + rows_of(chars) * style.line_height + style.gap_after;
    }
    let mut rows = 0.0;
    let mut room = 0.0;
    let mut start = 0;
    for part in parts {
        room += part.room();
        if part.offset > 0 {
            rows += rows_of(part.offset - start);
            room += style.gap_after + style.gap_before;
            start = part.offset;
        }
    }
    rows += rows_of(chars - start);
    style.gap_before + rows * style.line_height + style.gap_after + room
}

struct Parts {
    shaped: crate::view::shaper::ShapedText,
    first_rows: Vec<usize>,
    lefts: Vec<f32>,
    visual: Vec<Vec<bidi::Run>>,
    opening: f32,
}

fn shape_parts(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    cuts: &[usize],
    (indent, setting): (Indent, aligned::Setting<'_>),
) -> Parts {
    let indent = Indent {
        opening: hung::opening(shaper, request, setting.hanging),
        ..indent
    };
    let ends = hung::Ends::of(setting.hanging, request.text);
    let paragraph = (setting.reorders && !ends.is_off())
        .then(|| bidi::Paragraph::of(request.text, setting.rtl));
    let ends = match &paragraph {
        Some(paragraph) => ends.at_levels(paragraph.levels(), setting.rtl),
        None => ends,
    };
    let setting = aligned::Setting {
        hyphenating: setting.hyphenating.with_ends(ends),
        ..setting
    };
    let tabs = tabbed::tabs_in(request.text);
    if !tabs.is_empty() {
        return shape_tabbed_parts(shaper, request, (cuts, &tabs), (indent, setting));
    }
    let (mut lines, first_rows) = shape_parts_from_the_start(
        shaper,
        request,
        cuts,
        (indent, setting.wrapping, setting.hyphenating),
    );
    let set = aligned::set_rows(
        shaper,
        request,
        &mut lines,
        &first_rows,
        indent,
        (setting, request.text),
    );
    Parts {
        shaped: lines.shaped,
        first_rows,
        lefts: set.lefts,
        visual: set.visual,
        opening: indent.opening,
    }
}

fn shape_tabbed_parts(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    (cuts, tabs): (&[usize], &[usize]),
    (indent, setting): (Indent, aligned::Setting<'_>),
) -> Parts {
    let text = tabbed::as_spaces(request.text);
    let sizes = (request.font_size, request.wrap_width);
    let mut extra = vec![0.0; tabs.len()];
    let mut space = None;
    let mut round = 0;
    let (mut placed, mut lines, first_rows) = loop {
        let used = extra.clone();
        let runs = tabbed::runs_with(request.runs, tabs, &used);
        let (mut lines, first_rows) = shape_parts_from_the_start(
            shaper,
            &ShapeRequest {
                text: &text,
                runs: &runs,
                ..*request
            },
            cuts,
            (indent, setting.wrapping, setting.hyphenating),
        );
        round += 1;
        let settled = tabbed::walk(
            request.text,
            &mut lines.shaped.fragments,
            (tabs, &mut extra),
            &mut space,
            &tabbed::Grid::new(setting.tabbing, sizes, indent, &first_rows),
            false,
        );
        if settled || round == tabbed::ROUNDS {
            break (used, lines, first_rows);
        }
    };
    tabbed::walk(
        request.text,
        &mut lines.shaped.fragments,
        (tabs, &mut placed),
        &mut space,
        &tabbed::Grid::new(setting.tabbing, sizes, indent, &first_rows),
        true,
    );
    let runs = tabbed::runs_with(request.runs, tabs, &placed);
    let set = aligned::set_rows(
        shaper,
        &ShapeRequest {
            text: &text,
            runs: &runs,
            ..*request
        },
        &mut lines,
        &first_rows,
        indent,
        (setting, request.text),
    );
    Parts {
        shaped: lines.shaped,
        first_rows,
        lefts: set.lefts,
        visual: set.visual,
        opening: indent.opening,
    }
}

fn shape_parts_from_the_start(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    cuts: &[usize],
    (indent, wrapping, hyphenating): (Indent, wrapped::Wrapping, hyphenated::Hyphenating<'_>),
) -> (hyphenated::Lines, Vec<usize>) {
    if cuts.is_empty() && indent.is_none() && wrapping.is_auto() && hyphenating.is_off() {
        return (hyphenated::Lines::of(shaper.shape(request)), Vec::new());
    }
    let text = request.text;
    let byte_of = |char_at: usize| {
        text.char_indices()
            .nth(char_at)
            .map_or(text.len(), |(byte, _)| byte)
    };
    let mut bounds: Vec<(usize, usize)> = vec![(0, 0)];
    for &cut in cuts {
        bounds.push((byte_of(cut), cut));
    }
    bounds.push((text.len(), text.chars().count()));
    let mut out = hyphenated::Lines::default();
    let mut first_rows = Vec::with_capacity(cuts.len());
    for (i, pair) in bounds.windows(2).enumerate() {
        let ((b0, c0), (b1, _)) = (pair[0], pair[1]);
        let b1 = b1.max(b0);
        let row0 = out.rows();
        if i > 0 {
            first_rows.push(row0);
        }
        let piece = Piece::of(request, b0..b1);
        let hyphenating = hyphenating.within(b0);
        for (lines, (b, c)) in shape_paragraph(
            shaper,
            &piece.request(request),
            indent.of_part(i),
            (wrapping, hyphenating),
        ) {
            out.append(lines, (b0 + b, c0 + c));
        }
    }
    (out, first_rows)
}

struct Piece<'a> {
    text: &'a str,
    runs: Vec<StyledRun>,
    no_break: Vec<Range<usize>>,
}

impl<'a> Piece<'a> {
    fn of(request: &ShapeRequest<'a>, bytes: Range<usize>) -> Piece<'a> {
        let (b0, b1) = (bytes.start, bytes.end);
        let mut runs = Vec::new();
        let mut at = 0;
        for run in request.runs {
            let (start, end) = (at.max(b0), (at + run.len).min(b1));
            if start < end {
                runs.push(StyledRun {
                    len: end - start,
                    ..*run
                });
            }
            at += run.len;
        }
        let no_break = request
            .no_break
            .iter()
            .filter(|range| range.start < b1 && range.end > b0)
            .map(|range| range.start.max(b0) - b0..range.end.min(b1) - b0)
            .collect();
        Piece {
            text: &request.text[b0..b1],
            runs,
            no_break,
        }
    }

    fn request<'b>(&'b self, like: &ShapeRequest<'_>) -> ShapeRequest<'b> {
        ShapeRequest {
            text: self.text,
            runs: &self.runs,
            no_break: &self.no_break,
            ..*like
        }
    }
}

fn shape_paragraph(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    indent: Indent,
    (wrapping, hyphenating): (wrapped::Wrapping, hyphenated::Hyphenating<'_>),
) -> Vec<(hyphenated::Lines, (usize, usize))> {
    if wrapping.is_auto() && hyphenating.is_off() {
        indented(shaper, request, indent)
            .into_iter()
            .map(|(shaped, at)| (hyphenated::Lines::of(shaped), at))
            .collect()
    } else {
        vec![(
            wrapped::wrap_piece(shaper, request, indent, wrapping, hyphenating),
            (0, 0),
        )]
    }
}

fn shape_line(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    indent: Indent,
) -> crate::view::shaper::ShapedText {
    let mut pieces = indented(shaper, request, indent);
    if pieces.len() == 1 && pieces[0].1 == (0, 0) {
        return pieces.remove(0).0;
    }
    let mut out = crate::view::shaper::ShapedText::default();
    for (shaped, at) in pieces {
        append_shaped(&mut out, shaped, at);
    }
    out
}

fn indented(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    indent: Indent,
) -> Vec<(crate::view::shaper::ShapedText, (usize, usize))> {
    if indent.is_none() {
        return vec![(shaper.shape(request), (0, 0))];
    }
    if indent.first == indent.rest {
        return vec![(
            shaper.shape(&ShapeRequest {
                wrap_width: (request.wrap_width - indent.rest).max(1.0),
                ..*request
            }),
            (0, 0),
        )];
    }
    let text = request.text;
    let narrow = ShapeRequest {
        wrap_width: (request.wrap_width - indent.first).max(1.0),
        ..*request
    };
    let hung = ShapeRequest {
        wrap_width: (request.wrap_width - indent.rest).max(1.0),
        ..*request
    };
    let line_end = text.find('\n').unwrap_or(text.len());
    let line = Piece::of(request, 0..line_end);
    let mut probe = shaper.shape(&line.request(&narrow));
    let first_end = probe
        .fragments
        .first()
        .map_or(line_end, |frag| frag.byte_range.end)
        .min(line_end);
    let chars_to = |byte: usize| text[..byte].chars().count();
    if first_end == line_end || first_end == 0 {
        if line_end == text.len() {
            return vec![(probe, (0, 0))];
        }
        if let Some(last) = probe.fragments.last_mut() {
            last.hard_break = true;
        }
        let rest = Piece::of(request, line_end + 1..text.len());
        let rest = shaper.shape(&rest.request(&hung));
        return vec![
            (probe, (0, 0)),
            (rest, (line_end + 1, chars_to(line_end) + 1)),
        ];
    }
    let head = first_row_alone(shaper, request, &probe.fragments[0], first_end);
    let rest = Piece::of(request, first_end..text.len());
    let rest = shaper.shape(&rest.request(&hung));
    vec![(head, (0, 0)), (rest, (first_end, chars_to(first_end)))]
}

fn first_row_alone(
    shaper: &dyn Shaper,
    request: &ShapeRequest<'_>,
    probe: &LineFragment,
    end: usize,
) -> crate::view::shaper::ShapedText {
    let text = request.text;
    let ink = text[..end].trim_end_matches(' ').len();
    let alone = |to: usize| {
        let piece = Piece::of(request, 0..to);
        shaper.shape(&ShapeRequest {
            wrap_width: f32::MAX,
            ..piece.request(request)
        })
    };
    if ink == 0 || ink == end {
        return alone(end);
    }
    let mut head = alone(ink);
    let [frag] = head.fragments.as_mut_slice() else {
        return alone(end);
    };
    let from = text[..ink].chars().count();
    let spaces = text[ink..end].chars().count();
    let x = |i: usize| probe.xs.get(i).copied().unwrap_or(0.0);
    for k in from..from + spaces {
        let last = frag.xs.last().copied().unwrap_or(0.0);
        frag.xs.push(last + (x(k + 1) - x(k)).max(0.0));
    }
    frag.byte_range.end = end;
    frag.char_range.end += spaces;
    head
}

fn append_shaped(
    out: &mut crate::view::shaper::ShapedText,
    shaped: crate::view::shaper::ShapedText,
    (b0, c0): (usize, usize),
) {
    let row0 = out.fragments.len();
    if out.ascent == 0.0 && out.descent == 0.0 {
        out.ascent = shaped.ascent;
        out.descent = shaped.descent;
    }
    for face in shaped.fonts {
        if !out.fonts.iter().any(|kept| kept.id == face.id) {
            out.fonts.push(face);
        }
    }
    for mut line in shaped.paint {
        line.row += row0;
        line.start_byte += b0;
        out.paint.push(line);
    }
    if shaped.fragments.is_empty() {
        out.fragments.push(LineFragment {
            byte_range: b0..b0,
            char_range: c0..c0,
            xs: vec![0.0],
            row: row0,
            hard_break: false,
        });
    }
    for mut frag in shaped.fragments {
        frag.byte_range = frag.byte_range.start + b0..frag.byte_range.end + b0;
        frag.char_range = frag.char_range.start + c0..frag.char_range.end + c0;
        frag.row += row0;
        out.fragments.push(frag);
    }
}

fn set_in_rows(shaped: &mut crate::view::shaper::ShapedText, first_rows: &[usize], indent: Indent) {
    if indent.is_none() {
        return;
    }
    let starts = |row: usize| row == 0 || first_rows.contains(&row);
    let lines: Vec<Range<usize>> = shaped
        .paint
        .iter()
        .filter(|line| starts(line.row))
        .map(|line| line.row..line.row + line.rows.max(1))
        .collect();
    for frag in &mut shaped.fragments {
        let line = if starts(frag.row) {
            Some(frag.row)
        } else {
            lines
                .iter()
                .find(|rows| rows.contains(&frag.row))
                .map(|rows| rows.start)
        };
        let by = match line {
            Some(row) => indent.of_row(row, true),
            None => indent.rest,
        };
        if by != 0.0 {
            for x in &mut frag.xs {
                *x += by;
            }
        }
    }
}

fn opening_after(schema: &Schema, block: &Block, opening: bool) -> bool {
    if block.type_name == builtin::HEADING {
        true
    } else if schema
        .block(&block.type_name)
        .is_some_and(|spec| spec.content == BlockContent::Atom)
    {
        opening
    } else {
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Indent {
    first: f32,
    rest: f32,
    opening: f32,
}

impl Indent {
    fn of(style: &BlockStyle, text_width: f32) -> Indent {
        let room = |indent: f32| {
            if indent > 0.0 {
                indent.min(text_width / 2.0)
            } else {
                0.0
            }
        };
        let rest = room(style.hanging_indent);
        Indent {
            first: if rest > 0.0 {
                0.0
            } else {
                room(style.first_line_indent)
            },
            rest,
            opening: 0.0,
        }
    }

    fn is_none(self) -> bool {
        self.first == 0.0 && self.rest == 0.0 && self.opening == 0.0
    }

    fn of_row(self, row: usize, starts: bool) -> f32 {
        if row == 0 {
            self.first - self.opening
        } else if starts {
            self.first
        } else {
            self.rest
        }
    }

    fn of_part(self, part: usize) -> Indent {
        Indent {
            first: self.of_row(part, true),
            rest: self.rest,
            opening: 0.0,
        }
    }

    fn after_first(self) -> Indent {
        Indent {
            first: self.rest,
            rest: self.rest,
            opening: 0.0,
        }
    }
}

fn laid_out_parts(
    parts: &[Part],
    (cuts, first_rows): (&[usize], &[usize]),
    style: &BlockStyle,
    (text_x, text_y, text_width): (f32, f32, f32),
) -> Vec<LaidOutPart> {
    let mut out = Vec::with_capacity(parts.len());
    let mut lift = 0.0;
    let mut cut = 0;
    for part in parts {
        let room = part.room();
        let (offset, first_row, above) = if part.offset == 0 {
            (0, 0, room)
        } else {
            let at = (
                cuts[cut],
                first_rows[cut],
                style.gap_after + style.gap_before + room,
            );
            cut += 1;
            at
        };
        lift += above;
        let top = text_y + first_row as f32 * style.line_height + lift - room;
        out.push(LaidOutPart {
            offset,
            first_row,
            header: Rect::new(text_x, top, text_width, room),
            key: part.key,
            above,
            lift,
        });
    }
    out
}

fn text_height(style: &BlockStyle, rows: usize) -> f32 {
    style.gap_before + rows as f32 * style.line_height + style.gap_after
}

const MAX_RENDERED_HEIGHT: f32 = 100_000.0;
const ASK_IN_VIEW_ROUNDS: usize = 4;

pub(crate) fn token_in(tokens: &[LaidOutToken], offset: usize) -> Option<&LaidOutToken> {
    let at = tokens.partition_point(|token| token.offset < offset);
    tokens.get(at).filter(|token| token.offset == offset)
}

/// The measured layout of one block.
#[derive(Debug, Clone)]
pub struct BlockLayout {
    /// The block's type, parents and attributes at layout time.
    pub block: Block,
    /// The block's laid-out text: its text, with the characters of any run
    /// drawn in it in their gaps ([`Self::drawn`]). The block's text
    /// itself where nothing is drawn.
    pub text: String,
    /// Code points in `text`.
    pub char_count: usize,
    /// The resolved style.
    pub style: BlockStyle,
    /// The formatted runs the text was shaped from, in order, covering
    /// `text` exactly. What each mark resolved to.
    pub runs: Vec<StyledRun>,
    /// Quads to fill behind parts of the text (inline code), relative to
    /// the block's top-left corner.
    pub decorations: Vec<RunDecoration>,
    /// The panel to fill behind the whole block (a code block), relative
    /// to the block's top-left corner.
    pub background: Option<Rect>,
    /// The application's renderer for this block kind, if one is
    /// registered for its type name.
    pub renderer: Option<Rc<dyn BlockRenderer>>,
    /// The inline atoms in this block, in document order, with the width
    /// each was laid out at. Empty for a block with none, which is the
    /// only case that costs nothing.
    pub atoms: Vec<LaidOutAtom>,
    /// Maps a byte index in the text that was *shaped* back to the
    /// block's real text. Empty for a block shaped from its own text, where
    /// the two are the same string.
    pub atom_bytes: AtomByteMap,
    /// The rows.
    pub fragments: Vec<LineFragment>,
    /// The shaped lines to paint.
    pub paint: Vec<PaintLine>,
    /// The list marker, if any.
    pub marker: Option<Marker>,
    /// Left edge of the text relative to the block's left edge.
    pub text_x: f32,
    /// Top of the first row relative to the block's top.
    pub text_y: f32,
    /// Width available to the text.
    pub text_width: f32,
    /// Total height including gaps.
    pub height: f32,
    /// The block width this was laid out at.
    pub width: f32,
    /// Ascent of the block's font at its size (see
    /// [`crate::adapter::front_end::shaper::ShapedText::ascent`]).
    pub ascent: f32,
    /// Descent of the block's font at its size.
    pub descent: f32,
    /// The faces the paint lines refer to (empty with the monospace shaper).
    pub fonts: Vec<FontFace>,
    /// A counter that increases with every layout performed; tests use it
    /// to see which blocks were recomputed.
    pub generation: u64,
    /// Which block this is, across edits: the number stays with the block
    /// while blocks are added and removed around it, where its index
    /// moves, and a block a change made gets a new one. What an
    /// accessibility node naming the block's rows is keyed on
    /// ([`crate::extension::a11y::TextRunNode::block_key`]), so assistive
    /// technology's place survives a peer's paragraph above it.
    pub key: u64,
    /// What hidden text does to the block ([`crate::engine::hidden`]):
    /// empty unless some of it is hidden. A block hidden whole has no
    /// rows and no height, or its band's ([`BlockHiding::band`]); a block
    /// with hidden text in it was shaped without that text, which has no
    /// width and stands at the x of the visible character after it.
    pub hiding: BlockHiding,
    /// The inline placeholders shaped in the block, in order.
    pub placeholders: Vec<LaidOutPlaceholder>,
    /// The boundary tokens of inline containers in the block that are not
    /// hidden, in order, with the room each was given
    /// ([`crate::extension::inline`]). Empty for a block with none.
    pub tokens: Vec<LaidOutToken>,
    /// The runs drawn in the block ([`crate::engine::drawn`]), in order.
    /// Empty for a block with none. When it is not, every character offset
    /// this layout keeps (its fragments, runs, atoms, tokens, hidden spans
    /// and placeholders) counts the laid-out [`Self::text`], in which the
    /// runs' characters are characters of their own; convert with
    /// [`Self::layout_offset`] and [`Self::block_offset`].
    pub drawn: Vec<LaidOutDrawn>,
    /// The runs of the block's text under a mark whose look is not plain
    /// ([`DocumentLayout::set_mark_look`]), in order, each with its rows
    /// and what its look draws, measured with this layout. Empty for a
    /// block with none.
    pub marked: Vec<MarkedRun>,
    /// The parts the block is drawn as
    /// ([`crate::extension::BlockParts`]), in order. Empty for a
    /// block drawn as one paragraph. When it is not, rows below a part's
    /// header are set lower by the room above them: read a row's top with
    /// [`Self::row_top`].
    pub parts: Vec<LaidOutPart>,
    /// How far the first row of the paragraph, and of each part, is set
    /// in from [`Self::text_x`]: the style's
    /// [`BlockStyle::first_line_indent`], at most half of
    /// [`Self::text_width`]. Those rows' fragments count it in their
    /// `xs`; a front end painting a [`PaintLine`] adds
    /// [`Self::line_left`]. Zero when the block hangs
    /// ([`Self::hanging_indent`]).
    pub first_line_indent: f32,
    /// How far every other row is set in from [`Self::text_x`]: the
    /// style's [`BlockStyle::hanging_indent`], at most half of
    /// [`Self::text_width`]. Those rows' fragments count it in their
    /// `xs`, and [`Self::line_left`] gives it for their paint lines.
    pub hanging_indent: f32,
    pub(crate) opening: f32,
    pub(crate) paint_lefts: Vec<f32>,
    pub(crate) visual: bidi::Visual,
}

#[cfg(feature = "reflow")]
impl BlockLayout {
    pub(crate) fn rules(&self, typography: &Typography) -> Vec<RunDecoration> {
        run_decorations(
            &self.text,
            &self.runs,
            (&self.fragments, &self.visual.rows),
            &self.style,
            (self.text_x, self.text_y),
            (self.ascent, self.descent),
            typography,
            false,
            true,
            &self.hiding,
            &self.parts,
        )
    }
}

impl BlockLayout {
    pub(crate) fn block_range_row(&self, row: &MarkRow) -> RangeRow {
        let top = self.text_y + self.row_top(row.row);
        RangeRow {
            row: RowRef {
                block: 0,
                row: row.row,
            },
            line: Rect::new(row.x, top, row.width, self.style.line_height),
            ink: Rect::new(
                row.x,
                top + self.glyph_box_top(),
                row.width,
                self.glyph_box_height(),
            ),
            baseline: self.baseline_from_text_top(self.text_y, row.row),
            ascent: self.ascent,
            descent: self.descent,
            font_size: self.style.font_size,
        }
    }

    /// How far right of [`Self::text_x`] a paint line's glyphs go: the
    /// first-line indent for the line that starts the paragraph or one of
    /// its parts, the hanging indent for every other line (each 0 unless
    /// the block has one), and how far the block's alignment
    /// ([`crate::model::Alignment`]) moves the line along its row. The
    /// glyphs a shaper hands back start at 0, so a front end adds this
    /// where it paints them.
    ///
    /// An aligned block is painted a row at a time, one paint line per
    /// row, and a justified row one word at a time, each word a paint line
    /// of its own on the same row, so every line takes its place from
    /// this one value.
    pub fn line_left(&self, line: &PaintLine) -> f32 {
        let along = if self.paint_lefts.is_empty() {
            0.0
        } else {
            self.paint
                .binary_search_by_key(&line.start_byte, |p| p.start_byte)
                .ok()
                .and_then(|i| self.paint_lefts.get(i).copied())
                .unwrap_or(0.0)
        };
        self.row_left(line.row) + along
    }

    pub(crate) fn row_left(&self, row: usize) -> f32 {
        if row == 0 {
            self.first_line_indent - self.opening
        } else if self.parts.iter().any(|part| part.first_row == row) {
            self.first_line_indent
        } else {
            self.hanging_indent
        }
    }

    /// Number of rows (at least 1).
    pub fn rows(&self) -> usize {
        self.fragments.len().max(1)
    }

    /// The top of a row, relative to the top of the block's text
    /// ([`Self::text_y`]): `row × line_height`, and lower by the header
    /// room and paragraph gaps above it in a block drawn as parts.
    pub fn row_top(&self, row: usize) -> f32 {
        if self.parts.is_empty() {
            row as f32 * self.style.line_height
        } else {
            row as f32 * self.style.line_height + part_lift(&self.parts, row)
        }
    }

    /// The row at `y`, relative to the top of the block's text: the row
    /// it is in, the first row above or below the text, and in a part's
    /// header room or the gap above it, the part's first row.
    pub fn row_at(&self, y: f32) -> usize {
        row_at_in(&self.parts, self.style.line_height, self.rows(), y)
    }

    /// How tall the block's rows are together, from the top of the first
    /// to the bottom of the last, header rooms included.
    pub fn rows_height(&self) -> f32 {
        self.rows() as f32 * self.style.line_height + parts_room(&self.parts)
    }

    /// The height the view gives the block's text, `gap_before + rows ×
    /// line_height + gap_after`: what a block renderer is told as
    /// [`crate::extension::BlockInfo::default_height`] when it
    /// measures and when it paints. [`BlockLayout::height`] is what the
    /// renderer reserved, which may be more.
    pub fn default_height(&self) -> f32 {
        text_height(&self.style, self.rows()) + parts_room(&self.parts)
    }

    /// Top of a row's glyph box relative to the row's top: the box
    /// (`ascent + descent`) is centered in the line height, where GPUI puts
    /// the baseline.
    pub fn glyph_box_top(&self) -> f32 {
        (self.style.line_height - self.ascent - self.descent) / 2.0
    }

    /// Height of a row's glyph box: `ascent + descent`.
    pub fn glyph_box_height(&self) -> f32 {
        self.ascent + self.descent
    }

    /// Document-space y of a row's baseline given the block's top.
    pub fn baseline_y(&self, block_top: f32, row: usize) -> f32 {
        self.baseline_from_text_top(block_top + self.text_y, row)
    }

    /// Document-space y of a row's baseline given the block's **text**
    /// top, which is what [`crate::adapter::front_end::paint::Step::Text`]
    /// and [`crate::adapter::front_end::BlockText`] hand a front end.
    ///
    /// [`baseline_y`] is the authority for where the ink of a row goes,
    /// and it wants the block's top; the step list speaks in text
    /// origins. A front end that places baselines itself — a rasterizer,
    /// as against a text system that paints the line it shaped — needs
    /// this end of the same arithmetic, and reimplementing it is how the
    /// glyphs come to sit somewhere other than where hit testing, the
    /// caret and the atom boxes say they do.
    ///
    /// `row` is the row's index **within the block**, which is what
    /// [`crate::extension::shaper::PaintLine::row`] plus the row's offset inside
    /// that paint line comes to.
    ///
    /// [`baseline_y`]: BlockLayout::baseline_y
    pub fn baseline_from_text_top(&self, text_top: f32, row: usize) -> f32 {
        let text_top = if self.parts.is_empty() {
            text_top
        } else {
            text_top + part_lift(&self.parts, row)
        };
        baseline_from_text_top(
            text_top,
            row,
            self.style.line_height,
            (self.ascent, self.descent),
        )
    }

    /// Whether anything of the characters `start..end` shows: a visible
    /// character, or a placeholder holding room. False only for hidden
    /// text with nothing in its place, which no selection, caret or
    /// annotation is drawn over.
    pub fn shows_any(&self, start: usize, end: usize) -> bool {
        if self.hiding.spans.is_empty() {
            return start < end;
        }
        !visible_stretches(&self.hiding, start, end).is_empty()
            || self
                .placeholders
                .iter()
                .any(|p| p.placeholders > 0 && (start..end).contains(&p.offset))
    }

    /// The fragment at a row.
    pub fn fragment_at_row(&self, row: usize) -> Option<&LineFragment> {
        self.fragments.get(row)
    }

    /// The box an inline atom occupies: the row its sentinel is drawn on
    /// and the character's cell `xs[i] .. xs[i + 1]` on it, relative to
    /// the block's text origin.
    ///
    /// This is the same arithmetic a selection rectangle over the single
    /// sentinel does, which is what keeps the drawing and the selection
    /// in the same place.
    pub fn atom_box(&self, offset: usize) -> Option<(usize, f32, f32)> {
        let (row, x0) = self.caret(offset);
        let frag = self.fragment_at_row(row)?;
        let k = offset.checked_sub(frag.char_range.start)?;
        let runs = self.visual.row(row);
        if !runs.is_empty() && offset < frag.char_range.end {
            let (x0, x1) = bidi::char_edges(frag, runs, offset);
            return Some((row, x0, x1));
        }
        let x1 = frag.xs.get(k + 1).copied().unwrap_or(x0);
        Some((row, x0, x1))
    }

    /// The boundary token at character offset `offset`, if one is laid
    /// out there ([`Self::tokens`]).
    pub fn token(&self, offset: usize) -> Option<&LaidOutToken> {
        token_in(&self.tokens, offset)
    }

    /// The room a boundary token was given: the row it is on and its
    /// cell `xs[i] .. xs[i + 1]` there, relative to the block's text
    /// origin, as [`Self::atom_box`] answers for an atom. Empty (`x0 ==
    /// x1`) for a token given no room.
    pub fn token_room(&self, offset: usize) -> Option<(usize, f32, f32)> {
        self.token(offset)?;
        self.atom_box(offset)
    }

    /// The part of a token's room its chrome takes, `(row, x0, x1)`
    /// relative to the block's text origin: the asked width, placed by the
    /// slack ([`LaidOutToken::chrome_in`]).
    pub fn token_chrome(&self, offset: usize) -> Option<(usize, f32, f32)> {
        let token = self.token(offset)?;
        let (row, x0, x1) = self.atom_box(offset)?;
        let (c0, c1) = token.chrome_in(x0, x1);
        Some((row, c0, c1))
    }

    /// The fragment a caret at character offset `offset` is drawn on, and
    /// the x within it, with downstream affinity ([`Affinity`]).
    pub fn caret(&self, offset: usize) -> (usize, f32) {
        let offset = offset.min(self.char_count);
        let last = self.fragments.len().saturating_sub(1);
        for (i, frag) in self.fragments.iter().enumerate() {
            let in_row = offset >= frag.char_range.start
                && (offset < frag.char_range.end
                    || (offset == frag.char_range.end && (frag.hard_break || i == last)));
            if in_row {
                let x = bidi::caret_x(frag, self.visual.row(i), offset, false);
                return (frag.row, x);
            }
        }
        (0, 0.0)
    }

    /// The row and x a caret is drawn at, honoring `affinity`.
    pub fn caret_at(&self, offset: usize, affinity: Affinity) -> (usize, f32) {
        let offset = offset.min(self.char_count);
        let upstream = affinity == Affinity::Upstream;
        if upstream
            && let Some((i, frag)) = self
                .fragments
                .iter()
                .enumerate()
                .find(|(_, f)| f.char_range.end == offset && f.soft_wrapped(self.char_count))
        {
            return (
                frag.row,
                bidi::caret_x(frag, self.visual.row(i), offset, true),
            );
        }
        let (row, x) = self.caret(offset);
        if upstream
            && let Some(frag) = self.fragment_at_row(row)
            && !self.visual.row(row).is_empty()
        {
            return (row, bidi::caret_x(frag, self.visual.row(row), offset, true));
        }
        (row, x)
    }

    /// The row a caret with this affinity sits on.
    pub fn row_of_offset(&self, offset: usize, affinity: Affinity) -> usize {
        self.caret_at(offset, affinity).0
    }

    /// The first offset on a row and the last one hit testing returns for
    /// it (the row's visual start and end for home / end).
    pub fn row_offsets(&self, row: usize) -> (usize, usize) {
        match self.fragment_at_row(row) {
            Some(frag) => (frag.char_range.start, self.last_drawn_offset(frag)),
            None => (0, self.char_count),
        }
    }

    /// The offset nearest `x` on `row`, and the affinity it implies: a
    /// point at or past the last drawn position of a soft-wrapped row
    /// keeps the caret on that row (upstream), and where the row changes
    /// direction, the nearer edge of the character under the point, with
    /// that character's affinity.
    pub fn hit_row(&self, row: usize, x: f32) -> (usize, Affinity) {
        if let Some(frag) = self.fragment_at_row(row)
            && !self.visual.row(row).is_empty()
        {
            return self.hit_reordered(row, frag, x);
        }
        let offset = self.offset_for_x(row, x);
        let upstream = self.fragment_at_row(row).is_some_and(|frag| {
            frag.soft_wrapped(self.char_count)
                && offset >= self.last_drawn_offset(frag)
                && offset > frag.char_range.start
        });
        (
            offset,
            if upstream {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
        )
    }

    pub(crate) fn reorders(&self) -> bool {
        self.visual.rtl || self.visual.rows.iter().any(|runs| !runs.is_empty())
    }

    pub(crate) fn settled(&self, offset: usize, affinity: Affinity) -> Affinity {
        if affinity == Affinity::Downstream {
            return affinity;
        }
        let (row, x) = self.caret_at(offset, Affinity::Upstream);
        let (down_row, down_x) = self.caret_at(offset, Affinity::Downstream);
        if row == down_row && (x - down_x).abs() <= 0.01 {
            Affinity::Downstream
        } else {
            affinity
        }
    }

    pub(crate) fn splits_direction(&self, offset: usize) -> bool {
        let (row, x) = self.caret_at(offset, Affinity::Upstream);
        let (down_row, down_x) = self.caret_at(offset, Affinity::Downstream);
        row == down_row && (x - down_x).abs() > 0.01
    }

    pub(crate) fn visual_step(
        &self,
        offset: usize,
        affinity: Affinity,
        right: bool,
    ) -> Option<(usize, Affinity)> {
        let (row, _) = self.caret_at(offset, affinity);
        let mut at = (row, offset, affinity == Affinity::Upstream);
        for _ in 0..2 {
            match bidi::visual_step(&self.text, (&self.fragments, &self.visual), at, right) {
                bidi::Step::To(row, landed, upstream) => {
                    let stays = landed == offset && row != at.0;
                    at = (row, landed, upstream);
                    if !stays {
                        break;
                    }
                }
                bidi::Step::Leave => return None,
            }
        }
        let (row, landed, upstream) = at;
        let at_edge = |row: usize, upstream: bool, start: bool| {
            self.fragments.get(row).is_some_and(|frag| {
                let x = bidi::caret_x(frag, self.visual.row(row), landed, upstream);
                let edge = if self.visual.rtl != start {
                    frag.xs.first()
                } else {
                    frag.xs.last()
                };
                edge.is_some_and(|edge| (x - edge).abs() <= 0.01)
            })
        };
        let read_past = upstream
            && self.fragments.get(row).is_some_and(|frag| {
                landed == frag.char_range.end && frag.soft_wrapped(self.char_count)
            })
            && at_edge(row, true, false)
            && at_edge(row + 1, false, true);
        let affinity = if upstream && !read_past {
            Affinity::Upstream
        } else {
            Affinity::Downstream
        };
        Some((landed, self.settled(landed, affinity)))
    }

    fn hit_reordered(&self, row: usize, frag: &LineFragment, x: f32) -> (usize, Affinity) {
        let runs = self.visual.row(row);
        let (mut offset, mut upstream) = bidi::hit(frag, runs, x);
        let wrapped = frag.soft_wrapped(self.char_count);
        let last = self.last_drawn_offset(frag);
        if wrapped && offset > last && last > frag.char_range.start {
            (offset, upstream) = (last, false);
        }
        let row_end = offset == frag.char_range.end;
        if upstream
            && !(wrapped && row_end)
            && (bidi::caret_x(frag, runs, offset, true) - bidi::caret_x(frag, runs, offset, false))
                .abs()
                <= 0.01
        {
            upstream = false;
        }
        if row_end && wrapped {
            upstream = true;
        }
        (
            offset,
            if upstream {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
        )
    }

    fn last_drawn_offset(&self, frag: &LineFragment) -> usize {
        if frag.soft_wrapped(self.char_count) {
            let last_char = self.text[frag.byte_range.clone()].chars().next_back();
            if last_char.is_some_and(char::is_whitespace) && !frag.char_range.is_empty() {
                return frag.char_range.end - 1;
            }
        }
        frag.char_range.end
    }

    fn offset_for_x(&self, row: usize, x: f32) -> usize {
        let Some(frag) = self.fragment_at_row(row) else {
            return 0;
        };
        if frag.char_range.is_empty() {
            return frag.char_range.start;
        }
        if x <= frag.xs[0] {
            return frag.char_range.start;
        }
        let last = self.last_drawn_offset(frag);
        if x >= frag.width() {
            return last;
        }
        let k = frag.xs.partition_point(|&xi| xi <= x).saturating_sub(1);
        let k = if k + 1 < frag.xs.len() && (frag.xs[k + 1] - x) < (x - frag.xs[k]) {
            k + 1
        } else {
            k
        };
        (frag.char_range.start + k).min(last)
    }
}

#[derive(Debug)]
struct Slot {
    key: u64,
    chars: usize,
    block: Block,
    number: u32,
    opens: bool,
    height: f32,
    layout: Option<Rc<BlockLayout>>,
    layout_generation: u64,
    place: Place,
    cell: Option<CellSlot>,
    style: Option<BlockStyle>,
    reread: bool,
    fresh: bool,
    hiding: BlockHiding,
    drawn: Vec<(usize, DrawnRun)>,
    shown: Vec<(usize, DrawnRun)>,
    preview: Option<(usize, DrawnPreview)>,
    pad: (f32, f32),
    collapsed: bool,
    fade: f32,
    colored: Option<Vec<Vec<ColoredRange>>>,
    spoken: Option<Rc<SpokenBlock>>,
    parts: Rc<[Part]>,
    parts_left: bool,
    #[cfg(feature = "reflow")]
    letters: Option<u64>,
}

impl Slot {
    fn reread(&mut self, stamp: u64) {
        self.layout = None;
        self.spoken = None;
        self.layout_generation = stamp;
        self.reread = true;
        #[cfg(feature = "reflow")]
        {
            self.letters = None;
        }
    }
}

#[cfg(feature = "reflow")]
fn letters_of(doc: &Document, index: usize) -> Option<u64> {
    use std::hash::Hasher;
    let runs = doc.block_runs(index)?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for run in runs.iter() {
        hasher.write(run.text.as_bytes());
    }
    Some(hasher.finish())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CellSlot {
    table: usize,
    row: usize,
    col: usize,
}

#[derive(Debug)]
struct NodeSlot {
    view: Rc<dyn NodeView>,
    type_name: String,
    entry: Option<String>,
    attrs: Option<Rc<Attrs>>,
    level: usize,
    blocks: Range<usize>,
    shown: Option<(usize, usize)>,
    own: Option<(usize, usize)>,
    fade: f32,
    cell: Option<CellSlot>,
    dx: f32,
    dwidth: f32,
    insets: Insets,
    key: u64,
    top: f32,
    bottom: f32,
}

#[derive(Clone, Copy, Debug)]
struct KeptInsets {
    insets: Insets,
    measured: bool,
}

struct EstimateText {
    per_char: f32,
    body_size: f32,
}

impl MeasureText for EstimateText {
    fn label_width(&self, text: &str, _family: &str, size: f32) -> f32 {
        text.chars().count() as f32 * self.per_char * size / self.body_size.max(1.0)
    }
}

fn marks_at(marks: &[(usize, usize)], slot: usize) -> &[(usize, usize)] {
    if marks.is_empty() {
        return marks;
    }
    let start = marks.partition_point(|&(s, _)| s < slot);
    let end = start + marks[start..].partition_point(|&(s, _)| s == slot);
    &marks[start..end]
}

type Attrs = std::collections::BTreeMap<String, crate::model::AttrValue>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum InsetsKey {
    Container(String, usize, Option<SameAttrs>),
    Block(u64),
}

#[derive(Clone, Debug)]
struct SameAttrs(Rc<Attrs>);

impl PartialEq for SameAttrs {
    fn eq(&self, other: &SameAttrs) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SameAttrs {}

impl std::hash::Hash for SameAttrs {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::ptr::hash(Rc::as_ptr(&self.0), state);
    }
}

/// Where a block's box sits in document space and how wide it was laid
/// out.
///
/// Blocks outside a table stack at x 0 and the content width. A table
/// cell's blocks are placed by the grid instead: at the column's left
/// edge plus the cell's border and padding, at the column's width less
/// both, and at a y the grid decides rather than document order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// Left edge of the block's box in document space.
    pub x: f32,
    /// Top edge of the block's box in document space.
    pub y: f32,
    /// The width the block is laid out at.
    pub width: f32,
}

/// A place a node can be moved to and the line that shows it
/// ([`DocumentLayout::boundary_at`]): the place, and a horizontal line in
/// document space, `y` its height, from `x` and `width` wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundaryLine {
    /// The place ([`crate::engine::Command::MoveNode`]'s `to`).
    pub boundary: crate::engine::Boundary,
    /// Where the line is drawn.
    pub y: f32,
    /// Where it starts: the text edge of the node beside the place.
    pub x: f32,
    /// How long it is: to the right edge of that node.
    pub width: f32,
}

/// Where a block sits in its table's grid.
///
/// Indices and spans are the **grid's**, zero-based, which is what
/// AccessKit's `row_index` / `column_index` want; a spoken position adds
/// one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellPosition {
    /// The table the cell is in.
    pub table: crate::model::TableId,
    /// Rows in the table.
    pub rows: usize,
    /// Columns in the table.
    pub columns: usize,
    /// The cell's origin row.
    pub row: usize,
    /// The cell's origin column.
    pub column: usize,
    /// Rows the cell covers.
    pub row_span: usize,
    /// Columns the cell covers.
    pub column_span: usize,
    /// Whether it is a header cell.
    pub header: bool,
    /// Whether this block is the **first** of the cell: the one a spoken
    /// position is announced on, so a cell holding three paragraphs says
    /// where it is once.
    pub starts_cell: bool,
    /// Whether the cell is the table's top-left, which is where the
    /// table's own size is announced.
    pub starts_table: bool,
}

#[derive(Clone, Copy, Debug)]
struct Renumber {
    at: usize,
    end: usize,
    carried: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StackItem {
    Block(usize),
    Table(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resynced {
    Nothing,
    Stretch {
        start: usize,
        end: usize,
        delta: isize,
    },
    Everything,
}

impl Resynced {
    fn spliced(self, start: usize, old_end: usize, end: usize) -> Resynced {
        let d = end as isize - old_end as isize;
        match self {
            Resynced::Nothing => Resynced::Stretch {
                start,
                end,
                delta: d,
            },
            Resynced::Stretch {
                start: lo,
                end: hi,
                delta,
            } => Resynced::Stretch {
                start: lo.min(start),
                end: end + hi.saturating_sub(old_end),
                delta: delta + d,
            },
            Resynced::Everything => Resynced::Everything,
        }
    }

    fn reread(self, index: usize) -> Resynced {
        match self {
            Resynced::Nothing => Resynced::Stretch {
                start: index,
                end: index + 1,
                delta: 0,
            },
            Resynced::Stretch { start, end, delta } => Resynced::Stretch {
                start: start.min(index),
                end: end.max(index + 1),
                delta,
            },
            Resynced::Everything => Resynced::Everything,
        }
    }

    fn followed(self, before: usize) -> Option<usize> {
        match self {
            Resynced::Nothing => Some(before),
            Resynced::Stretch { start, end, delta } => {
                if before < start {
                    Some(before)
                } else if before as isize >= end as isize - delta {
                    before.checked_add_signed(delta)
                } else {
                    None
                }
            }
            Resynced::Everything => None,
        }
    }

    fn kept(self, reach: &Range<usize>, before: usize, after: usize) -> Option<isize> {
        match self {
            Resynced::Nothing => (after == before).then_some(0),
            Resynced::Stretch { start, end, delta } => {
                let end_before = end as isize - delta;
                if reach.end < start && after == before {
                    Some(0)
                } else if reach.start as isize > end_before
                    && after as isize == before as isize + delta
                {
                    Some(delta)
                } else {
                    None
                }
            }
            Resynced::Everything => None,
        }
    }
}

/// The first visible block and the scroll offset within it, used to keep
/// the viewport stable while blocks above it change height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Block index.
    pub block: usize,
    /// Scroll offset minus the block's top.
    pub offset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Measure {
    LayingOut,
    AlreadyLaidOut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Breaks {
    Boxed,
    Skipped,
}

const BREAK_BOX_EM: f32 = 0.25;

/// What a layout pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LayoutPass {
    /// Blocks shaped in this pass.
    pub blocks_laid_out: usize,
    /// Rows the blocks shaped in this pass ended inside a run the request
    /// asked to be kept whole
    /// ([`DocumentLayout::no_break_violations`]).
    pub no_break_violations: usize,
    /// First block intersecting the viewport plus overscan.
    pub first_block: usize,
    /// One past the last block intersecting the viewport plus overscan.
    pub end_block: usize,
}

/// The per-block height cache and layout driver for one document.
#[derive(Debug)]
pub struct DocumentLayout {
    slots: Vec<Slot>,
    starts: starts::Starts,
    object_users: HashMap<String, BTreeSet<usize>>,
    tally: Tally,
    walk: Walk,
    tables: Vec<TableBox>,
    table_maps: Option<std::sync::Arc<crate::model::TableMaps>>,
    grids_dirty: bool,
    width_preview: Option<(TableId, Vec<f32>)>,
    places_dirty: bool,
    width: f32,
    typography: Typography,
    avg_char_width: f32,
    generation: u64,
    document_generation: u64,
    document_changes: u64,
    synced: Option<ChangeMark>,
    resynced: Resynced,
    next_key: u64,
    body_glyph_box_height: Option<f32>,
    theme: Theme,
    scale: f32,
    shaper_generation: Option<u64>,
    registry: Registry,
    nodes: Vec<NodeSlot>,
    edges: NodeEdges,
    presentation: crate::view::presentation::Presentation,
    presented: Vec<presented::PresentedNode>,
    gap: GapState,
    table_collapsed: Vec<bool>,
    end_trailing: Option<f32>,
    presentation_changes: u64,
    reflow_changes: u64,
    may_have_block_views: bool,
    nodes_dirty: bool,
    padded: bool,
    nodes_unmeasured: bool,
    node_cache: NodeCache,
    parts: PartsState,
    in_view: Option<Range<usize>>,
    looks: Looks,
    hide: HideState,
    #[cfg(feature = "reflow")]
    reflow: ReflowState,
    empty_hint: Option<String>,
    empty_hint_generation: Option<u64>,
}

#[derive(Debug, Default)]
struct Registry {
    block_renderers: HashMap<String, Rc<dyn BlockRenderer>>,
    node_views: HashMap<String, Rc<dyn NodeView>>,
    inline_renderers: HashMap<String, Rc<dyn InlineRenderer>>,
    renderer_views: HashMap<String, Rc<dyn InlineNodeView>>,
    inline_views: HashMap<String, Rc<dyn InlineNodeView>>,
    text_colors: Vec<(String, Rc<dyn TextColors>)>,
    block_parts: Vec<(String, Rc<dyn BlockParts>)>,
}

#[derive(Debug, Default)]
struct Tally {
    blocks_visited: u64,
    layouts_performed: u64,
    spoken_built: u64,
    no_break_violations: usize,
    invalidations: u64,
    invisible_stops: usize,
    #[cfg_attr(not(debug_assertions), allow(dead_code))]
    invisible_reported: HashSet<(String, TokenRole)>,
}

#[derive(Debug, Default)]
struct NodeEdges {
    opens: Vec<(usize, usize)>,
    closes: Vec<(usize, usize)>,
    vopens: Vec<(usize, usize)>,
    vcloses: Vec<(usize, usize)>,
}

#[derive(Debug, Default)]
struct Walk {
    stack: Vec<StackItem>,
    stack_y: Vec<f32>,
    stack_pre: Vec<f32>,
    stack_end: f32,
    table_right: Vec<f32>,
}

#[derive(Debug, Default)]
struct PartsState {
    stale: bool,
    later: bool,
    asked: Vec<(usize, BlockChange)>,
    gone: Vec<(usize, Block)>,
}

#[cfg(feature = "reflow")]
#[derive(Debug, Default)]
struct ReflowState {
    snapshots: bool,
    snapshot: Option<crate::view::reflow::Snapshot>,
    edit_armed: bool,
    snap_armed: bool,
    edit_changes: u64,
    animate_undo_redo: bool,
}

#[derive(Debug, Default)]
struct Looks {
    drawn_annotations: BTreeSet<String>,
    mark_looks: BTreeMap<String, Look>,
    annotation_looks: BTreeMap<String, Look>,
    marks_measured: u64,
    outline_crossings: crate::view::crossings::CrossingCache,
    annotations: Option<(u64, Rc<Vec<Annotated>>)>,
}

#[derive(Debug, Default)]
struct NodeCache {
    insets: HashMap<InsetsKey, KeptInsets>,
    insets_requests: InsetsInvalidator,
    attrs: HashMap<String, Rc<Attrs>>,
    stale_attrs: Option<BTreeSet<String>>,
}

#[derive(Debug, Default)]
struct HideState {
    hiding: Option<Rc<Hiding>>,
    hidden: Rc<Hidden>,
    drawn: Rc<Drawn>,
    stale: bool,
    continues: bool,
    changes: u64,
    last_change: Option<HidingChange>,
}

#[derive(Debug, Default)]
struct GapState {
    placed: Vec<presented::PlacedGap>,
    unmeasured: bool,
    unboxed: bool,
    rooms: HashMap<presented::RoomKey, (f32, f32)>,
    rooms_stamp: Option<u64>,
}

/// One change to what is hidden that was not a change to the document
/// (a provider added or removed, [`crate::document::Edit::redraw`]), as
/// the layout took it in: what was hidden before and after, and the
/// layouts it dropped, with where each block was. The layouts the blocks
/// get next are the after state, so the two give every visible
/// character's position before and after, matched by document position:
/// what a smooth reflow between them needs. Nothing here animates; the
/// view snaps.
#[derive(Debug, Clone)]
pub struct HidingChange {
    /// What was hidden before.
    pub before: Rc<Hidden>,
    /// What is hidden now.
    pub after: Rc<Hidden>,
    /// The layouts the change dropped: block index, where the block's box
    /// was, and its layout then. Only blocks that were laid out and whose
    /// hiding changed are here.
    pub replaced: Vec<(usize, Place, Rc<BlockLayout>)>,
}

fn first_char_width(typography: &Typography) -> f32 {
    typography.body_size * 0.48
}

impl DocumentLayout {
    /// An empty layout; call [`DocumentLayout::sync`] before anything else.
    pub fn new(typography: Typography) -> DocumentLayout {
        let avg_char_width = first_char_width(&typography);
        let mut layout = DocumentLayout {
            slots: Vec::new(),
            starts: starts::Starts::default(),
            object_users: HashMap::new(),
            tally: Tally::default(),
            walk: Walk::default(),
            tables: Vec::new(),
            table_maps: None,
            grids_dirty: true,
            width_preview: None,
            places_dirty: true,
            width: 600.0,
            typography,
            avg_char_width,
            generation: 0,
            document_generation: 0,
            document_changes: 0,
            synced: None,
            resynced: Resynced::Nothing,
            next_key: 0,
            body_glyph_box_height: None,
            theme: Theme::light(),
            scale: 1.0,
            shaper_generation: None,
            registry: Registry::default(),
            nodes: Vec::new(),
            edges: NodeEdges::default(),
            presentation: crate::view::presentation::Presentation::default(),
            presented: Vec::new(),
            gap: GapState::default(),
            table_collapsed: Vec::new(),
            end_trailing: None,
            presentation_changes: 0,
            reflow_changes: 0,
            may_have_block_views: false,
            nodes_dirty: true,
            padded: false,
            nodes_unmeasured: false,
            node_cache: NodeCache::default(),
            parts: PartsState::default(),
            in_view: None,
            looks: Looks::default(),
            hide: HideState::default(),
            #[cfg(feature = "reflow")]
            reflow: ReflowState::default(),
            empty_hint: None,
            empty_hint_generation: None,
        };
        layout.registry.block_renderers.insert(
            builtin::HORIZONTAL_RULE.to_owned(),
            Rc::new(crate::view::block_atoms::HorizontalRule),
        );
        layout.registry.block_renderers.insert(
            builtin::IMAGE.to_owned(),
            Rc::new(crate::view::block_atoms::ImagePlaceholder),
        );
        layout
            .registry
            .node_views
            .insert(builtin::BLOCKQUOTE.to_owned(), Rc::new(QuoteView));
        layout
    }

    /// The palette the runs are shaped with.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Replace the palette. Colors are baked into the shaped runs, so a
    /// different scheme re-lays-out every block, exactly as a typography
    /// change does. The view calls this each frame from the window's
    /// appearance.
    pub fn set_theme(&mut self, theme: Theme) {
        if self.theme != theme {
            self.theme = theme;
            self.invalidate_all();
        }
    }

    /// Device pixels per logical pixel, as the last frame reported it.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Replace the device scale. A shaper that snaps glyphs to whole
    /// device pixels quantizes its per-character positions to
    /// `1 / scale`, so a block shaped at one scale is wrong at another
    /// and every layout is dropped, exactly as for a theme or typography
    /// change. The view calls this each frame with
    /// [`crate::adapter::front_end::FrontEnd::scale`].
    pub fn set_scale(&mut self, scale: f32) {
        let scale = scale.max(f32::MIN_POSITIVE);
        if (scale - self.scale).abs() > f32::EPSILON {
            self.scale = scale;
            self.drop_layouts();
        }
    }

    /// The shaper says its earlier lines can no longer be painted:
    /// a different [`crate::extension::shaper::Shaper::generation`] from the one the
    /// blocks in hand were shaped under drops every layout.
    ///
    /// Called once per frame. The first call only records: there is
    /// nothing yet that could be stale.
    pub fn note_shaper_generation(&mut self, generation: u64) {
        if self.shaper_generation.is_some_and(|had| had != generation) {
            self.looks.outline_crossings.clear();
            self.drop_layouts();
            self.forget_node_insets();
        }
        self.shaper_generation = Some(generation);
    }

    /// Register the renderer for a block **type name**: every block of
    /// that type is measured and painted by it instead of by the view's own
    /// block decoration. Replaces any renderer already registered for the
    /// name, and re-lays-out every block (the heights are the renderer's).
    pub fn set_block_renderer(
        &mut self,
        type_name: impl Into<String>,
        renderer: Rc<dyn BlockRenderer>,
    ) -> Option<Rc<dyn BlockRenderer>> {
        let previous = self
            .registry
            .block_renderers
            .insert(type_name.into(), renderer);
        self.invalidate_all();
        previous
    }

    /// Remove the renderer for a block type name.
    pub fn remove_block_renderer(&mut self, type_name: &str) -> Option<Rc<dyn BlockRenderer>> {
        let previous = self.registry.block_renderers.remove(type_name);
        if previous.is_some() {
            self.invalidate_all();
        }
        previous
    }

    /// The renderer registered for a block type name, if any.
    pub fn block_renderer(&self, type_name: &str) -> Option<&Rc<dyn BlockRenderer>> {
        self.registry.block_renderers.get(type_name)
    }

    /// Register the node view for a container or block **type name**
    /// ([`crate::extension::node`]): every container of that type, or every
    /// block of it, keeps the room its view asks for and is painted by
    /// it. Replaces any view already registered for the name (the
    /// built-in `blockquote`'s is [`QuoteView`]), and lays every block
    /// out again. Answers the view it replaced.
    ///
    /// A block type with a [`BlockRenderer`] keeps it: the renderer draws
    /// the block's box, the node view its frame around it.
    pub fn set_node_view(
        &mut self,
        type_name: impl Into<String>,
        view: Rc<dyn NodeView>,
    ) -> Option<Rc<dyn NodeView>> {
        let previous = self.registry.node_views.insert(type_name.into(), view);
        self.node_views_changed();
        previous
    }

    /// Remove the node view for a type name: its nodes keep no room and
    /// are painted by nobody. Removing `blockquote`'s takes the
    /// quotation's inset and bar away.
    pub fn remove_node_view(&mut self, type_name: &str) -> Option<Rc<dyn NodeView>> {
        let previous = self.registry.node_views.remove(type_name);
        if previous.is_some() {
            self.node_views_changed();
        }
        previous
    }

    /// The node view registered for a type name, if any.
    pub fn node_view(&self, type_name: &str) -> Option<&Rc<dyn NodeView>> {
        self.registry.node_views.get(type_name)
    }

    fn node_views_changed(&mut self) {
        self.may_have_block_views = self
            .registry
            .node_views
            .keys()
            .any(|name| name != builtin::BLOCKQUOTE);
        self.forget_node_insets();
        self.invalidate_all();
        self.grids_dirty = true;
    }

    fn forget_node_insets(&mut self) {
        self.node_cache.insets.clear();
        self.nodes_dirty = true;
    }

    /// Ask one node's view for its insets again at the next layout pass:
    /// furniture whose size is the host's own business changed
    /// ([`crate::extension::node`], "Asking one node again"). `node` is a node
    /// a view is registered for, or any position inside it. Answers
    /// whether the layout has such a node now.
    ///
    /// Every other node keeps what its view answered. The node's blocks
    /// are shaped again only if its side insets moved; a new top or bottom
    /// inset moves what follows the node without shaping anything. The
    /// tops of the blocks are placed again as for any change of a block's
    /// height, a pass of additions over the page that shapes nothing.
    ///
    /// A host that cannot reach the layout where it learns the size (in
    /// the middle of the editor's own frame) asks through
    /// [`DocumentLayout::insets_invalidator`] instead.
    pub fn invalidate_node_insets(&mut self, node: &NodeRef) -> bool {
        let known = self.find_node(node).is_some();
        if known {
            self.node_cache.insets_requests.invalidate(node.clone());
        }
        known
    }

    /// A handle that asks for nodes' insets again from anywhere, while the
    /// editor that owns this layout is borrowed too: what a node's live
    /// element holds to report a new size of its furniture from inside the
    /// editor's frame. A request made while a front end hosts the nodes'
    /// elements is taken into the frame being drawn
    /// ([`crate::extension::node`], "Asking one node again").
    pub fn insets_invalidator(&self) -> InsetsInvalidator {
        self.node_cache.insets_requests.clone()
    }

    fn take_insets_requests(&mut self, doc: &Document) -> bool {
        if !self.node_cache.insets_requests.is_pending() {
            return false;
        }
        let requests = self.node_cache.insets_requests.take();
        if self.nodes_dirty {
            self.rebuild_nodes(doc, None);
        }
        let mut any = false;
        for request in requests {
            let Some(n) = self.find_node(&request) else {
                continue;
            };
            let key = self.insets_key(&self.nodes[n]);
            if let Some(kept) = self.node_cache.insets.get_mut(&key) {
                kept.measured = false;
            }
            any = true;
        }
        self.nodes_unmeasured |= any;
        any
    }

    /// Register the renderer for an inline atom **family**: every atom of
    /// that family is measured and painted by it instead of by the view's
    /// default chip. Replaces any renderer already registered for the
    /// name, and re-lays-out every block (the widths are the renderer's).
    ///
    /// A compatibility shim over [`InlineNodeView`] for this release
    /// ([`crate::extension::inline`], "Atoms"): the renderer is measured and
    /// painted through a view that calls it. A view registered for the
    /// same family ([`Self::set_inline_view`]) is used instead.
    pub fn set_inline_renderer(
        &mut self,
        family: impl Into<String>,
        renderer: Rc<dyn InlineRenderer>,
    ) -> Option<Rc<dyn InlineRenderer>> {
        let family = family.into();
        self.registry.renderer_views.insert(
            family.clone(),
            Rc::new(RendererView(renderer.clone())) as Rc<dyn InlineNodeView>,
        );
        let previous = self.registry.inline_renderers.insert(family, renderer);
        self.invalidate_all();
        previous
    }

    /// Remove the renderer for an atom family.
    pub fn remove_inline_renderer(&mut self, family: &str) -> Option<Rc<dyn InlineRenderer>> {
        self.registry.renderer_views.remove(family);
        let previous = self.registry.inline_renderers.remove(family);
        if previous.is_some() {
            self.invalidate_all();
        }
        previous
    }

    fn atom_view(&self, family: &str) -> Option<Rc<dyn InlineNodeView>> {
        self.registry
            .inline_views
            .get(family)
            .or_else(|| self.registry.renderer_views.get(family))
            .cloned()
    }

    /// True when a view is registered for some inline node type
    /// ([`Self::set_inline_view`]; a renderer's shim is not one): the
    /// view then tracks what the pointer is over
    /// ([`crate::extension::inline`], "State and the pointer").
    pub fn has_inline_views(&self) -> bool {
        !self.registry.inline_views.is_empty()
    }

    /// What assistive technology should call the inline container `id`,
    /// as the view registered for its type names it
    /// ([`InlineNodeView::accessible_name`]): `None` for a node whose view
    /// names nothing, with no view, or not in `doc`. Read from the
    /// document; its block need not be laid out.
    pub fn inline_accessible_name(
        &self,
        doc: &Document,
        id: &crate::model::InstanceId,
    ) -> Option<String> {
        self.inline_accessible(doc, id).map(|(name, _)| name)
    }

    pub(crate) fn inline_accessible(
        &self,
        doc: &Document,
        id: &crate::model::InstanceId,
    ) -> Option<(String, crate::view::inline::InlineRole)> {
        let view = self.registry.inline_views.get(id.family())?;
        let node = doc.inline(id)?;
        let index = doc.cache.block_index_at(node.open.saturating_sub(1));
        let style = match self.block_layout(index) {
            Some(layout) => layout.style,
            None => self.block_style(doc.schema(), &doc.block(index)?.block),
        };
        let facts = crate::view::inline::NodeFacts::of(doc, &node);
        let info = facts.info(&node, style, &self.typography);
        let name = view.accessible_name(&info, doc)?;
        Some((name, view.accessible_role(&info, doc)))
    }

    /// The renderer registered for an atom family, if any.
    pub fn inline_renderer(&self, family: &str) -> Option<&Rc<dyn InlineRenderer>> {
        self.registry.inline_renderers.get(family)
    }

    /// Register the view of an inline node **type**
    /// ([`crate::extension::inline`]): an inline container type, whose nodes
    /// have their tokens' room asked of it and are painted by it, or an
    /// inline atom family, whose atoms it measures and paints in place of
    /// the default chip (and of a renderer registered for the family).
    /// Replaces any view already registered for the name, and re-lays-out
    /// every block (the rooms are the view's).
    pub fn set_inline_view(
        &mut self,
        type_name: impl Into<String>,
        view: Rc<dyn InlineNodeView>,
    ) -> Option<Rc<dyn InlineNodeView>> {
        let previous = self.registry.inline_views.insert(type_name.into(), view);
        self.invalidate_all();
        previous
    }

    /// Remove the view of an inline node type.
    pub fn remove_inline_view(&mut self, type_name: &str) -> Option<Rc<dyn InlineNodeView>> {
        let previous = self.registry.inline_views.remove(type_name);
        if previous.is_some() {
            self.invalidate_all();
        }
        previous
    }

    /// The view registered for an inline node type, if any.
    pub fn inline_view(&self, type_name: &str) -> Option<&Rc<dyn InlineNodeView>> {
        self.registry.inline_views.get(type_name)
    }

    /// Color ranges of text with `colors`, registered under `name`
    /// ([`TextColors`]): replaces what was registered under the name, in
    /// its place, or goes after everything already registered (and wins
    /// over it where they overlap). Every block is laid out again. Answers
    /// what it replaced.
    pub fn set_text_colors(
        &mut self,
        name: impl Into<String>,
        colors: Rc<dyn TextColors>,
    ) -> Option<Rc<dyn TextColors>> {
        let name = name.into();
        let previous = match self
            .registry
            .text_colors
            .iter_mut()
            .find(|(n, _)| *n == name)
        {
            Some((_, slot)) => Some(std::mem::replace(slot, colors)),
            None => {
                self.registry.text_colors.push((name, colors));
                None
            }
        };
        self.invalidate_all();
        previous
    }

    /// Stop coloring text with what is registered under `name`.
    pub fn remove_text_colors(&mut self, name: &str) -> Option<Rc<dyn TextColors>> {
        let at = self
            .registry
            .text_colors
            .iter()
            .position(|(n, _)| n == name)?;
        let (_, previous) = self.registry.text_colors.remove(at);
        self.invalidate_all();
        Some(previous)
    }

    /// Whether anything colors text.
    pub fn has_text_colors(&self) -> bool {
        !self.registry.text_colors.is_empty()
    }

    /// The text colors changed (a new search query, a finished parse):
    /// every block asks them again when it is next laid out. Heights stay
    /// as they were, since a color moves no glyph, so nothing on screen
    /// jumps; the blocks on screen are shaped again on the next frame.
    pub fn recolor(&mut self) {
        if self.has_text_colors() {
            self.invalidate_all();
        }
    }

    /// The colors registered under `name` changed for some blocks only:
    /// ask them again for every block that has a layout, and drop the
    /// layout of just the blocks whose answer differs from the one they
    /// were laid out with. Answers how many were dropped (none for a name
    /// nothing is registered under).
    ///
    /// [`Self::recolor`] drops every layout, so every block on screen is
    /// shaped again; this shapes again only the blocks whose colors moved,
    /// for colors that follow every edit (a review's suggestion inks,
    /// say). The answer a block was laid out with stays with the block
    /// across edits elsewhere, so ranges given relative to the block's
    /// text change nothing in a block that only moved in the document.
    /// Only `name` is asked, so colors registered under other names that
    /// are not yet up to date with an edit drop nothing here. It costs one
    /// [`TextColors::colors`] call per laid-out block, with the block's
    /// text read from `doc`: cheap for colors looked up from state, while a
    /// provider that parses on each call is better served by
    /// [`Self::recolor`] when its answer changes.
    pub fn recolor_changed(&mut self, name: &str, doc: &Document) -> usize {
        let Some(which) = self
            .registry
            .text_colors
            .iter()
            .position(|(n, _)| n == name)
        else {
            return 0;
        };
        let colors = self.registry.text_colors[which].1.clone();
        let stamp = self.tally.invalidations + 1;
        let mut dropped = 0;
        for index in 0..self.slots.len() {
            let slot = &self.slots[index];
            let Some(had) = slot
                .layout
                .as_ref()
                .and(slot.colored.as_ref())
                .and_then(|answers| answers.get(which))
            else {
                continue;
            };
            let text: String = doc
                .block_runs(index)
                .unwrap_or_default()
                .iter()
                .map(|run| run.text.as_str())
                .collect();
            let now = colors.colors(&TextBlock {
                index,
                block: &slot.block,
                text: &text,
            });
            if now == *had {
                continue;
            }
            let slot = &mut self.slots[index];
            slot.layout = None;
            slot.colored = None;
            slot.layout_generation = stamp;
            dropped += 1;
        }
        if dropped > 0 {
            self.tally.invalidations = stamp;
            self.places_dirty = true;
        }
        dropped
    }

    /// Measure every on-screen annotation of `kind` each frame and hand
    /// it to the extensions ([`crate::extension::Canvas::annotations`]).
    /// A view calls this for the annotation kinds its document's features
    /// paint ([`crate::document::Feature::annotation`]).
    /// The view draws nothing for an annotation on its own: what one
    /// looks like is the application's. Unlike registering a renderer
    /// this lays nothing out again, since an annotation reserves no space
    /// and moves no glyph.
    pub fn draw_annotations(&mut self, kind: impl Into<String>) {
        self.looks.drawn_annotations.insert(kind.into());
    }

    /// Stop measuring annotations of `kind` for the extensions.
    pub fn stop_drawing_annotations(&mut self, kind: &str) -> bool {
        self.looks.drawn_annotations.remove(kind)
    }

    /// Whether an installed extension draws annotations of `kind`.
    pub fn draws_annotations(&self, kind: &str) -> bool {
        self.looks.drawn_annotations.contains(kind)
    }

    /// Draw every mark named `name` as `look` says
    /// ([`crate::view::look`]): its glyph parts in the runs it is shaped
    /// from, its rows measured with its block and its washes and lines
    /// drawn by the view. A view calls this for the marks its document's
    /// features declare with a look that is not plain
    /// ([`crate::document::Feature::mark`]). A change of look lays every
    /// block out again, as a change of theme does.
    pub fn set_mark_look(&mut self, name: impl Into<String>, look: Look) {
        self.looks.mark_looks.insert(name.into(), look);
        self.drop_layouts();
    }

    /// Draw marks named `name` as plain text again.
    pub fn remove_mark_look(&mut self, name: &str) -> bool {
        let had = self.looks.mark_looks.remove(name).is_some();
        if had {
            self.drop_layouts();
        }
        had
    }

    /// The look marks named `name` are drawn with, if they have one.
    pub fn mark_look(&self, name: &str) -> Option<&Look> {
        self.looks.mark_looks.get(name)
    }

    /// Draw the washes and lines of `look` for every annotation of `kind`
    /// on screen ([`crate::adapter::front_end::paint::Decorations::strokes`]). The kind
    /// is measured each frame as [`Self::draw_annotations`] says. Its glyph
    /// parts go into the runs the annotated text is shaped from, as a
    /// mark's do, so a look with glyph parts lays every block out again.
    pub fn set_annotation_look(&mut self, kind: impl Into<String>, look: Look) {
        let glyphs = look.has_glyphs();
        let had = self
            .looks
            .annotation_looks
            .insert(kind.into(), look)
            .is_some_and(|had| had.has_glyphs());
        if glyphs || had {
            self.drop_layouts();
        }
    }

    /// Stop drawing a look for annotations of `kind`.
    pub fn remove_annotation_look(&mut self, kind: &str) -> bool {
        let Some(had) = self.looks.annotation_looks.remove(kind) else {
            return false;
        };
        if had.has_glyphs() {
            self.drop_layouts();
        }
        true
    }

    /// The look annotations of `kind` are drawn with, if they have one.
    pub fn annotation_look(&self, kind: &str) -> Option<&Look> {
        self.looks.annotation_looks.get(kind)
    }

    /// How many blocks had the rows of their marked runs measured
    /// ([`BlockLayout::marked`]), over the layout's life: once each time
    /// a block with a mark whose look is not plain is laid out, and never
    /// in a frame that lays no block out.
    pub fn marks_measured(&self) -> u64 {
        self.looks.marks_measured
    }

    /// Whether the frame has to read the document's annotations at all:
    /// some kind is drawn. False by default, which lets a frame skip them
    /// entirely.
    pub fn has_drawn_annotations(&self) -> bool {
        !self.looks.drawn_annotations.is_empty()
    }

    /// Every range annotation in the document, derived once per
    /// document change rather than once per frame.
    ///
    /// [`Document::annotations`] is a whole derivation — every
    /// instanced mark, every payload, sorted — and on a document
    /// carrying thousands of annotations it is milliseconds. A
    /// frame in which an extension draws a kind wants it every time,
    /// and between two frames it can only have changed if the document
    /// did, which is what `document_generation` says. Keyed on the same
    /// counter the block layouts are, so a document edited behind the
    /// view's back (without [`Self::sync`]) is as stale here as there.
    pub fn annotations(&mut self, doc: &Document) -> Rc<Vec<Annotated>> {
        if let Some((generation, annotations)) = &self.looks.annotations
            && *generation == self.document_generation
        {
            return annotations.clone();
        }
        let annotations = Rc::new(doc.annotations());
        self.looks.annotations = Some((self.document_generation, annotations.clone()));
        annotations
    }

    /// Share the document's hidden text with the layout: from the next
    /// [`Self::sync`] on, the layout lays the document out as the
    /// providers answer for it, the same answer the caret moves by. A
    /// layout made by [`crate::adapter::front_end::Mount::open`] has the
    /// document's already, and every frame makes sure of it. `None` hides
    /// nothing again at the next sync.
    pub fn set_hiding(&mut self, hiding: Option<Rc<Hiding>>) {
        let same = match (&self.hide.hiding, &hiding) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.hide.hiding = hiding;
            self.hide.stale = true;
        }
    }

    /// The hidden text attached with [`Self::set_hiding`].
    pub fn hiding(&self) -> Option<&Rc<Hiding>> {
        self.hide.hiding.as_ref()
    }

    /// What is hidden as the layout last took it in: what its blocks are
    /// laid out with.
    pub fn hidden(&self) -> &Rc<Hidden> {
        &self.hide.hidden
    }

    /// Lay `doc` out with `hidden` hidden, now: for a layout used without
    /// an editor, with a set resolved against `doc` as the layout was last
    /// synced to it ([`Hidden::resolve`]). A layout with hidden text
    /// attached ([`Self::set_hiding`]) takes the attached one's answer
    /// again at its next sync.
    pub fn set_hidden(&mut self, doc: &Document, hidden: Rc<Hidden>) {
        self.apply_hidden(doc, hidden);
    }

    /// How many changes to what is hidden that were not the document's
    /// have reached the layout: each one a provider added or removed or a
    /// [`crate::document::Edit::redraw`], taken in at one sync, the seam a
    /// view that animates hiding and showing watches. An edit that moves
    /// a hidden range with the text does not count.
    pub fn hiding_changes(&self) -> u64 {
        self.hide.changes
    }

    /// The last change [`Self::hiding_changes`] counted, with what the
    /// layout looked like before it.
    pub fn last_hiding_change(&self) -> Option<&HidingChange> {
        self.hide.last_change.as_ref()
    }

    /// Record, at every change [`Self::hiding_changes`] counts, where
    /// every block and table was and the layouts of the blocks laid out,
    /// before the change took effect ([`crate::view::reflow::Snapshot`]):
    /// what a motion of hiding and showing starts from. Off by default,
    /// and then nothing is recorded or computed. A front end's
    /// [`crate::view::reflow::Driver`] turns it on with the motion; call
    /// it yourself only to build [`crate::view::reflow::Reflow`]s of your
    /// own.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_reflow_snapshots(&mut self, on: bool) {
        self.reflow.snapshots = on;
        self.reflow.edit_armed = false;
        if !on {
            self.reflow.snapshot = None;
        }
    }

    /// Animate the changes to the document this layout takes in from now
    /// until the next frame is prepared, as one motion with any change of
    /// what is hidden or of the presentation in that frame: what was on
    /// the page slides and fades to where it is after, text the edit moved
    /// from one block to another included ([`crate::view::reflow`], "After
    /// an edit"). For a host that edits the document itself (a paragraph
    /// split or joined, words moved to the next block) and wants the
    /// motion of hiding and showing for it.
    ///
    /// Nothing happens unless the motion is on
    /// ([`Self::set_reflow_snapshots`], a front end's `set_reflow`). Every
    /// other change to the document snaps, as it always did: typing,
    /// commands, merges, a host's edit it did not ask to animate. The
    /// next frame, a key, a click or the input method ends the request,
    /// so typing after it never animates. Front ends forward it
    /// (`animate_next_edit` on GPUI's and egui's views and the front end
    /// core's [`crate::adapter::front_end::Bound`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn animate_next_edit(&mut self) {
        self.reflow.edit_armed = true;
    }

    /// Take in the next change of what is hidden (or of the presentation)
    /// without the motion: it snaps, as typing does, and a motion running
    /// ends with it. The opposite of [`Self::animate_next_edit`], for a
    /// host whose hidden text changes for a reason that is not hiding or
    /// showing text: a placeholder whose room grows as the application
    /// redraws what it stands for. Taken by the next frame, whether or not
    /// a change came; nothing with the motion off.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn snap_next_change(&mut self) {
        self.reflow.snap_armed = true;
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn take_snap_request(&mut self) -> bool {
        std::mem::take(&mut self.reflow.snap_armed)
    }

    /// Whether the changes to the document taken in now are animated
    /// ([`Self::animate_next_edit`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn animates_next_edit(&self) -> bool {
        self.reflow.edit_armed
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn disarm_edit(&mut self) {
        self.reflow.edit_armed = false;
    }

    /// Animate every Undo and Redo the view runs (a key, a command it
    /// executes), as [`Self::animate_next_edit`] does a host's edit: the
    /// text an undo puts back slides and fades in, what it takes out
    /// fades out. Off by default. A host that keeps its own history and
    /// edits the document for an undo asks [`Self::animate_next_edit`]
    /// instead.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn set_animate_undo_redo(&mut self, on: bool) {
        self.reflow.animate_undo_redo = on;
    }

    /// Whether the view's Undo and Redo animate
    /// ([`Self::set_animate_undo_redo`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn animates_undo_redo(&self) -> bool {
        self.reflow.animate_undo_redo
    }

    /// How many changes to the document a motion animates have reached the
    /// layout ([`Self::animate_next_edit`]): each sync that took one in
    /// counts one, and each counts in [`Self::reflow_changes`] too.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn edit_changes(&self) -> u64 {
        self.reflow.edit_changes
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn keep_reflow_snapshot(&mut self, snapshot: Option<crate::view::reflow::Snapshot>) {
        let change = self.reflow_changes;
        match (&mut self.reflow.snapshot, snapshot) {
            (Some(waiting), _) => waiting.change = change,
            (None, Some(snapshot)) => {
                self.reflow.snapshot = Some(crate::view::reflow::Snapshot { change, ..snapshot });
            }
            (None, None) => {}
        }
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn wants_reflow_snapshot(&self) -> bool {
        self.reflow.snapshots && self.reflow.snapshot.is_none()
    }

    #[cfg(feature = "reflow")]
    fn reflow_edit_begin(&mut self) -> bool {
        if !self.reflow.snapshots {
            return false;
        }
        if !self.reflow.edit_armed {
            self.reflow.snapshot = None;
            return false;
        }
        if self.reflow.snapshot.is_none() {
            self.reflow.snapshot = Some(self.reflow_snapshot_now());
        }
        true
    }

    #[cfg(feature = "reflow")]
    fn reflow_edit_end(&mut self, rewritten: Vec<u64>) {
        self.reflow.edit_changes += 1;
        self.reflow_changes += 1;
        let change = self.reflow_changes;
        if let Some(snapshot) = &mut self.reflow.snapshot {
            snapshot.edited = true;
            snapshot.change = change;
            snapshot.rewritten.extend(rewritten);
            snapshot.rewritten.sort_unstable();
            snapshot.rewritten.dedup();
        }
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn block_key(&self, index: usize) -> u64 {
        self.slots.get(index).map_or(0, |slot| slot.key)
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn block_chars(&self, index: usize) -> usize {
        self.slots.get(index).map_or(0, |slot| slot.chars)
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn block_letters(&self, index: usize) -> Option<u64> {
        self.slots.get(index).and_then(|slot| slot.letters)
    }

    /// The snapshot the last change to what is hidden recorded, if it has
    /// not been taken yet ([`Self::set_reflow_snapshots`]).
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    pub fn take_reflow_snapshot(&mut self) -> Option<crate::view::reflow::Snapshot> {
        self.reflow.snapshot.take()
    }

    #[cfg(feature = "reflow")]
    pub(crate) fn reflow_snapshot_now(&mut self) -> crate::view::reflow::Snapshot {
        self.ensure_places();
        let content_height = self.content_height();
        let gaps = self
            .gap_frames_between()
            .into_iter()
            .map(|(gap, frame, above, below)| crate::view::reflow::GapShot {
                gap,
                frame,
                above,
                below,
            })
            .collect();
        crate::view::reflow::Snapshot {
            change: self.reflow_changes + 1,
            keys: self.slots.iter().map(|slot| slot.key).collect(),
            starts: (0..self.slots.len()).map(|i| self.block_start(i)).collect(),
            chars: self.slots.iter().map(|slot| slot.chars).collect(),
            letters: self.slots.iter().map(|slot| slot.letters).collect(),
            gaps,
            edited: false,
            rewritten: Vec::new(),
            places: self.slots.iter().map(|slot| slot.place).collect(),
            heights: self.slots.iter().map(|slot| slot.height).collect(),
            whole: self
                .slots
                .iter()
                .map(|slot| slot.hiding.whole || slot.collapsed)
                .collect(),
            layouts: self.slots.iter().map(|slot| slot.layout.clone()).collect(),
            content_height,
            tables: self
                .tables
                .iter()
                .enumerate()
                .map(|(t, table)| {
                    let mut shot = crate::view::reflow::TableShot::of(table);
                    shot.hidden |= self.table_collapsed.get(t).copied().unwrap_or(false);
                    shot
                })
                .collect(),
        }
    }

    fn apply_hiding(&mut self, doc: &Document) {
        let first: Option<Vec<Range<usize>>> = self.in_view.clone().map(|view| vec![view]);
        self.apply_hiding_for(doc, first.as_deref());
    }

    fn apply_hiding_for(&mut self, doc: &Document, first: Option<&[Range<usize>]>) {
        let Some(hiding) = self.hide.hiding.clone() else {
            if !self.hide.hidden.is_empty() {
                self.apply_hidden(doc, Rc::new(Hidden::default()));
            }
            if !self.hide.drawn.is_empty() {
                self.apply_drawn(Rc::new(Drawn::default()));
            }
            return;
        };
        let stale = self.hide.stale;
        let hidden = match first {
            Some(first) => hiding.resolve_first(doc, first),
            None => hiding.resolve(doc),
        };
        if !Rc::ptr_eq(&hidden, &self.hide.hidden) || stale {
            self.apply_hidden(doc, hidden);
        }
        let drawn = match first {
            Some(first) => hiding.drawn_first(doc, first),
            None => hiding.drawn(doc),
        };
        if !Rc::ptr_eq(&drawn, &self.hide.drawn) || stale {
            self.apply_drawn(drawn);
        }
    }

    fn apply_drawn(&mut self, drawn: Rc<Drawn>) {
        let before = std::mem::replace(&mut self.hide.drawn, drawn.clone());
        if drawn.is_empty()
            && before.is_empty()
            && self
                .slots
                .iter()
                .all(|s| s.drawn.is_empty() && s.shown.is_empty() && s.preview.is_none())
        {
            return;
        }
        let stamp = self.tally.invalidations + 1;
        let mut dropped = false;
        let mut start = 0;
        for slot in &mut self.slots {
            let text = start + 1;
            start += 1 + slot.chars;
            let wanted_preview = drawn
                .block_preview(text, slot.chars)
                .map(|(at, preview)| (at, preview.clone()));
            let wanted = drawn.block_runs(text, slot.chars);
            let shown = drawn.block_shown(text, slot.chars);
            let alike = |wanted: &[(usize, &DrawnRun)], had: &[(usize, DrawnRun)]| {
                wanted.len() == had.len()
                    && wanted
                        .iter()
                        .zip(had)
                        .all(|((at, run), (had_at, had))| at == had_at && drawn_alike(run, had))
            };
            if alike(&wanted, &slot.drawn)
                && alike(&shown, &slot.shown)
                && wanted_preview == slot.preview
            {
                for ((_, run), (_, had)) in wanted.iter().zip(&mut slot.drawn) {
                    had.pos = run.pos;
                }
                for ((_, run), (_, had)) in shown.iter().zip(&mut slot.shown) {
                    had.pos = run.pos;
                }
                continue;
            }
            slot.shown = shown
                .into_iter()
                .map(|(at, run)| (at, run.clone()))
                .collect();
            slot.preview = wanted_preview;
            slot.drawn = wanted
                .into_iter()
                .map(|(at, run)| (at, run.clone()))
                .collect();
            slot.spoken = None;
            if slot.layout.take().is_some() {
                dropped = true;
            }
            slot.layout_generation = stamp;
        }
        if dropped {
            self.tally.invalidations = stamp;
            self.places_dirty = true;
        }
    }

    /// Lay `doc` out with `drawn` drawn, now: for a layout used without an
    /// editor, with a set resolved against `doc` as the layout was last
    /// synced to it ([`Drawn::resolve`]). A layout with hidden text
    /// attached ([`Self::set_hiding`]) takes the attached one's drawn text
    /// again at its next sync.
    pub fn set_drawn(&mut self, drawn: Rc<Drawn>) {
        self.apply_drawn(drawn);
    }

    /// What is drawn as the layout last took it in
    /// ([`crate::engine::drawn`]): what its blocks are laid out with.
    pub fn drawn(&self) -> &Rc<Drawn> {
        &self.hide.drawn
    }

    fn apply_hidden(&mut self, doc: &Document, hidden: Rc<Hidden>) {
        let schema = doc.schema();
        self.hide.stale = false;
        let generation = |h: &Hidden| h.stamp().map(|(_, g)| g);
        let theirs =
            |before: &Hidden| hidden.stamp().is_none() || generation(&hidden) != generation(before);
        #[cfg(feature = "reflow")]
        let snapshot = (self.wants_reflow_snapshot()
            && !(hidden.is_empty() && self.hide.hidden.is_empty())
            && theirs(&self.hide.hidden))
        .then(|| self.reflow_snapshot_now());
        let before = std::mem::replace(&mut self.hide.hidden, hidden.clone());
        if hidden.is_empty() && before.is_empty() {
            return;
        }
        let theirs = theirs(&before);
        let stamp = self.tally.invalidations + 1;
        let mut dropped = false;
        let mut heights: Vec<usize> = Vec::new();
        let mut replaced: Vec<(usize, Place, Rc<BlockLayout>)> = Vec::new();
        let mut start = 0;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let at = start;
            start += 1 + slot.chars;
            let wanted = hidden.block_hiding(index, at, slot.chars);
            if wanted == slot.hiding {
                continue;
            }
            if wanted.whole != slot.hiding.whole || wanted.band != slot.hiding.band {
                heights.push(index);
            }
            slot.hiding = wanted;
            slot.spoken = None;
            if let Some(layout) = slot.layout.take()
                && theirs
            {
                replaced.push((index, slot.place, layout));
            }
            slot.layout_generation = stamp;
            dropped = true;
        }
        if !heights.is_empty() {
            let heights: Vec<(usize, f32)> = heights
                .into_iter()
                .map(|index| (index, self.slot_estimate(schema, index)))
                .collect();
            for (index, height) in heights {
                self.slots[index].height = height;
            }
            self.places_dirty = true;
            if !self.nodes.is_empty() {
                self.nodes_dirty = true;
            }
        }
        if dropped {
            self.tally.invalidations = stamp;
            self.places_dirty = true;
        }
        if theirs {
            self.hide.changes += 1;
            self.reflow_changes += 1;
            self.hide.last_change = Some(HidingChange {
                before,
                after: hidden,
                replaced,
            });
            #[cfg(feature = "reflow")]
            if self.reflow.snapshots {
                self.keep_reflow_snapshot(snapshot);
            }
        }
        if self.nodes_dirty {
            self.rebuild_nodes(doc, None);
        }
    }

    /// The typography in use.
    pub fn typography(&self) -> &Typography {
        &self.typography
    }

    /// Replace the typography; every block is re-laid-out. A layout that
    /// has laid out no block yet estimates every block again in the new
    /// typography at its next [`DocumentLayout::sync`], as one made in it
    /// ([`DocumentLayout::new`]) would.
    pub fn set_typography(&mut self, typography: Typography) {
        if self.typography != typography {
            if self.tally.layouts_performed == 0 {
                self.avg_char_width = first_char_width(&typography);
                self.synced = None;
            }
            self.typography = typography;
            self.body_glyph_box_height = None;
            self.forget_node_insets();
            self.invalidate_all();
            self.grids_dirty = true;
            self.rebuild_grids();
            self.gap.unboxed = true;
        }
    }

    /// The content width blocks are laid out at.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// Set the content width. Blocks laid out at another width are
    /// re-laid-out when next needed; their measured heights stay as
    /// estimates until then.
    pub fn set_width(&mut self, width: f32) {
        let width = width.max(1.0);
        if (width - self.width).abs() > 0.01 {
            self.width = width;
            self.invalidate_all();
            self.rebuild_grids();
            self.gap.unboxed = true;
        }
    }

    /// Drop every measured layout, keeping heights as estimates.
    pub fn invalidate_all(&mut self) {
        self.drop_layouts();
        for slot in &mut self.slots {
            slot.spoken = None;
        }
    }

    fn drop_layouts(&mut self) {
        self.tally.invalidations += 1;
        let stamp = self.tally.invalidations;
        for slot in &mut self.slots {
            slot.layout = None;
            slot.layout_generation = stamp;
        }
        self.places_dirty = true;
    }

    /// A counter that moves when, and only when, some block's layout is
    /// dropped, so that its
    /// [`block_layout_generation`](Self::block_layout_generation) changed:
    /// a change to a block, a structural change, a width, typography,
    /// theme or scale change. A sync that names no block (a comment's
    /// body edited, say) and a setting set to what it already was leave
    /// it alone. A caller that caches per-block results compares this
    /// first and only then walks the generations.
    pub fn invalidations(&self) -> u64 {
        self.tally.invalidations
    }

    /// A per-block counter that changes whenever that block's layout was
    /// dropped — an edit inside it, a structural change, a width or
    /// typography change. Laying the block out again does *not* change it:
    /// the counter tracks the block's *content and metrics*, so a caller
    /// caching geometry measured from the block knows exactly when that
    /// geometry can no longer be reused. Out-of-range indexes read as 0.
    pub fn block_layout_generation(&self, index: usize) -> u64 {
        self.slots
            .get(index)
            .map(|slot| slot.layout_generation)
            .unwrap_or(0)
    }

    /// Number of blocks known to the layout.
    pub fn block_count(&self) -> usize {
        self.slots.len()
    }

    /// Total number of block layouts performed so far.
    pub fn layouts_performed(&self) -> u64 {
        self.tally.layouts_performed
    }

    /// How many blocks [`DocumentLayout::sync`] has looked at to take in
    /// changes, over the layout's life: each block it read again, numbered
    /// again or checked for a changed object. It grows with what an edit
    /// changed and the list items after it whose numbers it moved, never
    /// with the length of the document, except when the layout starts over
    /// (a first sync, another document, records it can no longer read) or
    /// a change does not say which objects it touched.
    pub fn blocks_visited(&self) -> u64 {
        self.tally.blocks_visited
    }

    /// How many times a block's text was made for assistive technology
    /// without laying the block out ([`crate::adapter::front_end::a11y`], "Blocks that
    /// are not laid out"): once per block, and again only for a block whose
    /// text changed.
    pub fn spoken_blocks_built(&self) -> u64 {
        self.tally.spoken_built
    }

    /// How many rows the shaper has ended inside a run it was asked to
    /// keep whole, over every block laid out so far.
    ///
    /// One count is one inline atom's chip drawn in two pieces on two
    /// rows. It is a property of the shaper rather than of the document:
    /// a shaper that honors [`crate::adapter::front_end::shaper::ShapeRequest::no_break`]
    /// leaves this at zero forever, and a front end whose text stack
    /// cannot be told where not to break can watch it climb instead of
    /// discovering the defect in a screenshot.
    pub fn no_break_violations(&self) -> usize {
        self.tally.no_break_violations
    }

    /// Boundary tokens laid out as invisible stops over every block shaped
    /// so far: tokens a press crosses that got no room from their node's
    /// view and whose view draws no change while the caret is inside
    /// ([`crate::extension::inline`], "Invisible stops"). Zero is the contract
    /// kept. A debug build also says so on standard error, once per type
    /// and role.
    pub fn invisible_stops(&self) -> usize {
        self.tally.invisible_stops
    }

    /// A counter that changes whenever the document the layout tracks
    /// changed (every `sync` that took in change records, and every
    /// rebuild): an
    /// extension caching text-derived data (an index over the block texts,
    /// say) compares it instead of re-reading the document each frame.
    pub fn document_generation(&self) -> u64 {
        self.document_generation
    }

    /// How many batches of changes to the document have reached the
    /// layout: every [`DocumentLayout::sync`] that took in change records
    /// counts one. It is what a front end's change notification counts
    /// ([`crate::adapter::front_end::FrontEnd::take_document_changes`]).
    ///
    /// A front end syncs after every engine outcome it runs (a command, a
    /// keystroke, typed or pasted text, an undo, each step of an input
    /// method's composition), so each of those is one; and once a frame,
    /// so whatever else changed the document since the last sync (a host's
    /// edits through the engine or directly, a merge) is one more. Such a
    /// change not yet taken in when one of the view's own commands runs is
    /// taken in with it, and the two count as one. A
    /// selection that moved, focus, scrolling, a theme, typography or
    /// text-color change change nothing here: they are not the
    /// document's.
    pub fn document_changes(&self) -> u64 {
        self.document_changes
    }

    /// Number of blocks currently holding a measured layout.
    #[doc(hidden)]
    pub fn measured_count(&self) -> usize {
        self.slots.iter().filter(|s| s.layout.is_some()).count()
    }

    /// The measured layout of a block, if it has one.
    pub fn block_layout(&self, index: usize) -> Option<&Rc<BlockLayout>> {
        self.slots.get(index).and_then(|s| s.layout.as_ref())
    }

    /// Bring the slots in line with the document: take in every change
    /// recorded since the last sync, however
    /// it was made — through the engine, directly, by a merge — and
    /// whoever took the records since. Each record drops exactly the
    /// blocks it names and, when it added or removed blocks, shifts the
    /// ones after them, in the order the changes were made; only the
    /// blocks a record names are read from the document again. With
    /// nothing new this costs a comparison.
    ///
    /// The first sync, a different document, or one so far behind that its
    /// records are gone, lays every block out again from its estimate.
    ///
    /// Then what is hidden ([`DocumentLayout::set_hiding`]) is brought in
    /// line: asked again when the document or the application's answer
    /// changed, and only the blocks whose hidden text changed are laid
    /// out again.
    pub fn sync(&mut self, doc: &Document) {
        let changes = self.document_generation;
        self.sync_slots(doc);
        let every = self.parts.stale && !self.parts.later;
        let reached = if every {
            self.parts.asked.clear();
            self.parts.gone.clear();
            Vec::new()
        } else {
            self.parts_reached(doc)
        };
        if self.parts.stale {
            self.reask_parts(doc, &reached);
        } else {
            self.ask_block_parts(doc, reached);
        }
        self.apply_hiding(doc);
        if self.document_generation != changes && self.presenting() {
            self.follow_presentation(doc);
        }
        if std::mem::take(&mut self.gap.unboxed) {
            self.rebox_gaps(doc.schema());
        }
        if self.nodes_dirty {
            self.rebuild_nodes(doc, None);
        }
    }

    fn sync_slots(&mut self, doc: &Document) {
        self.resynced = Resynced::Nothing;
        self.parts.asked.clear();
        self.parts.gone.clear();
        let first = self.synced.is_none();
        let records = self.synced.and_then(|mark| doc.changes_since(mark));
        self.synced = Some(doc.change_mark());
        let Some(records) = records else {
            #[cfg(feature = "reflow")]
            let animated = !first && self.reflow_edit_begin();
            if !first {
                self.document_changes += 1;
            }
            self.document_generation += 1;
            self.rebuild(doc);
            #[cfg(feature = "reflow")]
            if animated {
                self.reflow_edit_end(Vec::new());
            }
            return;
        };
        let count = doc.block_count();
        if records.is_empty() {
            if self.slots.len() != count || self.slots.is_empty() {
                self.document_generation += 1;
                self.rebuild(doc);
            } else if self.grids_dirty && self.rebuild_tables(doc) {
                self.rebuild_grids();
            }
            return;
        }
        #[cfg(feature = "reflow")]
        let animated = self.reflow_edit_begin();
        self.document_changes += 1;
        self.document_generation += 1;
        let stamp = self.tally.invalidations + 1;
        let mut dropped = false;
        let from = records
            .iter()
            .filter(|change| change.structure_changed || !change.blocks.is_empty())
            .map(|change| change.blocks.start)
            .min()
            .unwrap_or(self.slots.len())
            .min(self.slots.len());
        let instance_names: Vec<String> = records
            .iter()
            .flat_map(|change| change.annotations.named())
            .map(InstanceId::stored_name)
            .collect();
        let mut objects: Option<BTreeSet<&str>> = Some(BTreeSet::new());
        let mut objects_changed = false;
        for change in records {
            if change.objects.is_empty() && change.annotations.is_empty() {
                continue;
            }
            objects_changed = true;
            match objects.as_mut() {
                Some(names) if !change.objects.is_unknown() && !change.annotations.is_unknown() => {
                    names.extend(change.objects.named().iter().map(String::as_str));
                }
                _ => objects = None,
            }
        }
        if let Some(names) = objects.as_mut() {
            names.extend(instance_names.iter().map(String::as_str));
        }
        if objects_changed && !self.node_cache.attrs.is_empty() {
            let named = match &objects {
                Some(names) => {
                    let mut named = false;
                    for name in names {
                        if self.node_cache.attrs.contains_key(*name) {
                            named = true;
                            if let Some(stale) = self.node_cache.stale_attrs.as_mut() {
                                stale.insert((*name).to_owned());
                            }
                        }
                    }
                    named
                }
                None => {
                    self.node_cache.stale_attrs = None;
                    true
                }
            };
            if named {
                self.nodes_dirty = true;
            }
        }
        if objects_changed && self.parts_read_any(objects.as_ref()) {
            self.parts.later |= !self.parts.stale;
            self.parts.stale = true;
        }
        let mut work: Vec<Renumber> = Vec::new();
        if records.iter().any(|change| change.structure_changed) {
            let mut tail: Vec<Option<(usize, Slot)>> = self
                .slots
                .split_off(from)
                .into_iter()
                .enumerate()
                .map(|(i, slot)| Some((from + i, slot)))
                .collect();
            for change in records {
                let old = from + tail.len();
                if change.structure_changed {
                    let new = change.block_count;
                    let start = change.blocks.start.clamp(from, old);
                    let end = change.blocks.end.min(new).max(start);
                    let old_end = old.saturating_sub(new - end).max(start);
                    let keep_gone = !self.registry.block_parts.is_empty();
                    let gone = &mut self.parts.gone;
                    let delta = (end - start) as isize - (old_end - start) as isize;
                    for (at, _) in gone.iter_mut() {
                        if *at >= old_end {
                            *at = at.wrapping_add_signed(delta);
                        } else if *at > start {
                            *at = start;
                        }
                    }
                    let removed =
                        tail.splice(start - from..old_end - from, (start..end).map(|_| None));
                    if keep_gone {
                        gone.extend(removed.enumerate().filter_map(|(j, entry)| {
                            let (_, slot) = entry?;
                            let at = if end > start {
                                (start + j).min(end - 1)
                            } else {
                                start.saturating_sub(1)
                            };
                            Some((at, slot.block))
                        }));
                    }
                    self.resynced = self.resynced.spliced(start, old_end, end);
                    self.grids_dirty = true;
                } else {
                    let end = change.blocks.end.min(old).max(from);
                    let start = change.blocks.start.clamp(from, end);
                    for (_, slot) in tail[start - from..end - from].iter_mut().flatten() {
                        slot.reread(stamp);
                    }
                }
            }
            if from + tail.len() != count {
                self.rebuild(doc);
                #[cfg(feature = "reflow")]
                if animated {
                    self.reflow_edit_end(Vec::new());
                }
                return;
            }
            self.forget_object_users_from(from);
            let mut follows = Some(from);
            for (i, entry) in tail.into_iter().enumerate() {
                let index = from + i;
                let (slot, carried) = match entry {
                    Some((old, slot)) => {
                        let carried = follows == Some(old);
                        follows = Some(old + 1);
                        (slot, carried)
                    }
                    None => {
                        follows = None;
                        (self.fresh_slot(doc, index, stamp), true)
                    }
                };
                if slot.reread || !carried {
                    match work.last_mut() {
                        Some(run) if run.end == index && carried => run.end = index + 1,
                        _ => work.push(Renumber {
                            at: index,
                            end: index + 1,
                            carried,
                        }),
                    }
                }
                self.slots.push(slot);
                self.note_object_users(index);
            }
            self.starts
                .rebuild(self.slots.iter().map(|slot| 1 + slot.chars));
            self.places_dirty = true;
            self.nodes_dirty = true;
            dropped = true;
        } else {
            for change in records {
                let end = change.blocks.end.min(self.slots.len());
                let start = change.blocks.start.min(end);
                for slot in &mut self.slots[start..end] {
                    slot.reread(stamp);
                    dropped = true;
                }
                if start < end {
                    work.push(Renumber {
                        at: start,
                        end,
                        carried: true,
                    });
                }
            }
            work.sort_by_key(|run| run.at);
            work.dedup_by(|next, run| {
                let overlaps = next.at <= run.end;
                if overlaps {
                    run.end = run.end.max(next.end);
                }
                overlaps
            });
        }
        if objects_changed {
            dropped |= self.drop_object_users(objects.as_ref(), stamp);
        }
        #[cfg(feature = "reflow")]
        if animated {
            let rewritten = work
                .iter()
                .flat_map(|run| run.at..run.end)
                .filter(|&index| self.slots[index].reread)
                .map(|index| self.slots[index].key)
                .collect();
            self.reflow_edit_end(rewritten);
        }
        dropped |= self.refresh(doc, &work, stamp);
        dropped |= self.refresh_empty_hint(doc, stamp);
        if dropped {
            self.tally.invalidations = self.tally.invalidations.max(stamp);
        }
    }

    fn drop_object_users(&mut self, names: Option<&BTreeSet<&str>>, stamp: u64) -> bool {
        let named =
            |id: &InstanceId| names.is_none_or(|names| names.contains(id.stored_name().as_str()));
        let users: Vec<usize> = match names {
            Some(names) => names
                .iter()
                .filter_map(|name| self.object_users.get_mut(*name).map(std::mem::take))
                .flatten()
                .collect::<BTreeSet<usize>>()
                .into_iter()
                .collect(),
            None => {
                self.object_users.clear();
                (0..self.slots.len()).collect()
            }
        };
        let mut dropped = false;
        for index in users {
            let Some(slot) = self.slots.get_mut(index) else {
                continue;
            };
            self.tally.blocks_visited += 1;
            let shows_changed_atom = slot.layout.as_ref().is_some_and(|layout| {
                layout.atoms.iter().any(|atom| named(&atom.id))
                    || layout.tokens.iter().any(|token| named(&token.id))
            });
            if shows_changed_atom {
                slot.layout = None;
                slot.layout_generation = stamp;
                dropped = true;
            }
            if slot.spoken.as_ref().is_some_and(|spoken| {
                spoken.atoms.iter().any(|atom| named(&atom.id))
                    || spoken.tokens.iter().any(|token| named(&token.id))
            }) {
                slot.spoken = None;
            }
            if names.is_some() {
                self.note_object_users(index);
            }
        }
        for name in names.into_iter().flatten() {
            if self.object_users.get(*name).is_some_and(BTreeSet::is_empty) {
                self.object_users.remove(*name);
            }
        }
        dropped
    }

    fn note_object_users(&mut self, index: usize) {
        let slot = &self.slots[index];
        let shown = slot
            .layout
            .iter()
            .flat_map(|layout| {
                let atoms = layout.atoms.iter().map(|atom| &atom.id);
                atoms.chain(layout.tokens.iter().map(|token| &token.id))
            })
            .chain(slot.spoken.iter().flat_map(|spoken| {
                let atoms = spoken.atoms.iter().map(|atom| &atom.id);
                atoms.chain(spoken.tokens.iter().map(|token| &token.id))
            }));
        for id in shown {
            self.object_users
                .entry(id.stored_name())
                .or_default()
                .insert(index);
        }
    }

    fn forget_object_users_from(&mut self, from: usize) {
        for users in self.object_users.values_mut() {
            users.split_off(&from);
        }
        self.object_users.retain(|_, users| !users.is_empty());
    }

    fn rebuild(&mut self, doc: &Document) {
        self.resynced = Resynced::Everything;
        self.hide.stale = true;
        self.tally.invalidations += 1;
        self.grids_dirty = true;
        self.places_dirty = true;
        self.nodes_dirty = true;
        self.node_cache.stale_attrs = None;
        self.object_users.clear();
        let stamp = self.tally.invalidations;
        self.hide.continues = false;
        self.slots = (0..doc.block_count())
            .map(|i| self.fresh_slot(doc, i, stamp))
            .collect();
        self.starts
            .rebuild(self.slots.iter().map(|slot| 1 + slot.chars));
        let every = Renumber {
            at: 0,
            end: self.slots.len(),
            carried: true,
        };
        self.refresh(doc, &[every], stamp);
    }

    fn fresh_slot(&mut self, doc: &Document, index: usize, layout_generation: u64) -> Slot {
        self.hide.stale = true;
        let info = doc.block(index).expect("block exists");
        let chars = info.range.len().saturating_sub(1);
        self.hide.continues |= continues(&info.block);
        self.next_key += 1;
        let parts = ask_parts(&self.registry.block_parts, doc, index, &info.block, chars);
        let height = self.estimate(
            doc.schema(),
            &info.block,
            Some(self.next_key),
            (chars, &parts),
            self.width,
        );
        Slot {
            key: self.next_key,
            chars,
            block: info.block,
            number: 0,
            opens: false,
            height,
            layout: None,
            layout_generation,
            place: Place {
                x: 0.0,
                y: 0.0,
                width: self.width,
            },
            cell: None,
            style: None,
            reread: true,
            fresh: true,
            hiding: BlockHiding::default(),
            spoken: None,
            drawn: Vec::new(),
            shown: Vec::new(),
            preview: None,
            pad: (0.0, 0.0),
            collapsed: false,
            fade: 1.0,
            colored: None,
            parts,
            parts_left: false,
            #[cfg(feature = "reflow")]
            letters: None,
        }
    }

    fn refresh(&mut self, doc: &Document, work: &[Renumber], stamp: u64) -> bool {
        let mut dropped = false;
        let schema = doc.schema();
        let n = self.slots.len();
        let mut retyped: Vec<usize> = Vec::new();
        let mut changed: Vec<u64> = Vec::new();
        let mut resynced = self.resynced;
        let mut work = work.iter().copied().peekable();
        let mut counters = crate::model::list::ListCounters::default();
        let mut unsettled = counted::Unsettled::default();
        let mut opening = true;
        let mut index = 0;
        let mut must_end = 0;
        let mut same = true;
        let mut walking = false;
        loop {
            while walking && work.peek().is_some_and(|run| run.at <= index) {
                let run = work.next().expect("peeked");
                must_end = must_end.max(run.end);
                if !(run.at < index || run.carried) {
                    same = false;
                    unsettled = counted::Unsettled::EVERY;
                }
            }
            if !(walking && index < n && (index < must_end || !same)) {
                let Some(run) = work.next() else {
                    break;
                };
                walking = run.at < n;
                if walking {
                    index = run.at;
                    must_end = run.end;
                    same = run.carried;
                    unsettled = if run.carried {
                        counted::Unsettled::default()
                    } else {
                        counted::Unsettled::EVERY
                    };
                    counters = self.counters_before(schema, index);
                    opening = self.opening_at(schema, index);
                }
                continue;
            }
            self.tally.blocks_visited += 1;
            let slot = &mut self.slots[index];
            let reread = std::mem::take(&mut slot.reread);
            let was_fresh = std::mem::take(&mut slot.fresh);
            let mut unchanged = !was_fresh;
            let mut was_numbered = None;
            if reread {
                let info = doc.block(index).expect("block exists");
                debug_assert_eq!(
                    info.range.start,
                    self.starts.start(index),
                    "block {index}'s position"
                );
                let chars = info.range.len().saturating_sub(1);
                if slot.chars != chars {
                    retyped.push(index);
                    self.starts.resize(index, 1 + slot.chars, 1 + chars);
                }
                if slot.block != info.block || slot.chars != chars {
                    slot.layout = None;
                    slot.layout_generation = stamp;
                    dropped = true;
                }
                let set = slot.block != info.block;
                if set {
                    self.hide.continues |= continues(&info.block);
                    was_numbered = numbered_depth(schema, &slot.block);
                    if !self.registry.block_parts.is_empty() && !was_fresh {
                        self.parts.gone.push((index, slot.block.clone()));
                    }
                    changed.push(slot.key);
                    resynced = resynced.reread(index);
                    unchanged = false;
                }
                if slot.block != info.block
                    && (slot.cell.is_some()
                        || info.block.parents.iter().any(|p| p == builtin::TABLE))
                {
                    self.grids_dirty = true;
                }
                slot.chars = chars;
                slot.block = info.block;
                if was_fresh {
                    if !self.registry.block_parts.is_empty() {
                        self.parts.asked.push((index, BlockChange::New));
                    }
                    slot.parts_left = false;
                } else if !self.registry.block_parts.is_empty() || !slot.parts.is_empty() {
                    let parts =
                        ask_parts(&self.registry.block_parts, doc, index, &slot.block, chars);
                    if !self.registry.block_parts.is_empty() {
                        let change = if set {
                            BlockChange::Set
                        } else {
                            BlockChange::Text
                        };
                        self.parts.asked.push((index, change));
                    }
                    slot.parts_left = false;
                    if parts != slot.parts {
                        slot.parts = parts;
                        if retyped.last() != Some(&index) {
                            retyped.push(index);
                        }
                    }
                }
            }
            let list = list_style(schema, &self.slots[index].block)
                .map(|style| (style, schema.list_depth(&self.slots[index].block)));
            let number = match list {
                Some((style, depth)) => {
                    let item = crate::model::list::CountedItem {
                        style,
                        depth,
                        numbering: ListNumbering::of(&self.slots[index].block),
                    };
                    counters.count(item, || self.last_numbered_before(schema, index, depth))
                }
                None => {
                    counters.clear();
                    0
                }
            };
            let shows_count = self
                .typography
                .shows_count(schema, &self.slots[index].block);
            let slot = &mut self.slots[index];
            let renumbered = slot.number != number;
            if renumbered {
                slot.number = number;
                if shows_count {
                    slot.layout = None;
                    slot.layout_generation = stamp;
                    dropped = true;
                }
            }
            let reopened = slot.opens != opening;
            if reopened {
                slot.opens = opening;
                if self.typography.first_line_indent > 0.0 && !self.typography.indent_openings {
                    slot.layout = None;
                    slot.layout_generation = stamp;
                    dropped = true;
                }
            }
            opening = opening_after(schema, &slot.block, opening);
            if let Some(depth) = was_numbered {
                unsettled.add(depth);
            }
            if let Some((ListStyle::Number, depth)) = list {
                if unchanged && !renumbered {
                    unsettled.settle(depth);
                } else {
                    unsettled.add(depth);
                }
            }
            let outermost = list.is_some_and(|(_, depth)| depth == 0);
            same = unchanged
                && !reopened
                && (same || counters.is_empty() || (outermost && !renumbered))
                && (unsettled.is_settled() || !self.hide.continues);
            index += 1;
        }
        self.resynced = resynced;
        if !changed.is_empty() {
            for key in changed {
                self.node_cache.insets.remove(&InsetsKey::Block(key));
            }
            self.nodes_dirty = true;
        }
        for index in retyped {
            let height = self.slot_estimate(schema, index);
            self.slots[index].height = height;
            self.places_dirty = true;
        }
        if self.rebuild_tables(doc) {
            self.rebuild_grids();
        }
        dropped
    }

    fn opening_at(&self, schema: &Schema, index: usize) -> bool {
        match index
            .checked_sub(1)
            .and_then(|before| self.slots.get(before))
        {
            Some(before) => opening_after(schema, &before.block, before.opens),
            None => true,
        }
    }

    fn counters_before(&self, schema: &Schema, index: usize) -> crate::model::list::ListCounters {
        let mut counters = crate::model::list::ListCounters::default();
        let mut shallowest = usize::MAX;
        for slot in self.slots[..index].iter().rev() {
            let Some(style) = list_style(schema, &slot.block) else {
                break;
            };
            let depth = schema.list_depth(&slot.block);
            if depth < shallowest {
                counters.reopen(style, depth, slot.number);
                shallowest = depth;
                if depth == 0 {
                    break;
                }
            }
        }
        counters
    }

    pub(crate) fn marker_text(&self, schema: &Schema, block: usize) -> Option<String> {
        let slot = self.slots.get(block)?;
        if let Some(layout) = &slot.layout {
            return layout.marker.as_ref().map(|marker| marker.text.clone());
        }
        self.style_of(schema, &slot.block, Some(slot.key))
            .marker
            .map(|marker| marker.text(slot.number))
    }

    fn last_numbered_before(&self, schema: &Schema, index: usize, depth: usize) -> Option<u32> {
        self.slots[..index]
            .iter()
            .rev()
            .find(|slot| numbered_depth(schema, &slot.block) == Some(depth))
            .map(|slot| slot.number)
    }

    fn slot_estimate(&self, schema: &Schema, index: usize) -> f32 {
        let slot = &self.slots[index];
        if slot.hiding.whole {
            return hidden_height(&slot.hiding);
        }
        self.estimate(
            schema,
            &slot.block,
            Some(slot.key),
            (slot.chars, &slot.parts),
            slot.place.width,
        )
    }

    fn estimate(
        &self,
        schema: &Schema,
        block: &Block,
        key: Option<u64>,
        (chars, parts): (usize, &[Part]),
        width: f32,
    ) -> f32 {
        let style = self.style_of(schema, block, key);
        let parts = if self.registry.block_renderers.contains_key(&block.type_name) {
            &[]
        } else {
            parts
        };
        estimated_height(
            &style,
            (chars, parts),
            width,
            self.avg_char_width,
            self.typography.body_size,
        )
    }

    /// Set the parts blocks are drawn as with `parts`, registered under
    /// `name` ([`BlockParts`]): replaces what was registered under the
    /// name, in its place, or goes after everything already registered.
    /// Where two answer a part at one offset, the earlier registration's
    /// is kept. Every block is asked again at the next
    /// [`Self::sync`]; a block whose parts changed is estimated and laid
    /// out again. Answers what it replaced.
    pub fn set_block_parts(
        &mut self,
        name: impl Into<String>,
        parts: Rc<dyn BlockParts>,
    ) -> Option<Rc<dyn BlockParts>> {
        let name = name.into();
        let previous = match self
            .registry
            .block_parts
            .iter_mut()
            .find(|(n, _)| *n == name)
        {
            Some((_, slot)) => Some(std::mem::replace(slot, parts)),
            None => {
                self.registry.block_parts.push((name, parts));
                None
            }
        };
        self.parts.stale = true;
        self.parts.later = false;
        previous
    }

    /// Stop drawing blocks as the parts registered under `name` give.
    pub fn remove_block_parts(&mut self, name: &str) -> Option<Rc<dyn BlockParts>> {
        let at = self
            .registry
            .block_parts
            .iter()
            .position(|(n, _)| n == name)?;
        let (_, previous) = self.registry.block_parts.remove(at);
        self.parts.stale = true;
        self.parts.later = false;
        Some(previous)
    }

    fn parts_read_any(&self, names: Option<&BTreeSet<&str>>) -> bool {
        self.registry.block_parts.iter().any(|(_, parts)| {
            let read = parts.objects();
            !read.is_empty()
                && names.is_none_or(|names| read.iter().any(|name| names.contains(name.as_str())))
        })
    }

    fn parts_reached(&mut self, doc: &Document) -> Vec<usize> {
        let mut asked = std::mem::take(&mut self.parts.asked);
        let gone = std::mem::take(&mut self.parts.gone);
        let count = self.slots.len();
        if (asked.is_empty() && gone.is_empty()) || asked.len() >= count {
            return Vec::new();
        }
        asked.sort_unstable_by_key(|&(index, _)| index);
        let mut reached = Vec::new();
        let mut reach_of = |index: usize, block: &Block, change: BlockChange| {
            let block = PartsBlock {
                index,
                block,
                document: doc,
            };
            for (_, provider) in &self.registry.block_parts {
                let reach = provider.reach_after(&block, change);
                reached.extend(reach.start.min(count)..reach.end.min(count));
            }
        };
        for &(index, change) in &asked {
            reach_of(index, &self.slots[index].block, change);
        }
        for (index, block) in &gone {
            reach_of(
                (*index).min(count.saturating_sub(1)),
                block,
                BlockChange::Gone,
            );
        }
        reached.sort_unstable();
        reached.dedup();
        reached.retain(|index| {
            asked
                .binary_search_by_key(index, |&(asked, _)| asked)
                .is_err()
        });
        reached
    }

    fn reask_parts(&mut self, doc: &Document, reached: &[usize]) {
        self.parts.stale = false;
        let later = std::mem::take(&mut self.parts.later);
        let first = self.in_view.clone().filter(|_| later);
        let blocks: Vec<usize> = match first {
            Some(first) => {
                for (index, slot) in self.slots.iter_mut().enumerate() {
                    slot.parts_left |= !first.contains(&index);
                }
                let reached = reached
                    .iter()
                    .copied()
                    .filter(|index| !first.contains(index));
                first
                    .clone()
                    .filter(|&index| index < self.slots.len())
                    .chain(reached)
                    .collect()
            }
            None => (0..self.slots.len()).collect(),
        };
        self.ask_block_parts(doc, blocks);
    }

    fn ask_block_parts(&mut self, doc: &Document, blocks: impl IntoIterator<Item = usize>) {
        let schema = doc.schema();
        let stamp = self.tally.invalidations + 1;
        let mut changed = false;
        for index in blocks {
            let slot = &self.slots[index];
            let parts = ask_parts(
                &self.registry.block_parts,
                doc,
                index,
                &slot.block,
                slot.chars,
            );
            self.slots[index].parts_left = false;
            if parts == self.slots[index].parts {
                continue;
            }
            let slot = &mut self.slots[index];
            slot.parts = parts;
            slot.layout = None;
            slot.layout_generation = stamp;
            self.slots[index].height = self.slot_estimate(schema, index);
            changed = true;
        }
        if changed {
            self.tally.invalidations = stamp;
            self.places_dirty = true;
        }
    }

    fn is_left(&self, index: usize) -> bool {
        self.slots.get(index).is_some_and(|slot| slot.parts_left)
            || self.hide.hidden.left().binary_search(&index).is_ok()
            || self.hide.drawn.left().binary_search(&index).is_ok()
    }

    fn left_blocks(&self) -> Vec<usize> {
        let mut left: Vec<usize> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.parts_left)
            .map(|(index, _)| index)
            .chain(self.hide.hidden.left().iter().copied())
            .chain(self.hide.drawn.left().iter().copied())
            .filter(|&index| index < self.slots.len())
            .collect();
        left.sort_unstable();
        left.dedup();
        left
    }

    /// Whether some block's answer is still its last one: a change asked
    /// every block again, and the layout has asked the blocks it laid out
    /// but not yet these. [`Self::ask_more`] asks them.
    pub fn has_blocks_to_ask(&self) -> bool {
        self.slots.iter().any(|slot| slot.parts_left)
            || !self.hide.hidden.left().is_empty()
            || !self.hide.drawn.left().is_empty()
    }

    /// Ask up to `count` of the blocks still to be asked
    /// ([`Self::has_blocks_to_ask`]), the nearest to the blocks last laid
    /// out first: what a front end does in the frames after a change that
    /// asked every block again. Answers whether any are still to be asked.
    pub fn ask_more(&mut self, doc: &Document, count: usize) -> bool {
        let left = self.left_blocks();
        if left.is_empty() {
            return false;
        }
        let view = self.in_view.clone().unwrap_or(0..0);
        let distance = |index: usize| {
            if index < view.start {
                view.start - index
            } else {
                index.saturating_sub(view.end) + 1
            }
        };
        let mut nearest = left;
        nearest.sort_by_key(|&index| (distance(index), index));
        nearest.truncate(count);
        nearest.sort_unstable();
        self.ask_now(doc, &nearest);
        self.has_blocks_to_ask()
    }

    fn ask_now(&mut self, doc: &Document, blocks: &[usize]) {
        if blocks.is_empty() {
            return;
        }
        let parts: Vec<usize> = blocks
            .iter()
            .copied()
            .filter(|&index| self.slots.get(index).is_some_and(|slot| slot.parts_left))
            .collect();
        self.ask_block_parts(doc, parts);
        let mut first: Vec<Range<usize>> = self.in_view.iter().cloned().collect();
        let mut run: Option<Range<usize>> = None;
        for &index in blocks {
            match run.as_mut() {
                Some(range) if range.end == index => range.end = index + 1,
                _ => {
                    first.extend(run.take());
                    run = Some(index..index + 1);
                }
            }
        }
        first.extend(run);
        self.apply_hiding_for(doc, Some(&first));
    }

    pub(crate) fn ask_every_block_left(&mut self, doc: &Document) {
        let left = self.left_blocks();
        self.ask_now(doc, &left);
    }

    pub(crate) fn ask_in_band(&mut self, doc: &Document, band: Range<f32>) -> bool {
        let blocks = self.blocks_in_band(band.start, band.end);
        self.ask_left_in(doc, blocks)
    }

    fn ask_left_in(&mut self, doc: &Document, blocks: Range<usize>) -> bool {
        let left: Vec<usize> = blocks.filter(|&index| self.is_left(index)).collect();
        self.ask_now(doc, &left);
        !left.is_empty()
    }

    /// The style the layout sets a block in: the typography's for its
    /// type and the list items it is in
    /// ([`Typography::block_style`]), set in by the left and right insets
    /// of the containers around it that have a node view (a quotation's
    /// is its bar's room, [`QuoteView`]). Inside a table cell only the
    /// containers inside the cell count; the ones around the table set
    /// the table in instead.
    ///
    /// For a block of the document this is also set in by a view
    /// registered for the block's own type, which this cannot know of a
    /// block it is handed: [`BlockLayout::style`] is the style a block was
    /// laid out in.
    pub fn block_style(&self, schema: &Schema, block: &Block) -> BlockStyle {
        self.style_of(schema, block, None)
    }

    fn language_of<'a>(&'a self, block: &'a Block) -> &'a str {
        block
            .str_attr(builtin::LANG)
            .filter(|tag| !tag.is_empty())
            .unwrap_or(&self.typography.language)
    }

    fn setting_of<'a>(
        &self,
        block: &Block,
        style: &BlockStyle,
        stops: &'a [crate::model::TabStop],
    ) -> aligned::Setting<'a> {
        let tabbing = tabbed::Tabbing {
            size: self.typography.tab_size,
            stops,
        };
        let wrapping = wrapped::Wrapping::of(style.wrap, &self.typography);
        let hyphenating = hyphenated::Hyphenating::of(style.hyphenation, self.language_of(block));
        let alignment = crate::model::Alignment::of(block);
        if alignment == crate::model::Alignment::Start || style.mono {
            return aligned::Setting {
                wrapping,
                hyphenating,
                tabbing,
                hanging: style.hanging_punctuation,
                ..aligned::Setting::START
            };
        }
        let limit = self.typography.justify_stretch_limit;
        aligned::Setting {
            alignment,
            widest_stretch: if limit.is_nan() {
                0.0
            } else {
                limit.max(0.0) * style.font_size
            },
            wrapping,
            hyphenating,
            rtl: false,
            reorders: false,
            tabbing,
            hanging: style.hanging_punctuation,
        }
    }

    fn style_of(&self, schema: &Schema, block: &Block, key: Option<u64>) -> BlockStyle {
        self.style_and_list_room(schema, block, key).0
    }

    fn style_and_list_room(
        &self,
        schema: &Schema,
        block: &Block,
        key: Option<u64>,
    ) -> (BlockStyle, f32) {
        let mut style = self.typography.block_style(schema, block);
        let table = block
            .parents
            .iter()
            .rposition(|p| p == builtin::TABLE)
            .map_or(0, |t| t + 1);
        let own = key
            .filter(|_| self.may_have_block_views)
            .and_then(|key| Some((key, self.block_view(schema, &block.type_name)?)));
        let own_hosts = own.is_some_and(|(_, view)| !node::is_quote(view.as_ref()));
        let boxed = if own_hosts {
            block.parents.len()
        } else {
            self.host_level(schema, &block.parents, table)
                .map_or(table, |level| level + 1)
        };
        let boxed_lists = block.parents[table.min(boxed)..boxed]
            .iter()
            .filter(|entry| is_list_entry(schema, entry))
            .count();
        if boxed_lists > 0 {
            style.indent -= self.typography.list_indent * boxed_lists as f32;
        }
        let list_room = if style.mono { 0.0 } else { style.indent };
        for (level, entry) in block.parents.iter().enumerate().skip(boxed.max(table)) {
            let Some((_, view)) = self.container_view(schema, entry) else {
                continue;
            };
            let insets = self.cached_insets(&self.container_key(entry, level));
            style.indent += insets.left;
            style.inset_right += insets.right;
            if node::is_quote(view.as_ref()) {
                style.quote = true;
            }
        }
        if let Some((key, _)) = own.filter(|_| !own_hosts) {
            let insets = self.cached_insets(&InsetsKey::Block(key));
            style.indent += insets.left;
            style.inset_right += insets.right;
        }
        style.hanging_indent = self.hang_of(schema, block, table, own.map(|(key, _)| key));
        if style.hanging_indent > 0.0 {
            style.first_line_indent = 0.0;
        }
        (style, list_room)
    }

    fn hang_of(&self, schema: &Schema, block: &Block, table: usize, own: Option<u64>) -> f32 {
        let mut hang = crate::model::HangingIndent::of(block).pixels();
        for (level, entry) in block.parents.iter().enumerate().skip(table) {
            if self.container_view(schema, entry).is_some() {
                hang += self
                    .cached_insets(&self.container_key(entry, level))
                    .hanging;
            }
        }
        if let Some(key) = own {
            hang += self.cached_insets(&InsetsKey::Block(key)).hanging;
        }
        hang
    }

    fn host_level(&self, schema: &Schema, chain: &[String], from: usize) -> Option<usize> {
        if !self.may_have_block_views {
            return None;
        }
        chain
            .iter()
            .enumerate()
            .skip(from)
            .rev()
            .find(|(_, entry)| {
                self.container_view(schema, entry)
                    .is_some_and(|(_, view)| !node::is_quote(view.as_ref()))
            })
            .map(|(level, _)| level)
    }

    fn host_padding(&self, schema: &Schema, block: &Block, key: Option<u64>) -> (f32, f32) {
        self.host_padding_parts(schema, &block.type_name, &block.parents, key)
    }

    fn host_padding_parts(
        &self,
        schema: &Schema,
        type_name: &str,
        parents: &[String],
        key: Option<u64>,
    ) -> (f32, f32) {
        let table = parents
            .iter()
            .rposition(|p| p == builtin::TABLE)
            .map_or(0, |t| t + 1);
        let own = key
            .filter(|_| self.may_have_block_views)
            .filter(|_| {
                self.block_view(schema, type_name)
                    .is_some_and(|view| !node::is_quote(view.as_ref()))
            })
            .map(|key| self.cached_insets(&InsetsKey::Block(key)));
        let boxed = match own {
            Some(_) => parents.len(),
            None => match self.host_level(schema, parents, table) {
                Some(level) => level + 1,
                None => return (0.0, 0.0),
            },
        };
        let (mut left, mut right) = (0.0, 0.0);
        for (level, entry) in parents.iter().enumerate().take(boxed).skip(table) {
            if is_list_entry(schema, entry) {
                left += self.typography.list_indent;
            } else if self.container_view(schema, entry).is_some() {
                let insets = self.cached_insets(&self.container_key(entry, level));
                left += insets.left;
                right += insets.right;
            }
        }
        if let Some(own) = own {
            left += own.left;
            right += own.right;
        }
        (left, right)
    }

    fn repad(&mut self, schema: &Schema) {
        let any = self.may_have_block_views
            && self
                .registry
                .node_views
                .values()
                .any(|view| !node::is_quote(view.as_ref()));
        if !any && !self.padded {
            return;
        }
        let mut padded = false;
        for index in 0..self.slots.len() {
            let pad = if any {
                let slot = &self.slots[index];
                self.host_padding(schema, &slot.block, Some(slot.key))
            } else {
                (0.0, 0.0)
            };
            padded |= pad != (0.0, 0.0);
            self.slots[index].pad = pad;
        }
        self.padded = padded;
        for index in self.rebox() {
            let slot = &self.slots[index];
            if slot.cell.is_none() && slot.layout.is_none() && !slot.hiding.whole {
                self.slots[index].height = self.slot_estimate(schema, index);
            }
        }
    }

    fn table_inset(&self, schema: &Schema, block: &Block) -> (f32, f32) {
        let mut left = self.typography.table_indent(schema, block);
        let mut right = 0.0;
        let Some(table) = block.parents.iter().rposition(|p| p == builtin::TABLE) else {
            return (left, right);
        };
        for (level, entry) in block.parents[..table].iter().enumerate() {
            if self.container_view(schema, entry).is_some() {
                let insets = self.cached_insets(&self.container_key(entry, level));
                left += insets.left;
                right += insets.right;
            }
        }
        (left, right)
    }

    fn container_key(&self, entry: &str, level: usize) -> InsetsKey {
        InsetsKey::Container(
            entry.to_owned(),
            level,
            self.node_cache.attrs.get(entry).cloned().map(SameAttrs),
        )
    }

    fn cached_insets(&self, key: &InsetsKey) -> Insets {
        self.node_cache
            .insets
            .get(key)
            .map_or(Insets::ZERO, |kept| kept.insets)
    }

    fn container_view<'e>(
        &self,
        schema: &Schema,
        entry: &'e str,
    ) -> Option<(&'e str, &Rc<dyn NodeView>)> {
        let is_container = |name: &str| {
            schema
                .block(name)
                .is_some_and(|spec| spec.content == BlockContent::Container)
        };
        let name = if is_container(entry) {
            entry
        } else {
            let (name, id) = entry.split_once(':')?;
            if id.is_empty() || !is_container(name) {
                return None;
            }
            name
        };
        Some((name, self.registry.node_views.get(name)?))
    }

    fn block_view(&self, schema: &Schema, type_name: &str) -> Option<&Rc<dyn NodeView>> {
        let view = self.registry.node_views.get(type_name)?;
        let container = schema
            .block(type_name)
            .is_some_and(|spec| spec.content == BlockContent::Container);
        (!container).then_some(view)
    }

    fn rebuild_nodes(&mut self, doc: &Document, shaper: Option<&dyn Shaper>) {
        let schema = doc.schema();
        let kept_attrs = std::mem::take(&mut self.node_cache.attrs);
        let stale = self.node_cache.stale_attrs.replace(BTreeSet::new());
        self.nodes_dirty = false;
        self.nodes_unmeasured = false;
        self.places_dirty = true;
        self.nodes.clear();
        self.edges.opens.clear();
        self.edges.closes.clear();
        self.edges.vopens.clear();
        self.edges.vcloses.clear();
        if self.registry.node_views.is_empty() || self.slots.is_empty() {
            self.node_cache.attrs.clear();
            self.repad(schema);
            return;
        }
        let mut attrs_of: HashMap<String, Rc<Attrs>> = HashMap::new();
        let quote_only = self.registry.node_views.len() == 1
            && self
                .registry
                .node_views
                .values()
                .all(|view| node::is_quote(view.as_ref()));
        let mut nodes: Vec<NodeSlot> = Vec::new();
        let mut open: Vec<Option<usize>> = Vec::new();
        let mut previous_chain: &[String] = &[];
        let mut previous_cell: Option<CellSlot> = None;
        let has_block_views = self.may_have_block_views
            && self
                .registry
                .node_views
                .keys()
                .any(|name| self.block_view(schema, name).is_some());
        for index in 0..self.slots.len() {
            let slot = &self.slots[index];
            let chain = slot.block.parents.as_slice();
            if quote_only && chain.is_empty() && previous_chain.is_empty() {
                continue;
            }
            let mut same = chain
                .iter()
                .zip(previous_chain)
                .take_while(|(a, b)| a == b)
                .count();
            let first_table = chain.iter().position(|p| p == builtin::TABLE);
            let last_table = chain.iter().rposition(|p| p == builtin::TABLE);
            if slot.cell != previous_cell
                && let Some(table) = last_table
            {
                same = same.min(table + 1);
            }
            for node in open.iter_mut().skip(same) {
                if let Some(n) = node.take() {
                    nodes[n].blocks.end = index;
                }
            }
            open.resize(chain.len(), None);
            for (level, entry) in chain.iter().enumerate().skip(same) {
                if let (Some(first), Some(last)) = (first_table, last_table)
                    && level > first
                    && level < last
                {
                    continue;
                }
                let Some((name, view)) = self.container_view(schema, entry) else {
                    continue;
                };
                let in_cell = last_table.is_some_and(|t| level > t) && slot.cell.is_some();
                let attrs = schema.container_instance(entry).map(|_| {
                    attrs_of
                        .entry(entry.clone())
                        .or_insert_with(|| {
                            let read = stale.as_ref().is_none_or(|stale| stale.contains(entry));
                            let kept = kept_attrs.get(entry);
                            match kept {
                                Some(attrs) if !read => attrs.clone(),
                                _ => {
                                    let id = crate::model::ContainerId::parse(entry)
                                        .expect("an instance's entry names it");
                                    let attrs = doc.container_attrs(&id);
                                    match kept {
                                        Some(kept) if **kept == attrs => kept.clone(),
                                        _ => Rc::new(attrs),
                                    }
                                }
                            }
                        })
                        .clone()
                });
                open[level] = Some(nodes.len());
                nodes.push(NodeSlot {
                    view: view.clone(),
                    type_name: name.to_owned(),
                    entry: Some(entry.clone()),
                    attrs,
                    level,
                    blocks: index..index + 1,
                    shown: None,
                    own: None,
                    fade: 1.0,
                    cell: if in_cell { slot.cell } else { None },
                    dx: 0.0,
                    dwidth: 0.0,
                    insets: Insets::ZERO,
                    key: slot.key.wrapping_mul(64).wrapping_add(level as u64),
                    top: 0.0,
                    bottom: 0.0,
                });
            }
            if has_block_views && let Some(view) = self.block_view(schema, &slot.block.type_name) {
                let in_cell = last_table.is_some() && slot.cell.is_some();
                nodes.push(NodeSlot {
                    view: view.clone(),
                    type_name: slot.block.type_name.clone(),
                    entry: None,
                    attrs: None,
                    level: chain.len(),
                    blocks: index..index + 1,
                    shown: None,
                    own: None,
                    fade: 1.0,
                    cell: if in_cell { slot.cell } else { None },
                    dx: 0.0,
                    dwidth: 0.0,
                    insets: Insets::ZERO,
                    key: slot.key.wrapping_mul(64).wrapping_add(63),
                    top: 0.0,
                    bottom: 0.0,
                });
            }
            previous_chain = chain;
            previous_cell = slot.cell;
        }
        let end = self.slots.len();
        for n in open.into_iter().flatten() {
            nodes[n].blocks.end = end;
        }
        self.node_cache.attrs = attrs_of;
        self.nodes = nodes;
        self.settle_nodes(schema, shaper);
    }

    fn settle_nodes(&mut self, schema: &Schema, shaper: Option<&dyn Shaper>) {
        self.nodes_unmeasured = false;
        self.places_dirty = true;
        self.edges.opens.clear();
        self.edges.closes.clear();
        self.edges.vopens.clear();
        self.edges.vcloses.clear();
        let mut nodes = std::mem::take(&mut self.nodes);
        let mut moved: Vec<Range<usize>> = Vec::new();
        for node in &mut nodes {
            let key = self.insets_key(node);
            let kept = self.node_cache.insets.get(&key).copied();
            let insets = match (kept, shaper) {
                (Some(kept), _) if kept.measured => kept.insets,
                (Some(kept), None) => {
                    self.nodes_unmeasured = true;
                    kept.insets
                }
                (_, Some(shaper)) => {
                    let insets = self.ask_insets(node, &ShaperText(shaper));
                    self.node_cache.insets.insert(
                        key,
                        KeptInsets {
                            insets,
                            measured: true,
                        },
                    );
                    insets
                }
                (None, None) => {
                    self.nodes_unmeasured = true;
                    let text = EstimateText {
                        per_char: self.avg_char_width,
                        body_size: self.typography.body_size,
                    };
                    let insets = self.ask_insets(node, &text);
                    self.node_cache.insets.insert(
                        key,
                        KeptInsets {
                            insets,
                            measured: false,
                        },
                    );
                    insets
                }
            };
            let before = kept.map_or(Insets::ZERO, |kept| kept.insets);
            if insets.left != before.left
                || insets.right != before.right
                || insets.hanging != before.hanging
            {
                moved.push(node.blocks.clone());
            }
            node.insets = insets;
            let blocks = node.blocks.clone();
            let own_room = |slot: &Slot| !(slot.hiding.whole && slot.hiding.band.is_none());
            let takes_room = |slot: &Slot| own_room(slot) && !slot.collapsed;
            let first = blocks.clone().find(|&b| takes_room(&self.slots[b]));
            let last = blocks.clone().rev().find(|&b| takes_room(&self.slots[b]));
            node.shown = first.zip(last);
            let first = blocks.clone().find(|&b| own_room(&self.slots[b]));
            let last = blocks.clone().rev().find(|&b| own_room(&self.slots[b]));
            node.own = first.zip(last);
            let (dx, dwidth) = self.outside_of(schema, node);
            node.dx = dx;
            node.dwidth = dwidth;
        }
        for (n, node) in nodes.iter().enumerate() {
            if let Some((first, last)) = node.shown {
                self.edges.opens.push((first, n));
                self.edges.closes.push((last, n));
            } else if let Some((first, last)) = node.own {
                self.edges.vopens.push((first, n));
                self.edges.vcloses.push((last, n));
            }
        }
        self.edges
            .opens
            .sort_by_key(|&(slot, n)| (slot, nodes[n].level));
        self.edges
            .closes
            .sort_by_key(|&(slot, n)| (slot, std::cmp::Reverse(nodes[n].level)));
        self.edges
            .vopens
            .sort_by_key(|&(slot, n)| (slot, nodes[n].level));
        self.edges
            .vcloses
            .sort_by_key(|&(slot, n)| (slot, std::cmp::Reverse(nodes[n].level)));
        self.nodes = nodes;
        self.fade_nodes();
        if self.node_cache.insets.len() > self.nodes.len() {
            let used: std::collections::HashSet<InsetsKey> = self
                .nodes
                .iter()
                .map(|node| self.insets_key(node))
                .collect();
            self.node_cache.insets.retain(|key, _| used.contains(key));
        }
        if !moved.is_empty() {
            let stamp = self.tally.invalidations + 1;
            let mut estimate: Vec<usize> = Vec::new();
            for range in moved {
                for index in range {
                    let slot = &mut self.slots[index];
                    if slot.layout.take().is_some() {
                        slot.layout_generation = stamp;
                    } else if !slot.hiding.whole {
                        estimate.push(index);
                    }
                }
            }
            for index in estimate {
                self.slots[index].height = self.slot_estimate(schema, index);
            }
            self.tally.invalidations = stamp;
            self.grids_dirty = true;
        }
        self.repad(schema);
    }

    fn insets_key(&self, node: &NodeSlot) -> InsetsKey {
        match &node.entry {
            Some(entry) => {
                InsetsKey::Container(entry.clone(), node.level, node.attrs.clone().map(SameAttrs))
            }
            None => InsetsKey::Block(self.slots[node.blocks.start].key),
        }
    }

    fn ask_insets(&self, node: &NodeSlot, text: &dyn MeasureText) -> Insets {
        let first = &self.slots[node.blocks.start];
        let info = NodeInfo {
            type_name: &node.type_name,
            node: self.node_ref(node),
            entry: node.entry.as_deref(),
            attrs: node.attrs.as_deref(),
            level: node.level,
            block: node.entry.is_none().then_some(&first.block),
            blocks: node.blocks.clone(),
            selected: false,
            opacity: 1.0,
            collapsed: false,
            frame: Rect::default(),
            text_frame: Rect::default(),
            insets: Insets::ZERO,
            first_row: None,
            last_row: None,
            typography: &self.typography,
        };
        node.view.insets(&info, text).sanitized()
    }

    fn outside_of(&self, schema: &Schema, node: &NodeSlot) -> (f32, f32) {
        let block = &self.slots[node.blocks.start].block;
        let chain = &block.parents[..node.level.min(block.parents.len())];
        let from = match node.cell {
            Some(_) => chain
                .iter()
                .rposition(|p| p == builtin::TABLE)
                .map_or(0, |t| t + 1),
            None => 0,
        };
        let (mut left, mut right) = (0.0, 0.0);
        for (level, entry) in chain.iter().enumerate().skip(from) {
            if entry == builtin::TABLE {
                break;
            }
            if is_list_entry(schema, entry) {
                left += self.typography.list_indent;
            } else if self.container_view(schema, entry).is_some() {
                let insets = self.cached_insets(&self.container_key(entry, level));
                left += insets.left;
                right += insets.right;
            }
        }
        (left, left + right)
    }

    fn node_ref(&self, node: &NodeSlot) -> NodeRef {
        let pos = self.block_start(node.blocks.start);
        match node.entry {
            Some(_) => NodeRef::container(pos, node.level),
            None => NodeRef::block(pos),
        }
    }

    fn ensure_nodes(&mut self, doc: &Document, shaper: &dyn Shaper) {
        self.take_insets_requests(doc);
        if self.nodes_dirty {
            self.rebuild_nodes(doc, Some(shaper));
        } else if self.nodes_unmeasured {
            self.settle_nodes(doc.schema(), Some(shaper));
        } else {
            return;
        }
        if self.grids_dirty && self.rebuild_tables(doc) {
            self.rebuild_grids();
            self.rebuild_nodes(doc, None);
        }
    }

    fn rebuild_tables(&mut self, doc: &Document) -> bool {
        let maps = doc.table_maps();
        if !self.grids_dirty
            && self
                .table_maps
                .as_ref()
                .is_some_and(|previous| std::sync::Arc::ptr_eq(previous, &maps))
        {
            return false;
        }
        self.grids_dirty = false;
        self.table_maps = Some(maps.clone());
        if maps.is_empty() {
            if self.tables.is_empty() {
                return false;
            }
            self.tables.clear();
            self.walk.table_right.clear();
            for slot in &mut self.slots {
                slot.cell = None;
            }
            self.nodes_dirty = true;
            return true;
        }
        let mut marks: Vec<(usize, CellSlot, BlockStyle)> = Vec::new();
        let mut boxes: Vec<TableBox> = Vec::with_capacity(maps.len());
        let mut rights: Vec<f32> = Vec::with_capacity(maps.len());
        let schema = doc.schema();
        for (id, map) in maps.iter() {
            let table = boxes.len();
            let cells = map.grid_cells();
            let (x, right) = cells
                .iter()
                .flat_map(|cell| cell.blocks.iter())
                .find_map(|&index| self.slots.get(index))
                .map_or((0.0, 0.0), |slot| self.table_inset(schema, &slot.block));
            rights.push(right);
            for cell in &cells {
                for &index in &cell.blocks {
                    let Some(slot) = self.slots.get(index) else {
                        continue;
                    };
                    let style = self.style_of(schema, &slot.block, Some(slot.key));
                    marks.push((
                        index,
                        CellSlot {
                            table,
                            row: cell.rect.top,
                            col: cell.rect.left,
                        },
                        style,
                    ));
                }
            }
            boxes.push(TableBox {
                id: id.clone(),
                cells: cells.into_iter().cloned().collect(),
                map: map.clone(),
                x,
                y: 0.0,
                col_x: Vec::new(),
                row_y: Vec::new(),
                gap_after: self.typography.block_gap,
                style: self.typography.table,
                hidden: false,
            });
        }
        for slot in &mut self.slots {
            slot.cell = None;
        }
        for (index, cell, style) in marks {
            if let Some(slot) = self.slots.get_mut(index) {
                slot.cell = Some(cell);
                slot.style = Some(style);
            }
        }
        self.tables = boxes;
        self.walk.table_right = rights;
        self.nodes_dirty = true;
        true
    }

    fn rebuild_grids(&mut self) {
        let preview = self.width_preview.clone();
        for (t, table) in self.tables.iter_mut().enumerate() {
            let pinned = preview
                .as_ref()
                .filter(|(id, _)| *id == table.id)
                .map(|(_, widths)| widths.as_slice());
            let right = self.walk.table_right.get(t).copied().unwrap_or(0.0);
            let width = (self.width - table.x - right).max(1.0);
            table.col_x = tables::column_edges(&table.map, width, pinned, &self.typography.table);
        }
        self.places_dirty = true;
        self.rebox();
    }

    fn base_box(&self, slot: &Slot) -> (f32, f32) {
        let pad_x = self.typography.cell_padding_x;
        let border = self.typography.table.border;
        match slot.cell.and_then(|cell| self.cell_box(cell)) {
            Some((left, right)) => (
                left + border + pad_x,
                (right - left - 2.0 * (border + pad_x)).max(1.0),
            ),
            None => (0.0, self.width),
        }
    }

    fn rebox(&mut self) -> Vec<usize> {
        let mut widths: Vec<(usize, f32, f32)> = Vec::new();
        for (index, slot) in self.slots.iter().enumerate() {
            let (x, width) = self.base_box(slot);
            let (left, right) = slot.pad;
            let (x, width) = (x + left, (width - left - right).max(1.0));
            if (slot.place.x - x).abs() > 0.01 || (slot.place.width - width).abs() > 0.01 {
                widths.push((index, x, width));
            }
        }
        if widths.is_empty() {
            return Vec::new();
        }
        let moved: Vec<usize> = widths.iter().map(|(index, _, _)| *index).collect();
        self.tally.invalidations += 1;
        let stamp = self.tally.invalidations;
        let avg = self.avg_char_width;
        let body_size = self.typography.body_size;
        for (index, x, width) in widths {
            let slot = &mut self.slots[index];
            slot.place.x = x;
            slot.place.width = width;
            slot.layout = None;
            slot.layout_generation = stamp;
            if slot.hiding.whole {
                slot.height = hidden_height(&slot.hiding);
            } else if let Some(style) = slot.style {
                slot.height =
                    estimated_height(&style, (slot.chars, &slot.parts), width, avg, body_size);
            }
        }
        self.places_dirty = true;
        moved
    }

    fn cell_box(&self, cell: CellSlot) -> Option<(f32, f32)> {
        let table = self.tables.get(cell.table)?;
        let rect = table.map.cell_at(cell.row, cell.col)?.rect;
        let left = *table.col_x.get(rect.left)?;
        let right = *table.col_x.get(rect.right)?;
        Some((table.x + left, table.x + right))
    }

    fn cell_content_height(&self, cell: &crate::model::tablemap::Cell) -> Option<f32> {
        let mut height = 0.0;
        let mut last_gap = 0.0;
        for &index in &cell.blocks {
            let slot = self.slots.get(index)?;
            height += slot.height;
            for &(_, n) in marks_at(&self.edges.opens, index) {
                if self.nodes[n].cell.is_some() {
                    height += self.nodes[n].insets.top;
                }
            }
            for &(_, n) in marks_at(&self.edges.closes, index) {
                if self.nodes[n].cell.is_some() {
                    height += self.nodes[n].insets.bottom;
                }
            }
            last_gap = slot.style.map(|s| s.gap_after).unwrap_or(0.0);
        }
        if cell.blocks.is_empty() {
            return None;
        }
        Some(
            height - last_gap
                + 2.0 * (self.typography.table.border + self.typography.cell_padding_y),
        )
    }

    /// Where a block sits in its table's grid, if it is a cell's.
    ///
    /// The accessibility tree and anything else that has to *say* where
    /// a cell is reads this rather than the grid, so the answer is one
    /// lookup and carries the table's size with it.
    pub fn cell_position(&self, block: usize) -> Option<CellPosition> {
        let slot = self.slots.get(block)?.cell?;
        let table = self.tables.get(slot.table)?;
        let cell = table.map.cell_at(slot.row, slot.col)?;
        Some(CellPosition {
            table: table.id.clone(),
            rows: table.map.height(),
            columns: table.map.width(),
            row: cell.rect.top,
            column: cell.rect.left,
            row_span: cell.rowspan(),
            column_span: cell.colspan(),
            header: cell.header,
            starts_cell: cell.first_block() == Some(block),
            starts_table: cell.rect.top == 0 && cell.rect.left == 0,
        })
    }

    /// The tables of the document, in the order the model reports them,
    /// each placed.
    pub fn tables(&mut self) -> &[TableBox] {
        self.ensure_places();
        &self.tables
    }

    /// The box of one table by id.
    pub fn table_box(&mut self, id: &TableId) -> Option<&TableBox> {
        self.ensure_places();
        self.tables.iter().find(|t| t.id == *id)
    }

    /// Preview a table's column widths without writing them to the
    /// document: what a resize drag shows while the button is down.
    /// `None` clears it. One width per column, or the preview is
    /// ignored.
    ///
    /// prosemirror-tables' `displayColumnWidth`, which sets the `<col>`
    /// widths straight on the DOM and only writes the attributes on
    /// release. It previews the dragged column alone and leaves the rest
    /// to the browser's table layout; here the drag pins every column,
    /// because an unsized column shares what is left and would otherwise
    /// give up its share to the column being widened.
    pub fn set_column_width_preview(&mut self, preview: Option<(TableId, Vec<f32>)>) {
        if self.width_preview != preview {
            self.width_preview = preview;
            self.rebuild_grids();
        }
    }

    /// The column widths a resize drag is previewing, if any.
    pub fn column_width_preview(&self) -> Option<(TableId, Vec<f32>)> {
        self.width_preview.clone()
    }

    /// The grid slot a document-space point is over, and the table it is
    /// in. `None` when no table's frame holds the point, and `None` for
    /// a table with no slot to name (a zero-sized one).
    pub fn table_slot_at_point(&mut self, x: f32, y: f32) -> Option<(usize, usize, usize)> {
        self.ensure_places();
        let index = self.tables.iter().position(|t| t.contains(x, y))?;
        let table = &self.tables[index];
        Some((index, table.row_at(y)?, table.column_at(x)?))
    }

    fn ensure_places(&mut self) {
        if !self.places_dirty {
            return;
        }
        self.places_dirty = false;
        self.walk.stack.clear();
        let framed = !self.edges.opens.is_empty();
        let collapsing = !self.edges.vopens.is_empty() || self.slots.iter().any(|s| s.collapsed);
        let general = framed || collapsing || !self.gap.placed.is_empty();
        let mut item_of_table = vec![usize::MAX; self.tables.len()];
        let mut item_of_block: Vec<usize> = Vec::new();
        let mut opens: Vec<(usize, usize)> = Vec::new();
        let mut closes: Vec<(usize, usize)> = Vec::new();
        let mut vopens: Vec<(usize, usize)> = Vec::new();
        let mut vcloses: Vec<(usize, usize)> = Vec::new();
        for index in 0..self.slots.len() {
            let item = match self.slots[index].cell {
                Some(cell) => {
                    if item_of_table[cell.table] == usize::MAX {
                        item_of_table[cell.table] = self.walk.stack.len();
                        self.walk.stack.push(StackItem::Table(cell.table));
                    }
                    item_of_table[cell.table]
                }
                None => {
                    self.walk.stack.push(StackItem::Block(index));
                    self.walk.stack.len() - 1
                }
            };
            if !general {
                continue;
            }
            item_of_block.push(item);
            for &(_, n) in marks_at(&self.edges.opens, index) {
                if self.nodes[n].cell.is_none() {
                    opens.push((item, n));
                }
            }
            for &(_, n) in marks_at(&self.edges.closes, index) {
                if self.nodes[n].cell.is_none() {
                    closes.push((item, n));
                }
            }
            for &(_, n) in marks_at(&self.edges.vopens, index) {
                if self.nodes[n].cell.is_none() {
                    vopens.push((item, n));
                }
            }
            for &(_, n) in marks_at(&self.edges.vcloses, index) {
                if self.nodes[n].cell.is_none() {
                    vcloses.push((item, n));
                }
            }
        }
        opens.sort_by_key(|&(item, n)| (item, self.nodes[n].level));
        closes.sort_by_key(|&(item, n)| (item, std::cmp::Reverse(self.nodes[n].level)));
        vopens.sort_by_key(|&(item, n)| (item, self.nodes[n].level));
        vcloses.sort_by_key(|&(item, n)| (item, std::cmp::Reverse(self.nodes[n].level)));
        self.table_collapsed = self
            .tables
            .iter()
            .map(|table| {
                collapsing && {
                    let mut blocks = table.cells.iter().flat_map(|cell| cell.blocks.iter());
                    let mut any = false;
                    let all = blocks.all(|&b| {
                        any = true;
                        self.slots.get(b).is_some_and(|slot| slot.collapsed)
                    });
                    any && all
                }
            })
            .collect();
        let min_row = 2.0 * (self.typography.table.border + self.typography.cell_padding_y)
            + self.typography.body_line_height;
        for index in 0..self.tables.len() {
            let (rows, cells) = {
                let table = &self.tables[index];
                (
                    table.map.height(),
                    std::mem::take(&mut self.tables[index].cells),
                )
            };
            let hidden = !self.hide.hidden.is_empty()
                && cells.iter().any(|cell| !cell.blocks.is_empty())
                && cells
                    .iter()
                    .flat_map(|cell| cell.blocks.iter())
                    .all(|&b| self.slots.get(b).is_some_and(|slot| slot.hiding.whole));
            let row_y = if hidden {
                vec![0.0; rows + 1]
            } else {
                tables::row_edges(rows, &cells, min_row, |cell| self.cell_content_height(cell))
            };
            self.tables[index].cells = cells;
            self.tables[index].row_y = row_y;
            self.tables[index].hidden = hidden;
        }
        self.walk.stack_y.clear();
        self.walk.stack_y.reserve(self.walk.stack.len());
        self.walk.stack_pre.clear();
        self.end_trailing = None;
        if !self.gap.placed.is_empty() {
            self.size_gaps();
        }
        let mut y = 0.0;
        if !general {
            for item in 0..self.walk.stack.len() {
                self.walk.stack_y.push(y);
                match self.walk.stack[item] {
                    StackItem::Block(index) => {
                        self.slots[index].place.y = y;
                        y += self.slots[index].height;
                    }
                    StackItem::Table(t) => {
                        self.tables[t].y = y;
                        y += self.tables[t].stack_height();
                    }
                }
            }
        } else {
            y = self.place_stack(&item_of_block, &opens, &closes);
            self.place_collapsed(&vopens, &vcloses);
        }
        self.walk.stack_end = y;
        let pad_y = self.typography.cell_padding_y;
        for t in 0..self.tables.len() {
            let cells = std::mem::take(&mut self.tables[t].cells);
            let top = self.tables[t].y;
            for cell in &cells {
                let Some(row_top) = self.tables[t].row_y.get(cell.rect.top).copied() else {
                    continue;
                };
                let mut y = top + row_top + self.typography.table.border + pad_y;
                for &index in &cell.blocks {
                    if index >= self.slots.len() {
                        continue;
                    }
                    if framed {
                        for &(_, n) in marks_at(&self.edges.opens, index) {
                            if self.nodes[n].cell.is_some() {
                                self.nodes[n].top = y;
                                y += self.nodes[n].insets.top;
                            }
                        }
                    }
                    self.slots[index].place.y = y;
                    let height = self.slots[index].height;
                    y += height;
                    if framed
                        && marks_at(&self.edges.closes, index)
                            .iter()
                            .any(|&(_, n)| self.nodes[n].cell.is_some())
                    {
                        let trailing = self
                            .item_trailing(StackItem::Block(index))
                            .unwrap_or(0.0)
                            .clamp(0.0, height.max(0.0));
                        let mut bottom = y - trailing;
                        let closes = marks_at(&self.edges.closes, index).len();
                        for k in 0..closes {
                            let n = marks_at(&self.edges.closes, index)[k].1;
                            if self.nodes[n].cell.is_some() {
                                bottom += self.nodes[n].insets.bottom;
                                self.nodes[n].bottom = bottom;
                            }
                        }
                        y = bottom + trailing;
                    }
                }
            }
            self.tables[t].cells = cells;
        }
    }

    fn place_stack(
        &mut self,
        item_of_block: &[usize],
        opens: &[(usize, usize)],
        closes: &[(usize, usize)],
    ) -> f32 {
        let len = self.walk.stack.len();
        self.walk.stack_y.resize(len, 0.0);
        self.walk.stack_pre.resize(len, 0.0);
        let mut gaps: Vec<(usize, usize)> = self
            .gap
            .placed
            .iter()
            .enumerate()
            .filter_map(|(g, gap)| {
                let item = match gap.boundary_block? {
                    block if block >= item_of_block.len() => len,
                    block => item_of_block[block],
                };
                Some((item, g))
            })
            .collect();
        gaps.sort_unstable();
        let mut next_gap = 0;
        let (mut o, mut c) = (0, 0);
        let mut y = 0.0;
        let mut previous: Option<(usize, f32)> = None;
        let mut waiting: Vec<usize> = Vec::new();
        let mut done: Vec<usize> = Vec::new();
        for item in 0..=len {
            if item < len && self.item_collapsed(item) {
                waiting.push(item);
                continue;
            }
            let mut ending: Vec<usize> = Vec::new();
            if let Some((at, _)) = previous {
                while let Some(&(close_at, n)) = closes.get(c)
                    && close_at == at
                {
                    ending.push(n);
                    c += 1;
                }
            }
            let trailing = previous.map_or(0.0, |(at, height)| {
                self.item_trailing(self.walk.stack[at])
                    .unwrap_or(0.0)
                    .clamp(0.0, height.max(0.0))
            });
            let mut here: Vec<usize> = Vec::new();
            while let Some(&(gap_item, g)) = gaps.get(next_gap)
                && gap_item <= item
            {
                here.push(g);
                next_gap += 1;
            }
            done.clear();
            if here.is_empty() {
                if !ending.is_empty() {
                    let mut bottom = y - trailing;
                    for &n in &ending {
                        bottom += self.nodes[n].insets.bottom;
                        self.nodes[n].bottom = bottom;
                    }
                    y = bottom + trailing;
                }
            } else {
                let first = here[0];
                let (around, inside): (Vec<usize>, Vec<usize>) = ending
                    .iter()
                    .partition(|&&n| self.gap.placed[first].holds(&self.nodes[n]));
                if !inside.is_empty() {
                    let mut bottom = y - trailing;
                    for &n in &inside {
                        bottom += self.nodes[n].insets.bottom;
                        self.nodes[n].bottom = bottom;
                    }
                    y = bottom + trailing;
                }
                if item < len {
                    let mut k = o;
                    while let Some(&(open_at, n)) = opens.get(k)
                        && open_at == item
                    {
                        if self.gap.placed[first].holds(&self.nodes[n]) {
                            self.nodes[n].top = y;
                            y += self.nodes[n].insets.top;
                            done.push(n);
                        }
                        k += 1;
                    }
                }
                let mut gap_trailing = 0.0;
                for (i, &g) in here.iter().enumerate() {
                    if i > 0 {
                        y += gap_trailing;
                    }
                    let (core, after) = self.gap.placed[g].room;
                    self.gap.placed[g].top = y;
                    y += core;
                    gap_trailing = after;
                }
                if !around.is_empty() {
                    let mut bottom = y;
                    for &n in &around {
                        bottom += self.nodes[n].insets.bottom;
                        self.nodes[n].bottom = bottom;
                    }
                    y = bottom;
                }
                y += gap_trailing;
                if item == len {
                    self.end_trailing = Some(gap_trailing);
                }
            }
            for w in waiting.drain(..) {
                self.walk.stack_y[w] = y;
                self.walk.stack_pre[w] = 0.0;
            }
            if item == len {
                break;
            }
            let before = y;
            while let Some(&(open_at, n)) = opens.get(o)
                && open_at == item
            {
                if !done.contains(&n) {
                    self.nodes[n].top = y;
                    y += self.nodes[n].insets.top;
                }
                o += 1;
            }
            self.walk.stack_pre[item] = y - before;
            self.walk.stack_y[item] = y;
            let height = match self.walk.stack[item] {
                StackItem::Block(index) => {
                    self.slots[index].place.y = y;
                    self.slots[index].height
                }
                StackItem::Table(t) => {
                    self.tables[t].y = y;
                    self.tables[t].stack_height()
                }
            };
            y += height;
            previous = Some((item, height));
        }
        y
    }

    fn place_collapsed(&mut self, vopens: &[(usize, usize)], vcloses: &[(usize, usize)]) {
        let len = self.walk.stack.len();
        let (mut o, mut c) = (0, 0);
        let mut item = 0;
        while item < len {
            if !self.item_collapsed(item) {
                item += 1;
                continue;
            }
            let mut y = self.walk.stack_y[item];
            while item < len && self.item_collapsed(item) {
                while let Some(&(at, _)) = vopens.get(o)
                    && at < item
                {
                    o += 1;
                }
                while let Some(&(at, n)) = vopens.get(o)
                    && at == item
                {
                    self.nodes[n].top = y;
                    y += self.nodes[n].insets.top;
                    o += 1;
                }
                let height = match self.walk.stack[item] {
                    StackItem::Block(index) => {
                        self.slots[index].place.y = y;
                        self.slots[index].height
                    }
                    StackItem::Table(t) => {
                        self.tables[t].y = y;
                        self.tables[t].stack_height()
                    }
                };
                y += height;
                while let Some(&(at, _)) = vcloses.get(c)
                    && at < item
                {
                    c += 1;
                }
                if vcloses.get(c).is_some_and(|&(at, _)| at == item) {
                    let trailing = self
                        .own_trailing(self.walk.stack[item])
                        .unwrap_or(0.0)
                        .clamp(0.0, height.max(0.0));
                    let mut bottom = y - trailing;
                    while let Some(&(at, n)) = vcloses.get(c)
                        && at == item
                    {
                        bottom += self.nodes[n].insets.bottom;
                        self.nodes[n].bottom = bottom;
                        c += 1;
                    }
                    y = bottom + trailing;
                }
                item += 1;
            }
        }
    }

    fn item_collapsed(&self, item: usize) -> bool {
        match self.walk.stack.get(item) {
            Some(StackItem::Block(index)) => self.slots[*index].collapsed,
            Some(StackItem::Table(t)) => self.table_collapsed.get(*t).copied().unwrap_or(false),
            None => false,
        }
    }

    fn own_trailing(&self, item: StackItem) -> Option<f32> {
        match item {
            StackItem::Block(index) => {
                let slot = &self.slots[index];
                if slot.hiding.whole {
                    return slot.hiding.band.is_some().then_some(0.0);
                }
                Some(match &slot.layout {
                    Some(layout) if layout.background.is_some() => {
                        layout.style.gap_after - layout.style.gap_before
                    }
                    Some(layout) => layout.style.gap_after,
                    None => self.typography.block_gap,
                })
            }
            StackItem::Table(t) => (!self.tables[t].hidden).then_some(self.tables[t].gap_after),
        }
    }

    fn item_trailing(&self, item: StackItem) -> Option<f32> {
        let collapsed = match item {
            StackItem::Block(index) => self.slots[index].collapsed,
            StackItem::Table(t) => self.table_collapsed.get(t).copied().unwrap_or(false),
        };
        if collapsed {
            return None;
        }
        self.own_trailing(item)
    }

    /// Height of the whole document (measured blocks plus estimates).
    pub fn total_height(&mut self) -> f32 {
        self.ensure_places();
        self.walk.stack_end
    }

    /// Height of the content: [`Self::total_height`] less the gap the last
    /// block or table leaves after itself, which is the gap *between* two
    /// blocks and not a margin under the last (a table cell's height
    /// leaves it out the same way). A code block's panel keeps its own
    /// padding. Blocks and tables hidden whole at the end take no room and
    /// leave no gap ([`crate::engine::hidden`]), so the gap left out is the
    /// last visible one's; a band held in their place leaves none. What a
    /// view fitted to its content is tall between its paddings
    /// ([`crate::view::fit`]); exact once every block is laid out, an
    /// estimate otherwise, as the total is.
    pub fn content_height(&mut self) -> f32 {
        let total = self.total_height();
        let trailing = self.end_trailing.unwrap_or_else(|| {
            self.walk
                .stack
                .iter()
                .rev()
                .find_map(|item| self.item_trailing(*item))
                .unwrap_or(0.0)
        });
        (total - trailing.max(0.0)).max(0.0)
    }

    /// Top of a block in document space.
    pub fn block_top(&mut self, index: usize) -> f32 {
        self.ensure_places();
        self.slots.get(index).map(|s| s.place.y).unwrap_or(0.0)
    }

    /// Left edge of a block's box in document space: 0 for every block
    /// outside a table, the cell's content edge inside one.
    pub fn block_left(&mut self, index: usize) -> f32 {
        self.ensure_places();
        self.slots.get(index).map(|s| s.place.x).unwrap_or(0.0)
    }

    /// The width a block is laid out at: the content width outside a
    /// table, the cell's content width inside one.
    pub fn block_width(&self, index: usize) -> f32 {
        self.slots
            .get(index)
            .map(|s| s.place.width)
            .unwrap_or(self.width)
    }

    /// Where a block's box sits and how wide it is.
    pub fn block_place(&mut self, index: usize) -> Place {
        self.ensure_places();
        self.slots.get(index).map(|s| s.place).unwrap_or_default()
    }

    /// Current height of a block (measured or estimated).
    pub fn block_height(&self, index: usize) -> f32 {
        self.slots.get(index).map(|s| s.height).unwrap_or(0.0)
    }

    /// Whether the presentation collapsed block `index` (a node look with
    /// `collapsed` set): it takes no room, and the range rows skip it, so
    /// a range whose text lies only in collapsed blocks measures to
    /// nothing. `false` for an index past the end.
    pub fn block_collapsed(&self, index: usize) -> bool {
        self.slots.get(index).is_some_and(|s| s.collapsed)
    }

    fn item_at_y(&mut self, y: f32) -> usize {
        self.ensure_places();
        if self.walk.stack_pre.is_empty() {
            return self
                .walk
                .stack_y
                .partition_point(|top| *top <= y)
                .saturating_sub(1);
        }
        let (mut lo, mut hi) = (0, self.walk.stack_y.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.walk.stack_y[mid] - self.walk.stack_pre[mid] <= y {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut item = lo.saturating_sub(1);
        while item > 0 && self.item_collapsed(item) {
            item -= 1;
        }
        while item + 1 < self.walk.stack.len() && self.item_collapsed(item) {
            item += 1;
        }
        item
    }

    /// The block containing document-space `y` (clamped to the first /
    /// last block).
    ///
    /// Inside a table this can only answer by row: the first cell of the
    /// row under `y` that holds a block. [`Self::block_at_point`] is the
    /// one that knows about columns.
    pub fn block_at_y(&mut self, y: f32) -> usize {
        self.block_at_point(f32::NEG_INFINITY, y)
    }

    /// The block a document-space point is over, columns included.
    ///
    /// A point over a **phantom** slot names no block — nothing is
    /// stored there — so the nearest cell of the same row that holds one
    /// answers instead (a tie goes left), and a table row that holds
    /// none at all falls back to the table's first block.
    pub fn block_at_point(&mut self, x: f32, y: f32) -> usize {
        self.ensure_places();
        if self.walk.stack.is_empty() {
            return 0;
        }
        let item = self.item_at_y(y);
        match self.walk.stack[item] {
            StackItem::Block(index) => index,
            StackItem::Table(t) => self.block_in_table(t, x, y),
        }
    }

    fn block_in_table(&self, t: usize, x: f32, y: f32) -> usize {
        let table = &self.tables[t];
        let (Some(row), Some(col)) = (table.row_at(y), table.column_at(x)) else {
            return table
                .cells
                .iter()
                .find_map(|cell| cell.first_block())
                .unwrap_or(0);
        };
        let width = table.map.width();
        let mut neighbors: Vec<usize> = (0..width).filter(|c| *c != col).collect();
        neighbors.sort_by_key(|c| c.abs_diff(col));
        let order = std::iter::once(col).chain(neighbors);
        for c in order {
            let Some(cell) = table.map.cell_at(row, c) else {
                continue;
            };
            if cell.blocks.is_empty() {
                continue;
            }
            if c != col {
                return cell.blocks[0];
            }
            let mut chosen = cell.blocks[0];
            for &index in &cell.blocks {
                let slot = &self.slots[index];
                if y >= slot.place.y {
                    chosen = index;
                }
            }
            return chosen;
        }
        table
            .cells
            .iter()
            .find_map(|cell| cell.first_block())
            .unwrap_or(0)
    }

    /// The block containing a document position.
    pub fn block_at_position(&self, pos: usize) -> usize {
        self.starts.block_at(pos)
    }

    /// The first and last block whose **text** a document range covers,
    /// **without laying any block out** — the same test
    /// [`glyph_rects_for_range`](Self::glyph_rects_for_range) applies
    /// before it shapes anything, answered from the block index alone.
    ///
    /// `None` when the range covers no text at all: an empty or reversed
    /// span, or one that falls entirely on block marker positions. A
    /// caller that measures ranges lazily uses this twice — to know
    /// *whether* a range can produce rectangles (without measuring it) and
    /// to know *which* blocks it would have to lay out to measure it.
    ///
    /// It is a function of the document alone, so it survives a width or
    /// typography change untouched.
    pub fn text_blocks_for_range(&self, range: crate::model::Range) -> Option<(usize, usize)> {
        let (a, b) = if range.start <= range.end {
            (range.start, range.end)
        } else {
            (range.end, range.start)
        };
        if a >= b || self.slots.is_empty() {
            return None;
        }
        let first = self.block_at_position(a);
        let last = self.block_at_position(b - 1).min(self.slots.len() - 1);
        let mut span: Option<(usize, usize)> = None;
        for block in first..=last {
            let text_start = self.block_start(block) + 1;
            let text_end = text_start + self.slots[block].chars;
            if a.clamp(text_start, text_end) >= b.clamp(text_start, text_end) {
                continue;
            }
            span = Some(match span {
                None => (block, block),
                Some((from, _)) => (from, block),
            });
        }
        span
    }

    /// The glyph box height (`ascent + descent`) of the document's **body**
    /// text: the height every paragraph row's glyph box is, taken from the
    /// first paragraph laid out since the typography last changed. `None`
    /// before any paragraph has been laid out.
    ///
    /// It depends on the font and its size and **not on the content
    /// width**, so a re-wrap cannot move it. That is what makes it usable
    /// as a stable stand-in for a statistic over every row of the
    /// document: a caller that wants "the typical row height" can have it
    /// without laying the document out, and gets the same answer before
    /// and after a resize.
    pub fn body_glyph_box_height(&self) -> Option<f32> {
        self.body_glyph_box_height
    }

    /// Marker position of a block.
    pub fn block_start(&self, index: usize) -> usize {
        if index < self.slots.len() {
            self.starts.start(index)
        } else {
            0
        }
    }

    /// The anchor for a scroll offset.
    pub fn anchor_for(&mut self, scroll_y: f32) -> Anchor {
        let block = self.block_at_y(scroll_y);
        let top = self.block_top(block);
        Anchor {
            block,
            offset: scroll_y - top,
        }
    }

    /// The scroll offset that puts the anchor back where it was.
    pub fn scroll_for(&mut self, anchor: Anchor) -> f32 {
        let block = anchor.block.min(self.slots.len().saturating_sub(1));
        self.block_top(block) + anchor.offset
    }

    /// Lay out the block if it has no current layout, and return it.
    pub fn ensure_block(
        &mut self,
        doc: &Document,
        index: usize,
        shaper: &dyn Shaper,
    ) -> Rc<BlockLayout> {
        if self.is_left(index) {
            self.ask_now(doc, &[index]);
        }
        if let Some(layout) = self.slots[index].layout.as_ref() {
            return layout.clone();
        }
        self.ensure_nodes(doc, shaper);
        if let Some(layout) = self.slots[index].layout.as_ref() {
            return layout.clone();
        }
        let layout = Rc::new(self.layout_block(doc, index, shaper));
        let slot = &mut self.slots[index];
        if (slot.height - layout.height).abs() > 0.01 {
            slot.height = layout.height;
            self.places_dirty = true;
        }
        slot.layout = Some(layout.clone());
        #[cfg(feature = "reflow")]
        if self.reflow.snapshots && slot.letters.is_none() {
            slot.letters = letters_of(doc, index);
        }
        if !layout.atoms.is_empty() || !layout.tokens.is_empty() {
            self.note_object_users(index);
        }
        layout
    }

    fn layout_block(&mut self, doc: &Document, index: usize, shaper: &dyn Shaper) -> BlockLayout {
        let slot = &self.slots[index];
        let (block, width) = (slot.block.clone(), slot.place.width);
        self.layout_block_as(doc, index, block, width, shaper)
    }

    fn layout_block_as(
        &mut self,
        doc: &Document,
        index: usize,
        block: Block,
        width: f32,
        shaper: &dyn Shaper,
    ) -> BlockLayout {
        let slot = &self.slots[index];
        let number = slot.number;
        let hiding = slot.hiding.clone();
        let parts = if self.registry.block_renderers.contains_key(&block.type_name) {
            Rc::from(Vec::new())
        } else {
            slot.parts.clone()
        };
        let (mut style, list_room) = self.style_and_list_room(doc.schema(), &block, Some(slot.key));
        if slot.opens && !self.typography.indent_openings {
            style.first_line_indent = 0.0;
        }
        self.slots[index].colored = None;
        if hiding.whole {
            return self.hidden_block_layout(doc, index, (block, width), style, hiding, shaper);
        }
        let text_width = (width - style.indent - style.inset_right).max(1.0);
        let indent = Indent::of(&style, text_width);
        let BlockText {
            text,
            styled,
            atoms,
            tokens,
            hiding,
            drawn,
            looked,
            cases,
        } = self.block_text(doc, index, &block, &style, hiding, Some(shaper));
        let recased = cased::recased(&text, &cases, self.language_of(&block));
        let cuts: Vec<usize> = parts
            .iter()
            .filter(|part| part.offset > 0)
            .map(|part| {
                let extra = shown_extra_at(&self.slots[index].shown, &drawn, part.offset);
                crate::view::layout::drawn::layout_offset_in(&drawn, part.offset, extra)
            })
            .collect();
        let rtl = crate::model::TextDirection::of(&block).is_rtl_paragraph(style.mono, &text);
        let stops = crate::model::TabStops::of(&block);
        let setting = aligned::Setting {
            rtl,
            reorders: rtl || bidi::has_rtl_text(&text),
            ..self.setting_of(&block, &style, stops.stops())
        };
        let plain = atoms.is_empty()
            && hiding.is_empty()
            && tokens.is_empty()
            && recased.is_empty()
            && !text.contains(hyphenated::SOFT_HYPHEN);
        let opening;
        let (shaped, atoms, atom_bytes, placeholders, tokens, first_rows, lefts, visual) = if plain
        {
            let word = style.spacing.word_at(style.font_size);
            let spaced = spaced::word_spaced(&text, &styled, word, |_| false, false);
            let parts = shape_parts(
                shaper,
                &ShapeRequest {
                    text: &text,
                    runs: &spaced,
                    font_size: style.font_size,
                    line_height: style.line_height,
                    bold: style.bold,
                    mono: style.mono,
                    ink: self.theme.text,
                    marks: self.theme.marks(),
                    wrap_width: text_width,
                    scale: self.scale,
                    direction: crate::model::TextDirection::Auto,
                    no_break: &[],
                },
                &cuts,
                (indent, setting),
            );
            opening = parts.opening;
            (
                parts.shaped,
                atoms,
                AtomByteMap::default(),
                Vec::new(),
                tokens,
                parts.first_rows,
                parts.lefts,
                parts.visual,
            )
        } else {
            let substituted = self.shape_with_atoms(
                Substitution {
                    text: &text,
                    runs: &styled,
                    atoms,
                    hiding: &hiding,
                    tokens,
                    drawn: &drawn,
                    cuts: &cuts,
                    recased: &recased,
                },
                index,
                &style,
                (text_width, indent, setting),
                shaper,
            );
            self.tally.no_break_violations += substituted.violations;
            opening = substituted.opening;
            (
                substituted.shaped,
                substituted.atoms,
                substituted.atom_bytes,
                substituted.placeholders,
                substituted.tokens,
                substituted.first_rows,
                substituted.lefts,
                substituted.visual,
            )
        };
        let indent = Indent { opening, ..indent };
        if !tokens.is_empty() {
            self.report_invisible_stops(&tokens);
        }
        let mut shaped = shaped;
        let mut lefts = lefts;
        set_in_rows(&mut shaped, &first_rows, indent);
        if shaped.ascent == 0.0 && shaped.descent == 0.0 {
            let metrics = shaper.line_metrics(style.font_size, style.bold, style.mono);
            shaped.ascent = metrics.ascent;
            shaped.descent = metrics.descent;
        }
        let hint_rows = self.shape_empty_hint(
            doc,
            index,
            &style,
            (text_width, indent, setting),
            shaper,
            (&mut shaped, &mut lefts),
        );
        let marker = style
            .marker
            .map(|marker| marker.text(number))
            .map(|marker_text| Marker {
                shaped: shaper.shape_label(
                    &bidi::visual_text(&marker_text, rtl),
                    None,
                    style.font_size,
                    self.theme.muted,
                ),
                text: marker_text,
            });
        let rows = shaped.rows().max(hint_rows);
        let char_count = text.chars().count();
        if char_count >= 20 && hiding.is_empty() {
            let measured: f32 = shaped
                .fragments
                .iter()
                .map(|frag| frag.width() - frag.xs[0])
                .sum::<f32>()
                / char_count as f32
                / (style.font_size / self.typography.body_size);
            if measured.is_finite() && measured > 0.0 {
                self.avg_char_width = self.avg_char_width * 0.8 + measured * 0.2;
            }
        }
        self.generation += 1;
        self.tally.layouts_performed += 1;
        if index == 0 {
            self.empty_hint_generation = (hint_rows > 0).then_some(self.generation);
        }
        let is_body = block.type_name == doc.schema().default_block_name()
            && block.parents.is_empty()
            && block.attrs.is_empty();
        if is_body && self.body_glyph_box_height.is_none() {
            self.body_glyph_box_height = Some(shaped.ascent + shaped.descent);
        }
        let text_x = if rtl {
            style.indent - list_room
        } else {
            style.indent
        };
        let trim = self.text_box_trim(
            index,
            &block,
            &style,
            (shaped.ascent, shaped.descent),
            shaper,
        );
        let text_y = style.gap_before - trim.0;
        let laid_parts = laid_out_parts(
            &parts,
            (&cuts, &first_rows),
            &style,
            (text_x, text_y, text_width),
        );
        let decorations = run_decorations(
            &text,
            &styled,
            (&shaped.fragments, &visual),
            &style,
            (text_x, text_y),
            (shaped.ascent, shaped.descent),
            &self.typography,
            !style.mono,
            !shaper.draws_decorations(),
            &hiding,
            &laid_parts,
        );
        let room = parts_room(&laid_parts);
        let background = style.panel.then(|| {
            Rect::new(
                0.0,
                0.0,
                width,
                2.0 * style.gap_before + rows as f32 * style.line_height + room,
            )
        });
        let default_height = text_height(&style, rows) + room - trim.0 - trim.1;
        let renderer = self.registry.block_renderers.get(&block.type_name).cloned();
        let height = match renderer.as_ref() {
            Some(renderer) => {
                let measured = renderer.measure(
                    &BlockInfo {
                        index,
                        type_name: &block.type_name,
                        block: &block,
                        text: &text,
                        runs: &styled,
                        width,
                        style,
                        rows,
                        default_height,
                        typography: &self.typography,
                    },
                    &crate::view::extension::ShaperText(shaper),
                );
                if measured.is_nan() {
                    0.0
                } else {
                    measured.clamp(0.0, MAX_RENDERED_HEIGHT)
                }
            }
            None => default_height,
        };
        let mut layout = BlockLayout {
            block,
            text,
            char_count,
            style,
            runs: styled,
            decorations,
            background,
            renderer,
            atoms,
            atom_bytes,
            fragments: shaped.fragments,
            paint: shaped.paint,
            marker,
            text_x,
            text_y,
            text_width,
            height,
            width,
            ascent: shaped.ascent,
            descent: shaped.descent,
            fonts: shaped.fonts,
            generation: self.generation,
            key: self.slots[index].key,
            hiding,
            placeholders,
            tokens,
            drawn,
            marked: Vec::new(),
            parts: laid_parts,
            first_line_indent: indent.first,
            hanging_indent: indent.rest,
            opening: indent.opening,
            paint_lefts: lefts,
            visual: bidi::Visual { rtl, rows: visual },
        };
        let rules = self.typography.decoration;
        if (rules.skip_ink
            || rules.underline_style != LineStyle::Solid
            || rules.strikethrough_style != LineStyle::Solid)
            && !layout.decorations.is_empty()
        {
            layout.decorations = self.styled_rules(&layout, shaper);
        }
        if !looked.is_empty() {
            self.looks.marks_measured += 1;
            layout.marked = self.measure_marks(doc, &layout, looked, shaper);
        }
        layout
    }

    pub(crate) fn crossings<'a>(
        &'a self,
        shaper: &'a dyn Shaper,
    ) -> Option<crate::view::crossings::Crossings<'a>> {
        crate::view::crossings::Crossings::new(shaper, &self.looks.outline_crossings)
    }

    fn styled_rules(&self, layout: &BlockLayout, shaper: &dyn Shaper) -> Vec<RunDecoration> {
        let rules = self.typography.decoration;
        let skip = if rules.skip_ink {
            self.crossings(shaper)
        } else {
            None
        };
        let mut out = Vec::with_capacity(layout.decorations.len());
        let mut pieces = Vec::new();
        for decoration in &layout.decorations {
            let (style, under) = match decoration.kind {
                DecorationKind::Code => {
                    out.push(*decoration);
                    continue;
                }
                DecorationKind::Underline | DecorationKind::LinkUnderline => {
                    (rules.underline_style, true)
                }
                DecorationKind::Strikethrough => (rules.strikethrough_style, false),
            };
            let pattern = crate::view::rules::Pattern::from(style);
            let rect = decoration.rect;
            let thickness = rect.height;
            let span = (rect.x, rect.right());
            let middle = rect.y + thickness / 2.0;
            let half = pattern.half_band(thickness);
            let gaps = match (skip, under) {
                (Some(skip), true) => skip.gaps(
                    layout,
                    (0.0, 0.0),
                    decoration.row,
                    (middle - half, middle + half),
                    span,
                    crate::view::look::skip_gap(thickness),
                ),
                _ => Vec::new(),
            };
            let spans = crate::view::rules::spans_between(span, &gaps, thickness);
            pieces.clear();
            pattern.pieces(span, rect.y, thickness, &spans, &mut pieces);
            out.extend(pieces.iter().map(|piece| RunDecoration {
                rect: piece.rect,
                row: decoration.row,
                kind: decoration.kind,
                radius: piece.radius,
                wave: piece.wave,
            }));
        }
        out
    }

    fn measure_marks(
        &self,
        doc: &Document,
        layout: &BlockLayout,
        looked: Vec<Looked>,
        shaper: &dyn Shaper,
    ) -> Vec<MarkedRun> {
        let skip = self.crossings(shaper);
        let gaps = |row: &RangeRow, band: (f32, f32), span: (f32, f32), gap: f32| {
            skip.map_or_else(Vec::new, |skip| {
                skip.gaps(layout, (0.0, 0.0), row.row.row, band, span, gap)
            })
        };
        let mut out = Vec::with_capacity(looked.len());
        for Looked { range, mark } in looked {
            let Some(look) = self.looks.mark_looks.get(&mark.name) else {
                continue;
            };
            let start = layout.layout_offset(range.start, 0);
            let end = layout.layout_offset(range.end, 0);
            let rows = mark_rows(layout, start..end);
            let mut strokes = Vec::new();
            if look.has_strokes() && layout.renderer.is_none() {
                let ranges: Vec<RangeRow> =
                    rows.iter().map(|row| layout.block_range_row(row)).collect();
                let inked = Inked::of_mark(&self.theme, doc, &mark);
                look.strokes(&ranges, &inked, (&self.typography, &gaps), &mut strokes);
            }
            let shadow = look.shadow(&Inked::of_mark(&self.theme, doc, &mark));
            out.push(MarkedRun {
                shadow: shadow.map(|shadow| (char_bytes(&layout.text, start..end), shadow)),
                mark,
                range,
                rows,
                strokes,
            });
        }
        out
    }

    fn hidden_block_layout(
        &mut self,
        doc: &Document,
        index: usize,
        (block, width): (Block, f32),
        style: BlockStyle,
        hiding: BlockHiding,
        shaper: &dyn Shaper,
    ) -> BlockLayout {
        let runs = doc.block_runs(index).unwrap_or_default();
        let mut text = String::new();
        let mut styled = Vec::with_capacity(runs.len());
        for run in runs.iter() {
            text.push_str(&run.text);
            styled.push(styled_run(
                run.text.len(),
                &run.formatting,
                &self.typography,
            ));
        }
        let metrics = shaper.line_metrics(style.font_size, style.bold, style.mono);
        self.generation += 1;
        self.tally.layouts_performed += 1;
        BlockLayout {
            block,
            char_count: text.chars().count(),
            text,
            style,
            runs: styled,
            decorations: Vec::new(),
            background: None,
            renderer: None,
            atoms: Vec::new(),
            atom_bytes: AtomByteMap::default(),
            fragments: Vec::new(),
            paint: Vec::new(),
            marker: None,
            text_x: style.indent,
            text_y: 0.0,
            text_width: (width - style.indent - style.inset_right).max(1.0),
            height: hidden_height(&hiding),
            width,
            ascent: metrics.ascent,
            descent: metrics.descent,
            fonts: Vec::new(),
            generation: self.generation,
            key: self.slots[index].key,
            hiding,
            placeholders: Vec::new(),
            tokens: Vec::new(),
            drawn: Vec::new(),
            marked: Vec::new(),
            parts: Vec::new(),
            first_line_indent: 0.0,
            hanging_indent: 0.0,
            opening: 0.0,
            paint_lefts: Vec::new(),
            visual: bidi::Visual::default(),
        }
    }

    fn ask_tokens(
        &self,
        doc: &Document,
        start: usize,
        token_runs: &[(usize, InstanceId, TokenRole)],
        style: &BlockStyle,
        shaper: Option<&dyn Shaper>,
    ) -> Vec<LaidOutToken> {
        struct Asked {
            open: (f32, Slack, Option<String>, bool),
            close: (f32, Slack, Option<String>, bool),
            shows_caret_inside: bool,
            wrap_inside: bool,
            node: Range<usize>,
            attrs: Option<Rc<BTreeMap<String, AttrValue>>>,
        }
        let mut asked: HashMap<InstanceId, Asked> = HashMap::new();
        let mut out = Vec::with_capacity(token_runs.len());
        for (offset, id, role) in token_runs {
            let paired = doc
                .inline_token_at(start + offset)
                .is_some_and(|token| token.paired);
            let node = if paired { doc.inline(id) } else { None };
            let Some(node) = node else {
                out.push(LaidOutToken {
                    offset: *offset,
                    id: id.clone(),
                    role: *role,
                    node: None,
                    asked: 0.0,
                    unit: 0.0,
                    placeholders: 0,
                    slack: Slack::default(),
                    wrap_inside: true,
                    break_after: false,
                    invisible_stop: false,
                    boundary: TokenBoundary::default(),
                    text: None,
                    needs_caret_look: false,
                    attrs: None,
                });
                continue;
            };
            let answer = asked.entry(id.clone()).or_insert_with(|| {
                let span = node.open - start..node.close + 1 - start;
                let Some(view) = self.registry.inline_views.get(id.family()) else {
                    return Asked {
                        open: (0.0, Slack::default(), None, false),
                        close: (0.0, Slack::default(), None, false),
                        shows_caret_inside: false,
                        wrap_inside: true,
                        node: span,
                        attrs: None,
                    };
                };
                let attrs = Rc::new(doc.inline_attrs(id));
                let children = doc.inline_children(&node);
                let parent = node.parent.as_ref().and_then(|parent| doc.inline(parent));
                let siblings = parent.map_or_else(Vec::new, |parent| doc.inline_children(&parent));
                let index_in_parent = siblings.iter().position(
                    |child| matches!(child, crate::model::InlineChild::Inline(r) if r.id == *id),
                );
                let info = InlineNodeInfo {
                    kind: InlineKind::Container(&node),
                    family: id.family(),
                    id,
                    attrs: attrs.as_ref(),
                    children: &children,
                    siblings: &siblings,
                    index_in_parent,
                    style: *style,
                    typography: &self.typography,
                };
                let width = |role| {
                    let Some(shaper) = shaper else {
                        return 0.0;
                    };
                    let w = view.token_width(&info, role, &ShaperText(shaper));
                    if w > 0.0 { w } else { 0.0 }
                };
                let token = |role| {
                    (
                        width(role),
                        view.slack(&info, role),
                        view.token_text(&info, role),
                        view.break_after(&info, role),
                    )
                };
                let (shows_caret_inside, wrap_inside) =
                    (view.shows_caret_inside(&info), view.wrap_inside(&info));
                Asked {
                    open: token(TokenRole::Open),
                    close: token(TokenRole::Close),
                    shows_caret_inside,
                    wrap_inside,
                    node: span,
                    attrs: Some(attrs.clone()),
                }
            });
            let (width, slack, text, break_after) = match role {
                TokenRole::Open => answer.open.clone(),
                TokenRole::Close => answer.close.clone(),
            };
            let costs_a_press = crate::view::inline::token_costs_a_press(doc, start + offset);
            out.push(LaidOutToken {
                offset: *offset,
                id: id.clone(),
                role: *role,
                node: Some(answer.node.clone()),
                asked: width,
                unit: 0.0,
                placeholders: 0,
                slack,
                wrap_inside: answer.wrap_inside,
                break_after,
                invisible_stop: !answer.shows_caret_inside && costs_a_press,
                needs_caret_look: answer.shows_caret_inside && costs_a_press,
                boundary: doc
                    .schema()
                    .inline(id.family())
                    .map_or_else(TokenBoundary::default, |spec| spec.boundary(*role)),
                text,
                attrs: answer.attrs.clone(),
            });
        }
        out
    }

    fn report_invisible_stops(&mut self, tokens: &[LaidOutToken]) {
        for token in tokens.iter().filter(|token| token.invisible_stop) {
            self.tally.invisible_stops += 1;
            #[cfg(debug_assertions)]
            if self
                .tally
                .invisible_reported
                .insert((token.id.family().to_owned(), token.role))
            {
                eprintln!(
                    "proseframe: invisible stop: the {} token of `{}` nodes ({}) has no room \
                     and its view shows no change with the caret inside, so a press that \
                     crosses it shows nothing; give it room \
                     (InlineNodeView::token_width) or show the caret inside \
                     (InlineNodeView::shows_caret_inside)",
                    token.role.as_str(),
                    token.id.family(),
                    token.id,
                );
            }
        }
    }

    pub(crate) fn report_unseen_caret_look(&mut self, block: usize, id: &InstanceId) {
        let Some(layout) = self.slots.get(block).and_then(|slot| slot.layout.clone()) else {
            return;
        };
        for token in layout
            .tokens
            .iter()
            .filter(|token| &token.id == id && token.needs_caret_look)
        {
            self.tally.invisible_stops += 1;
            #[cfg(debug_assertions)]
            if self
                .tally
                .invisible_reported
                .insert((token.id.family().to_owned(), token.role))
            {
                eprintln!(
                    "proseframe: invisible stop: the {} token of `{}` nodes ({}) has no room, \
                     and its view, which says it shows the caret inside \
                     (InlineNodeView::shows_caret_inside), drew the same with the caret \
                     inside as outside, so a press that crosses it shows nothing",
                    token.role.as_str(),
                    token.id.family(),
                    token.id,
                );
            }
        }
    }

    fn shape_with_atoms(
        &self,
        input: Substitution<'_>,
        index: usize,
        style: &BlockStyle,
        (wrap_width, indent, setting): (f32, Indent, aligned::Setting),
        shaper: &dyn Shaper,
    ) -> Substituted {
        let Substitution {
            text,
            runs,
            mut atoms,
            hiding,
            mut tokens,
            drawn,
            cuts,
            recased,
        } = input;
        let drawn_before = |laid: usize| -> usize {
            drawn
                .iter()
                .filter(|run| run.start + run.len <= laid)
                .map(|run| run.len)
                .sum()
        };
        let placeholder = ATOM_PLACEHOLDER.to_string();
        let unit_of = |run: &StyledRun| {
            let unspaced = StyledRun {
                letter_spacing: 0.0,
                ..*run
            };
            shaper
                .measure_run_text(
                    &placeholder,
                    style.font_size,
                    &unspaced,
                    style.bold,
                    style.mono,
                )
                .max(0.001)
        };
        let run_at = run_covering(text, runs);
        #[expect(
            clippy::cast_sign_loss,
            reason = "a float cast saturates: a negative width is 0"
        )]
        let max_placeholders = |unit: f32| ((wrap_width / unit).floor() as usize).max(1);
        for atom in &mut atoms {
            let unit = unit_of(&run_at(atom.offset));
            let max_placeholders = max_placeholders(unit);
            let default_width = shaper
                .shape_label(
                    &atom.text,
                    Some(&self.typography.family),
                    style.font_size * self.typography.chip.text_scale,
                    self.theme.text,
                )
                .width
                + 2.0 * self.typography.chip.padding_x;
            let info = AtomInfo {
                block: index,
                offset: atom.offset - drawn_before(atom.offset),
                family: atom.id.family(),
                id: &atom.id,
                meta: &atom.meta,
                text: &atom.text,
                style: *style,
                default_width,
                requested_width: default_width,
                selected: false,
                typography: &self.typography,
            };
            let view = self.atom_view(atom.id.family());
            let width = match &view {
                Some(view) => {
                    let node = InlineNodeInfo {
                        kind: InlineKind::Atom(info),
                        family: atom.id.family(),
                        id: &atom.id,
                        attrs: &NO_ATTRS,
                        children: &[],
                        siblings: &[],
                        index_in_parent: None,
                        style: *style,
                        typography: &self.typography,
                    };
                    let w = view.token_width(
                        &node,
                        TokenRole::Open,
                        &crate::view::extension::ShaperText(shaper),
                    );
                    if w > 0.0 { w } else { 0.0 }
                }
                None => default_width,
            };
            atom.renderer = self
                .registry
                .inline_renderers
                .get(atom.id.family())
                .cloned();
            atom.view = view;
            atom.default_width = default_width;
            atom.requested_width = width;
            #[expect(
                clippy::cast_sign_loss,
                reason = "a float cast saturates: a negative width is 0"
            )]
            let placeholders = (width / unit).round() as usize;
            atom.placeholders = placeholders.clamp(1, max_placeholders);
        }
        let placeholders: Vec<LaidOutPlaceholder> = hiding
            .inline
            .iter()
            .map(|(offset, placeholder)| {
                let unit = unit_of(&run_at(*offset));
                #[expect(
                    clippy::cast_sign_loss,
                    reason = "a float cast saturates: a negative width is 0"
                )]
                let n = (placeholder.extent() / unit).round() as usize;
                let span = hiding
                    .spans
                    .iter()
                    .find(|span| span.start == *offset)
                    .cloned()
                    .unwrap_or(*offset..*offset + 1);
                LaidOutPlaceholder {
                    offset: *offset,
                    span,
                    placeholder: placeholder.clone(),
                    placeholders: n.min(max_placeholders(unit)),
                }
            })
            .collect();
        for token in &mut tokens {
            let unit = unit_of(&run_at(token.offset));
            token.unit = unit;
            if token.paired() {
                token.placeholders = crate::view::inline::placeholders_for(
                    token.asked,
                    unit,
                    max_placeholders(unit),
                );
            }
            token.invisible_stop &= token.placeholders == 0;
            token.needs_caret_look &= token.placeholders == 0;
            token.break_after &= token.placeholders > 0;
        }

        let atom_at: HashMap<usize, usize> = atoms
            .iter()
            .map(|atom| (atom.offset, atom.placeholders))
            .collect();
        let token_at: HashMap<usize, usize> = tokens
            .iter()
            .map(|token| (token.offset, token.placeholders))
            .collect();
        let placeholder_at: HashMap<usize, usize> = placeholders
            .iter()
            .map(|p| (p.offset, p.placeholders))
            .collect();
        let width_of = |i: usize, ch: char| -> Option<usize> {
            if hiding.hides(i) {
                return Some(placeholder_at.get(&i).copied().unwrap_or(0));
            }
            if ch == hyphenated::SOFT_HYPHEN {
                return Some(0);
            }
            if ch != SENTINEL {
                return None;
            }
            atom_at.get(&i).or_else(|| token_at.get(&i)).copied()
        };
        let breaking: std::collections::HashSet<usize> = tokens
            .iter()
            .filter(|token| token.break_after)
            .map(|token| token.offset)
            .collect();
        let ends_in_space = |i: usize| !hiding.hides(i) && breaking.contains(&i);
        let room_bytes = |i: usize, n: usize| {
            let space = if n > 0 && ends_in_space(i) {
                ATOM_PLACEHOLDER.len_utf8() - ' '.len_utf8()
            } else {
                0
            };
            n * ATOM_PLACEHOLDER.len_utf8() - space
        };

        let mut substituted = String::with_capacity(text.len());
        let mut sub_of_real: Vec<usize> = Vec::with_capacity(text.chars().count() + 1);
        let mut sub_index = 0;
        let mut atom_bytes = AtomByteMap::default();
        let mut real_byte = 0usize;
        let mut no_break: Vec<Range<usize>> =
            Vec::with_capacity(atoms.len() + placeholders.len() + tokens.len());
        let mut sub_byte_of_real: Vec<usize> = Vec::new();
        let mut soft: Vec<usize> = Vec::new();
        let recased_at: HashMap<usize, &str> = recased
            .iter()
            .map(|(at, shown)| (*at, shown.as_str()))
            .collect();
        let mut glued: Vec<Range<usize>> = Vec::new();
        for (i, ch) in text.chars().enumerate() {
            sub_of_real.push(sub_index);
            if ch == hyphenated::SOFT_HYPHEN && !hiding.hides(i) {
                soft.push(substituted.len());
            }
            if !tokens.is_empty() {
                sub_byte_of_real.push(substituted.len());
            }
            match width_of(i, ch) {
                Some(n) => {
                    let from = substituted.len();
                    let space = n > 0 && ends_in_space(i);
                    for k in 0..n {
                        atom_bytes.push(substituted.len(), None);
                        substituted.push(if space && k + 1 == n {
                            ' '
                        } else {
                            ATOM_PLACEHOLDER
                        });
                    }
                    let glue_end = substituted.len() - usize::from(space);
                    if glue_end > from {
                        no_break.push(from..glue_end);
                    }
                    sub_index += n;
                }
                None => {
                    let mut one = [0u8; 4];
                    let shown: &str = match recased_at.get(&i) {
                        Some(shown) => shown,
                        None => ch.encode_utf8(&mut one),
                    };
                    let from = substituted.len();
                    for shown_ch in shown.chars() {
                        atom_bytes.push(substituted.len(), Some(real_byte));
                        substituted.push(shown_ch);
                        sub_index += 1;
                    }
                    if shown.chars().nth(1).is_some() {
                        no_break.push(from..substituted.len());
                        glued.push(from..substituted.len());
                    }
                }
            }
            real_byte += ch.len_utf8();
        }
        sub_of_real.push(sub_index);
        if !tokens.is_empty() {
            sub_byte_of_real.push(substituted.len());
            no_break = token_glue(text, hiding, &tokens, &sub_byte_of_real, no_break);
        }
        let mut sub_runs = Vec::with_capacity(runs.len());
        let mut byte = 0usize;
        let mut chars = 0usize;
        for run in runs {
            let end = (byte + run.len).min(text.len());
            let piece = text.get(byte..end).unwrap_or("");
            let mut len = 0usize;
            for (k, ch) in piece.chars().enumerate() {
                len += match width_of(chars + k, ch) {
                    Some(n) => room_bytes(chars + k, n),
                    None => recased_at
                        .get(&(chars + k))
                        .map_or(ch.len_utf8(), |s| s.len()),
                };
            }
            chars += piece.chars().count();
            byte = end;
            if len == 0 && run.len > 0 {
                continue;
            }
            sub_runs.push(StyledRun { len, ..*run });
        }

        let sub_runs = spaced::word_spaced(
            &substituted,
            &sub_runs,
            style.spacing.word_at(style.font_size),
            |byte| atom_bytes.real_byte(byte).is_none(),
            true,
        );
        let sub_cuts: Vec<usize> = cuts.iter().map(|&cut| sub_of_real[cut]).collect();
        let Parts {
            mut shaped,
            first_rows,
            lefts,
            visual,
            opening,
        } = shape_parts(
            shaper,
            &ShapeRequest {
                text: &substituted,
                runs: &sub_runs,
                font_size: style.font_size,
                line_height: style.line_height,
                bold: style.bold,
                mono: style.mono,
                ink: self.theme.text,
                marks: self.theme.marks(),
                wrap_width,
                scale: self.scale,
                direction: crate::model::TextDirection::Auto,
                no_break: &no_break,
            },
            &sub_cuts,
            (indent, setting.with_soft(&soft, &glued)),
        );
        let violations = crate::view::shaper::no_break_violations(&shaped, &no_break);
        shaped.fragments = real_fragments(&shaped.fragments, text, &sub_of_real);
        let mut visual = bidi::real_rows(visual, &shaped.fragments, &sub_of_real);
        if !soft.is_empty() {
            hyphenated::end_rows_with_soft_hyphens(&mut shaped.fragments, text);
            bidi::retile(&mut visual, &shaped.fragments);
        }
        Substituted {
            shaped,
            atoms,
            atom_bytes,
            placeholders,
            tokens,
            violations,
            first_rows,
            lefts,
            visual,
            opening,
        }
    }

    /// Lay out every block intersecting `viewport` grown by `overscan` on
    /// both sides that has no current layout.
    pub fn layout_visible(
        &mut self,
        doc: &Document,
        viewport: Range<f32>,
        overscan: f32,
        shaper: &dyn Shaper,
    ) -> LayoutPass {
        let mut pass = LayoutPass::default();
        if self.slots.is_empty() {
            return pass;
        }
        self.ensure_nodes(doc, shaper);
        self.ensure_gaps(doc, shaper);
        let violations_before = self.tally.no_break_violations;
        let start = viewport.start - overscan;
        let limit = viewport.end + overscan;
        for _ in 0..ASK_IN_VIEW_ROUNDS {
            let blocks = self.blocks_in_band(start, limit);
            if !self.ask_left_in(doc, blocks) {
                break;
            }
        }
        let mut item = self.item_at_y(start);
        pass.first_block = match self.walk.stack[item] {
            StackItem::Block(index) => index,
            StackItem::Table(t) => self.tables[t]
                .cells
                .iter()
                .find_map(|c| c.first_block())
                .unwrap_or(0),
        };
        let mut end_block = pass.first_block;
        while item < self.walk.stack.len() {
            self.ensure_places();
            if self.walk.stack_y[item] >= limit {
                break;
            }
            match self.walk.stack[item] {
                StackItem::Block(index) => {
                    if self.slots[index].layout.is_none() {
                        self.ensure_block(doc, index, shaper);
                        pass.blocks_laid_out += 1;
                    }
                    end_block = index + 1;
                }
                StackItem::Table(t) => {
                    let cells = std::mem::take(&mut self.tables[t].cells);
                    let top = self.tables[t].y;
                    let row_y = self.tables[t].row_y.clone();
                    for cell in &cells {
                        let Some(cell_top) = row_y.get(cell.rect.top) else {
                            continue;
                        };
                        let Some(cell_bottom) = row_y.get(cell.rect.bottom) else {
                            continue;
                        };
                        if top + cell_bottom < start || top + cell_top >= limit {
                            continue;
                        }
                        for &index in &cell.blocks {
                            if self.slots[index].layout.is_none() {
                                self.ensure_block(doc, index, shaper);
                                pass.blocks_laid_out += 1;
                            }
                            end_block = end_block.max(index + 1);
                        }
                    }
                    self.tables[t].cells = cells;
                }
            }
            item += 1;
        }
        pass.end_block = end_block;
        pass.no_break_violations = self.tally.no_break_violations - violations_before;
        self.in_view = Some(pass.first_block..end_block);
        pass
    }

    fn blocks_in_band(&mut self, start: f32, limit: f32) -> Range<usize> {
        if self.walk.stack.is_empty() {
            return 0..0;
        }
        let mut item = self.item_at_y(start);
        let mut first = None;
        let mut end = 0;
        while item < self.walk.stack.len() && self.walk.stack_y[item] < limit {
            let blocks = match self.walk.stack[item] {
                StackItem::Block(index) => index..index + 1,
                StackItem::Table(t) => {
                    let cells = &self.tables[t].cells;
                    let lo = cells.iter().filter_map(|c| c.blocks.first().copied()).min();
                    let hi = cells.iter().filter_map(|c| c.blocks.last().copied()).max();
                    match (lo, hi) {
                        (Some(lo), Some(hi)) => lo..hi + 1,
                        _ => 0..0,
                    }
                }
            };
            if !blocks.is_empty() {
                first.get_or_insert(blocks.start);
                end = end.max(blocks.end);
            }
            item += 1;
        }
        first.map_or(0..0, |first| first..end)
    }

    /// Lay out every block that has no current layout.
    pub fn layout_all(&mut self, doc: &Document, shaper: &dyn Shaper) -> usize {
        self.ask_every_block_left(doc);
        self.ensure_nodes(doc, shaper);
        self.ensure_gaps(doc, shaper);
        let mut n = 0;
        for i in 0..self.slots.len() {
            if self.slots[i].layout.is_none() {
                self.ensure_block(doc, i, shaper);
                n += 1;
            }
        }
        n
    }

    /// The blocks intersecting `viewport` that have a layout, with their
    /// tops.
    pub fn laid_out_blocks_in(
        &mut self,
        viewport: Range<f32>,
    ) -> Vec<(usize, f32, Rc<BlockLayout>)> {
        self.laid_out_places_in(viewport)
            .into_iter()
            .map(|(index, place, layout)| (index, place.y, layout))
            .collect()
    }

    /// The blocks intersecting `viewport` that have a layout, with the
    /// whole placement: a table's cells are not at x 0, so a caller that
    /// paints or measures them needs the left edge too.
    pub fn laid_out_places_in(
        &mut self,
        viewport: Range<f32>,
    ) -> Vec<(usize, Place, Rc<BlockLayout>)> {
        self.ensure_places();
        let mut out: Vec<(usize, Place, Rc<BlockLayout>)> = Vec::new();
        if self.walk.stack.is_empty() {
            return out;
        }
        let first = self.item_at_y(viewport.start);
        for item in first..self.walk.stack.len() {
            if self.walk.stack_y[item] >= viewport.end {
                break;
            }
            match self.walk.stack[item] {
                StackItem::Block(index) => {
                    let slot = &self.slots[index];
                    if (slot.hiding.whole && slot.hiding.band.is_none()) || slot.collapsed {
                        continue;
                    }
                    if let Some(layout) = &slot.layout {
                        out.push((index, slot.place, layout.clone()));
                    }
                }
                StackItem::Table(t) => {
                    let table = &self.tables[t];
                    if table.hidden || self.table_collapsed.get(t).copied().unwrap_or(false) {
                        continue;
                    }
                    for cell in &table.cells {
                        let Some(cell_top) = table.row_y.get(cell.rect.top) else {
                            continue;
                        };
                        if table.y + cell_top >= viewport.end {
                            continue;
                        }
                        for &index in &cell.blocks {
                            let slot = &self.slots[index];
                            if slot.place.y + slot.height < viewport.start {
                                continue;
                            }
                            if let Some(layout) = &slot.layout {
                                out.push((index, slot.place, layout.clone()));
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// The placeholders of the blocks already laid out that meet
    /// `viewport` (document-space y), measuring nothing: what a frame
    /// hands the extensions ([`crate::extension::frame::Prepared::placeholders`],
    /// [`crate::extension::Host::placeholders`]). Room of no width
    /// is not here.
    pub fn placeholders_in(&mut self, viewport: Range<f32>) -> Vec<PlaceholderBox> {
        if self.hide.hidden.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let hidden = self.hide.hidden.clone();
        let run_of = |anchor: crate::engine::hidden::PlaceholderAnchor| {
            hidden
                .placeholders()
                .find(|shown| shown.anchor == anchor)
                .map(|shown| shown.range)
        };
        for (index, place, layout) in self.laid_out_places_in(viewport) {
            if layout.hiding.whole {
                let Some(band) = &layout.hiding.band else {
                    continue;
                };
                let anchor = crate::engine::hidden::PlaceholderAnchor::Block(index);
                if let Some(range) = run_of(anchor)
                    && layout.height > 0.0
                {
                    out.push(PlaceholderBox {
                        rect: Rect::new(place.x, place.y, place.width, layout.height),
                        range,
                        block: index,
                        band: true,
                        placeholder: band.clone(),
                    });
                }
                continue;
            }
            let start = self.block_start(index) + 1;
            for laid in &layout.placeholders {
                if laid.placeholders == 0 {
                    continue;
                }
                let Some((row, x0, x1)) = layout.atom_box(laid.offset) else {
                    continue;
                };
                let anchor = crate::engine::hidden::PlaceholderAnchor::Inline(
                    start + layout.block_offset(laid.offset).0,
                );
                let Some(range) = run_of(anchor) else {
                    continue;
                };
                out.push(PlaceholderBox {
                    rect: Rect::new(
                        place.x + layout.text_x + x0,
                        place.y + layout.text_y + layout.row_top(row),
                        x1 - x0,
                        layout.style.line_height,
                    ),
                    range,
                    block: index,
                    band: false,
                    placeholder: laid.placeholder.clone(),
                });
            }
        }
        out
    }

    /// The header rooms of the parts of the blocks already laid out that
    /// meet `viewport` (document-space y), measuring nothing
    /// ([`crate::extension::Host::headers`]). Room of no height is not
    /// here.
    pub fn headers_in(&mut self, viewport: Range<f32>) -> Vec<HeaderBox> {
        if self.registry.block_parts.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (index, place, layout) in self.laid_out_places_in(viewport.clone()) {
            let start = self.block_start(index) + 1;
            for part in &layout.parts {
                let rect = part.header.translated(place.x, place.y);
                if rect.height <= 0.0 || rect.bottom() < viewport.start || rect.y > viewport.end {
                    continue;
                }
                out.push(HeaderBox {
                    rect,
                    block: index,
                    position: start + layout.block_offset(part.offset).0,
                    key: part.key,
                });
            }
        }
        out
    }

    /// Total rows over every measured block.
    pub fn measured_rows(&self) -> usize {
        self.slots
            .iter()
            .filter_map(|s| s.layout.as_ref())
            .map(|l| l.rows())
            .sum()
    }

    /// Locate a position as (block, character offset), treating a block
    /// marker (`pos > 0`) as the end of the previous block.
    pub fn locate_position(&self, pos: usize) -> (usize, usize) {
        if self.slots.is_empty() {
            return (0, 0);
        }
        self.locate(pos)
    }

    fn locate(&self, pos: usize) -> (usize, usize) {
        let block = self.block_at_position(pos);
        let start = self.block_start(block);
        if pos == start && block > 0 {
            let prev = &self.slots[block - 1];
            return (block - 1, prev.chars);
        }
        let offset = pos.saturating_sub(start + 1).min(self.slots[block].chars);
        (block, offset)
    }

    /// The caret rectangle for a position. See the module docs.
    pub fn bounds_for_position(&mut self, doc: &Document, pos: usize, shaper: &dyn Shaper) -> Rect {
        if self.slots.is_empty() {
            return Rect::default();
        }
        let (block, offset) = self.locate(pos);
        let layout = self.ensure_block(doc, block, shaper);
        let place = self.block_place(block);
        let (row, x) = layout.caret(layout.layout_offset(offset, 0));
        Rect::new(
            place.x + layout.text_x + x,
            place.y + layout.text_y + layout.row_top(row),
            0.0,
            layout.style.line_height,
        )
    }

    /// The room the boundary token at `pos` was given and the part of it
    /// its chrome takes, in document space, a row tall
    /// ([`crate::extension::inline`]); `None` when no token is laid out there
    /// (no token at all, or a hidden one). Lays the block out if it has
    /// no layout.
    pub fn token_room(
        &mut self,
        doc: &Document,
        pos: usize,
        shaper: &dyn Shaper,
    ) -> Option<TokenRoom> {
        if self.slots.is_empty() {
            return None;
        }
        let block = self.block_at_position(pos);
        let offset = pos.checked_sub(self.block_start(block) + 1)?;
        let layout = self.ensure_block(doc, block, shaper);
        let offset = layout.laid_char(offset);
        let token = layout.token(offset)?;
        let (row, x0, x1) = layout.atom_box(offset)?;
        let (c0, c1) = token.chrome_in(x0, x1);
        let place = self.block_place(block);
        let left = place.x + layout.text_x;
        let top = place.y + layout.text_y + layout.row_top(row);
        let height = layout.style.line_height;
        Some(TokenRoom {
            pos,
            id: token.id.clone(),
            role: token.role,
            block,
            room: Rect::new(left + x0, top, x1 - x0, height),
            chrome: Rect::new(left + c0, top, c1 - c0, height),
            asked: token.asked,
        })
    }

    /// Hit test a document-space point. See the module docs.
    ///
    /// The position [`Self::hit_test`] answers, without the affinity.
    pub fn position_for_point(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> usize {
        self.hit_test(doc, x, y, shaper).0
    }

    /// Selection rectangles for a range. See the module docs.
    pub fn rects_for_range(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
    ) -> Vec<Rect> {
        self.row_rects(doc, range, shaper, Measure::LayingOut)
    }

    /// [`Self::rects_for_range`] over the blocks that are **already
    /// laid out**, measuring none.
    ///
    /// What a range decoration is drawn from. A decorator runs at the
    /// end of a prepaint, after the exposed blocks, the document height
    /// and the caret have all been computed from the block tops as they
    /// stood; shaping another block there can change its height, which
    /// moves every top after it and leaves the frame drawing its text in
    /// one place and its decoration in another. A block off screen has
    /// almost always been laid out already (a layout outlives the scroll
    /// that made it), and one that has not is off screen, so what is
    /// given up is a row nobody can see.
    pub fn laid_out_rects_for_range(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
    ) -> Vec<Rect> {
        self.row_rects(doc, range, shaper, Measure::AlreadyLaidOut)
    }

    /// The rows of a range, one per visual row, with their baselines and
    /// metrics ([`RangeRow`]). Blocks are laid out on demand.
    pub fn range_rows(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
    ) -> Vec<RangeRow> {
        self.range_rows_of(doc, range, shaper, Measure::LayingOut)
    }

    /// [`Self::range_rows`] over the blocks that are **already laid
    /// out**, measuring none: what the frame hands the extensions at
    /// paint time, for the reason [`Self::laid_out_rects_for_range`]
    /// gives.
    pub fn laid_out_range_rows(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
    ) -> Vec<RangeRow> {
        self.range_rows_of(doc, range, shaper, Measure::AlreadyLaidOut)
    }

    fn range_rows_of(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
        measure: Measure,
    ) -> Vec<RangeRow> {
        let mut rows: Vec<RangeRow> = Vec::new();
        self.for_each_row_span_of(
            doc,
            range,
            shaper,
            (measure, Breaks::Skipped),
            |block, layout, place, frag, x0, x1| {
                let row = RowRef {
                    block,
                    row: frag.row,
                };
                let top = place.y + layout.text_y + layout.row_top(frag.row);
                let x = place.x + layout.text_x + x0;
                let width = x1 - x0;
                if let Some(last) = rows.last_mut()
                    && last.row == row
                    && (layout.visual.row(frag.row).is_empty()
                        || (x - last.line.right()).abs() <= 0.01
                        || (x + width - last.line.x).abs() <= 0.01)
                {
                    let left = last.line.x.min(x);
                    let right = last.line.right().max(x + width);
                    for rect in [&mut last.line, &mut last.ink] {
                        rect.x = left;
                        rect.width = right - left;
                    }
                    return;
                }
                rows.push(RangeRow {
                    row,
                    line: Rect::new(x, top, width, layout.style.line_height),
                    ink: Rect::new(
                        x,
                        top + layout.glyph_box_top(),
                        width,
                        layout.glyph_box_height(),
                    ),
                    baseline: layout.baseline_from_text_top(place.y + layout.text_y, frag.row),
                    ascent: layout.ascent,
                    descent: layout.descent,
                    font_size: layout.style.font_size,
                });
            },
        );
        rows
    }

    fn row_rects(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
        measure: Measure,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        self.for_each_row_span_of(
            doc,
            range,
            shaper,
            (measure, Breaks::Boxed),
            |_, layout, place, frag, x0, x1| {
                rects.push(Rect::new(
                    place.x + layout.text_x + x0,
                    place.y + layout.text_y + layout.row_top(frag.row),
                    x1 - x0,
                    layout.style.line_height,
                ));
            },
        );
        rects
    }

    fn for_each_row_span(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
        f: impl FnMut(usize, &BlockLayout, Place, &LineFragment, f32, f32),
    ) {
        self.for_each_row_span_of(doc, range, shaper, (Measure::LayingOut, Breaks::Skipped), f);
    }

    fn for_each_row_span_of(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
        how: (Measure, Breaks),
        f: impl FnMut(usize, &BlockLayout, Place, &LineFragment, f32, f32),
    ) {
        let (a, b) = if range.start <= range.end {
            (range.start, range.end)
        } else {
            (range.end, range.start)
        };
        if a >= b {
            return;
        }
        self.for_each_end_span(
            doc,
            (TextEnd::new(a, usize::MAX), TextEnd::at(b)),
            shaper,
            how,
            f,
        );
    }

    fn for_each_end_span(
        &mut self,
        doc: &Document,
        ends: (TextEnd, TextEnd),
        shaper: &dyn Shaper,
        (measure, breaks): (Measure, Breaks),
        mut f: impl FnMut(usize, &BlockLayout, Place, &LineFragment, f32, f32),
    ) {
        let (a, b) = if ends.0 <= ends.1 {
            ends
        } else {
            (ends.1, ends.0)
        };
        if a >= b || self.slots.is_empty() {
            return;
        }
        let first = self.block_at_position(a.pos.saturating_sub(1));
        let last = self.block_at_position(b.pos.saturating_sub(1));
        for block in first..=last.min(self.slots.len() - 1) {
            if self.slots[block].collapsed {
                continue;
            }
            let (start, chars) = (self.block_start(block), self.slots[block].chars);
            let text_start = start + 1;
            let text_end = text_start + chars;
            let sa = a.pos.clamp(text_start, text_end) - text_start;
            let sb = b.pos.clamp(text_start, text_end) - text_start;
            let ia = if a.pos < text_start { 0 } else { a.inner };
            let ib = if b.pos > text_end {
                usize::MAX
            } else {
                b.inner
            };
            if sa > sb {
                continue;
            }
            let ends_past = breaks == Breaks::Boxed
                && a.pos <= text_end
                && b.pos > text_end
                && block + 1 < self.slots.len()
                && self.slots[block].cell.is_none();
            if sa == sb && !ends_past {
                let held = self.slots[block]
                    .drawn
                    .iter()
                    .find(|(at, _)| *at == sa)
                    .is_some_and(|(_, run)| ib.min(run.len()) > ia.min(run.len()));
                if !held {
                    continue;
                }
            }
            let layout = match measure {
                Measure::LayingOut => self.ensure_block(doc, block, shaper),
                Measure::AlreadyLaidOut => match self.slots[block].layout.as_ref() {
                    Some(layout) => layout.clone(),
                    None => continue,
                },
            };
            let la = layout.layout_offset(sa, ia);
            let lb = layout.layout_offset(sb, ib);
            let ends_past = ends_past && layout.renderer.is_none();
            if la >= lb && !ends_past {
                continue;
            }
            let place = self.block_place(block);
            for frag in &layout.fragments {
                let fa = la.max(frag.char_range.start);
                let fb = lb.min(frag.char_range.end);
                let mut spans = if fa < fb && layout.shows_any(fa, fb) {
                    bidi::spans(frag, layout.visual.row(frag.row), fa..fb)
                } else {
                    Vec::new()
                };
                let end = frag.char_range.end;
                let broken = breaks == Breaks::Boxed
                    && if frag.hard_break {
                        la <= end && end < lb
                    } else {
                        ends_past && end == layout.char_count
                    };
                if broken {
                    break_box(&mut spans, frag, layout.visual.rtl, layout.style.font_size);
                }
                for (x0, x1) in spans {
                    f(block, &layout, place, frag, x0, x1);
                }
            }
        }
    }

    pub(crate) fn laid_out_rects_for_ends(
        &mut self,
        doc: &Document,
        from: TextEnd,
        to: TextEnd,
        shaper: &dyn Shaper,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        self.for_each_end_span(
            doc,
            (from, to),
            shaper,
            (Measure::AlreadyLaidOut, Breaks::Boxed),
            |_, layout, place, frag, x0, x1| {
                rects.push(Rect::new(
                    place.x + layout.text_x + x0,
                    place.y + layout.text_y + layout.row_top(frag.row),
                    x1 - x0,
                    layout.style.line_height,
                ));
            },
        );
        rects
    }

    /// Selection rectangles between two ends with offsets into the runs
    /// drawn at their positions ([`crate::engine::drawn`], either order):
    /// [`Self::rects_for_range`] for a selection, which holds a run whole
    /// when it runs from before the run to after it, its two ends at one
    /// position on either side of the run included.
    pub fn rects_for_ends(
        &mut self,
        doc: &Document,
        from: TextEnd,
        to: TextEnd,
        shaper: &dyn Shaper,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        self.for_each_end_span(
            doc,
            (from, to),
            shaper,
            (Measure::LayingOut, Breaks::Boxed),
            |_, layout, place, frag, x0, x1| {
                rects.push(Rect::new(
                    place.x + layout.text_x + x0,
                    place.y + layout.text_y + layout.row_top(frag.row),
                    x1 - x0,
                    layout.style.line_height,
                ));
            },
        );
        rects
    }

    /// Glyph-box-tall rectangles for a range, one per row holding at least
    /// one of its characters, with block metadata: what an extension
    /// that draws a shape around a range (an outline, a bracket) measures
    /// from. Rows are `ascent + descent` tall, centered in the line
    /// height; a range spanning blocks yields pieces per block, each with
    /// that block's edges; off-screen blocks are laid out on demand.
    pub fn glyph_rects_for_range(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
    ) -> Vec<GlyphRect> {
        let mut rects = Vec::new();
        self.for_each_row_span(doc, range, shaper, |block, layout, place, frag, x0, x1| {
            let block_left = place.x + layout.text_x;
            let block_right = place.x + layout.text_x + layout.text_width;
            let x = place.x + layout.text_x + x0;
            rects.push(GlyphRect {
                rect: Rect::new(
                    x,
                    place.y + layout.text_y + layout.row_top(frag.row) + layout.glyph_box_top(),
                    x1 - x0,
                    layout.glyph_box_height(),
                ),
                row: RowRef {
                    block,
                    row: frag.row,
                },
                block_left,
                block_right,
                first_line_left: if layout.visual.rtl {
                    block_left
                } else {
                    block_left + layout.first_line_indent
                },
                starts_block: x <= block_left + frag.xs.first().copied().unwrap_or(0.0) + 1.5,
            });
        });
        rects
    }

    /// The rows a range touches (rows holding at least one of its
    /// characters), in document order.
    pub fn rows_for_range(
        &mut self,
        doc: &Document,
        range: crate::model::Range,
        shaper: &dyn Shaper,
    ) -> Vec<RowRef> {
        let mut rows = Vec::new();
        self.for_each_row_span(doc, range, shaper, |block, _, _, frag, _, _| {
            rows.push(RowRef {
                block,
                row: frag.row,
            });
        });
        rows
    }

    /// The geometry of a block (laid out on demand). `None` past the end.
    pub fn block_geometry(
        &mut self,
        doc: &Document,
        index: usize,
        shaper: &dyn Shaper,
    ) -> Option<BlockGeometry> {
        if index >= self.slots.len() {
            return None;
        }
        let layout = self.ensure_block(doc, index, shaper);
        let place = self.block_place(index);
        Some(BlockGeometry {
            index,
            top: place.y,
            height: layout.height,
            left: place.x + layout.text_x,
            right: place.x + layout.text_x + layout.text_width,
            text_top: layout.text_y,
            rows: layout.rows(),
            line_height: layout.style.line_height,
            ascent: layout.ascent,
            descent: layout.descent,
        })
    }

    /// The face a font id refers to, from any measured block that used it.
    /// `None` for the monospace shaper or an unknown id.
    pub fn font_face(&self, id: FontId) -> Option<&FontFace> {
        self.slots
            .iter()
            .filter_map(|s| s.layout.as_ref())
            .flat_map(|l| l.fonts.iter())
            .find(|f| f.id == id)
    }

    /// One rectangle per row of a block. See the module docs.
    pub fn line_bounds_for_block(
        &mut self,
        doc: &Document,
        index: usize,
        shaper: &dyn Shaper,
    ) -> Vec<Rect> {
        if index >= self.slots.len() {
            return Vec::new();
        }
        let layout = self.ensure_block(doc, index, shaper);
        let place = self.block_place(index);
        let mut out: Vec<Rect> = layout
            .fragments
            .iter()
            .map(|frag| {
                Rect::new(
                    place.x + layout.text_x + frag.xs[0],
                    place.y + layout.text_y + layout.row_top(frag.row),
                    frag.width() - frag.xs[0],
                    layout.style.line_height,
                )
            })
            .collect();
        if out.is_empty() {
            out.push(Rect::new(
                place.x + layout.text_x,
                place.y + layout.text_y,
                0.0,
                layout.style.line_height,
            ));
        }
        out
    }

    /// The row a document-space point is **over**, or `None` when the
    /// point is not over the text at all.
    ///
    /// [`hit_test`](Self::hit_test) answers a different question and
    /// deliberately never fails: it maps every point in the plane to a
    /// position, clamping to the nearest row and to the nearest position
    /// on it. That is what a drag wants — a pointer dragged into the
    /// margin should keep growing the selection along the row's edge —
    /// and what a *hover* must not have, because it turns the margins
    /// beside the column into row edges: a point far to the left of the
    /// text resolves to the row's first character and one far to the
    /// right to the position after its last.
    ///
    /// The text region is, per block:
    ///
    /// - horizontally, the block's own text column
    ///   ([`BlockGeometry::left`] to [`BlockGeometry::right`]) grown by
    ///   `tolerance` on each side, so a point a hair outside a column
    ///   edge still counts (the caller picks the tolerance; a few pixels
    ///   is the usual choice);
    /// - vertically, the block's whole box (`top .. top + height`, the
    ///   gap below it included). Blocks tile the document, so the bands
    ///   tile it too: there is no dead gap between two rows of a block
    ///   nor between two blocks, and nothing above the first block's top
    ///   or below the last block's bottom is over text.
    ///
    /// Within a block the row is the one `hit_test` would pick, so a
    /// point in the block's leading gap is its first row and one in its
    /// trailing gap its last.
    pub fn row_at_point(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        tolerance: f32,
        shaper: &dyn Shaper,
    ) -> Option<RowRef> {
        if self.slots.is_empty() || !(0.0..self.total_height()).contains(&y) {
            return None;
        }
        let (block, layout, place, row) = self.row_under(doc, x, y, shaper);
        if layout.hiding.whole {
            return None;
        }
        let left = place.x + layout.text_x;
        if !(left - tolerance..=left + layout.text_width + tolerance).contains(&x) {
            return None;
        }
        Some(RowRef { block, row })
    }

    fn character_at_point(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> Option<(usize, Rc<BlockLayout>, usize)> {
        if self.slots.is_empty() || !(0.0..self.total_height()).contains(&y) {
            return None;
        }
        let (block, layout, place, row) = self.row_under(doc, x, y, shaper);
        if layout.hiding.whole {
            return None;
        }
        let top = place.y + layout.text_y + layout.row_top(row);
        if !(top..top + layout.style.line_height).contains(&y) {
            return None;
        }
        let frag = layout.fragment_at_row(row)?;
        let local = x - place.x - layout.text_x;
        let runs = layout.visual.row(row);
        let offset = if runs.is_empty() {
            let k = frag
                .xs
                .windows(2)
                .position(|cell| cell[0] <= local && local < cell[1])?;
            frag.char_range.start + k
        } else {
            frag.char_range.clone().find(|&c| {
                let (left, right) = bidi::char_edges(frag, runs, c);
                left <= local && local < right
            })?
        };
        Some((block, layout, offset))
    }

    pub(crate) fn token_press(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> Option<usize> {
        if self.registry.inline_views.is_empty() {
            return None;
        }
        let (block, layout, offset) = self.character_at_point(doc, x, y, shaper)?;
        let token = layout
            .token(offset)
            .filter(|token| token.paired() && token.placeholders > 0)?;
        let view = self.registry.inline_views.get(token.id.family())?.clone();
        let node = doc.inline(&token.id)?;
        let (row, x0, x1) = layout.atom_box(offset)?;
        let place = self.block_place(block);
        let room = Rect::new(
            place.x + layout.text_x + x0,
            place.y + layout.text_y + layout.row_top(row),
            x1 - x0,
            layout.style.line_height,
        );
        let facts = crate::view::inline::NodeFacts::of(doc, &node);
        let info = facts.info(&node, layout.style, &self.typography);
        let pos = self.block_start(block) + 1 + layout.block_offset(offset).0;
        let side = view.boundary_hit(&info, token.role, x, room);
        Some(match (token.role, side) {
            (TokenRole::Open, TokenSide::Outside) | (TokenRole::Close, TokenSide::Inside) => pos,
            (TokenRole::Open, TokenSide::Inside) | (TokenRole::Close, TokenSide::Outside) => {
                pos + 1
            }
        })
    }

    /// What a document-space point is on among the inline nodes
    /// ([`crate::extension::inline::InlineHit`]): the innermost inline container
    /// whose token or content cell holds it and the part of it, and the
    /// atom under it; an atom standing in no container on its own. `None`
    /// off every inline node. Lays the block out if it has no layout.
    pub fn inline_hit(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::inline::InlineHit> {
        let (block, layout, offset) = self.character_at_point(doc, x, y, shaper)?;
        let offset = layout.block_offset(offset).0;
        let pos = self.block_start(block) + 1 + offset;
        crate::view::inline::hit_at(doc, &layout, layout.laid_char(offset), pos)
    }

    /// [`Self::inline_hit`] by identity, with the part of every node around
    /// the innermost one ([`crate::extension::inline::InlineHover`]).
    pub fn inline_hover_at(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::inline::InlineHover> {
        let hit = self.inline_hit(doc, x, y, shaper)?;
        Some(crate::view::inline::hover_of(doc, &hit))
    }

    /// Where inline node `id` (an inline container, or an atom) is, in
    /// document space ([`crate::extension::inline::InlineGeometry`]); `None` when
    /// it is no node (a broken or missing instance) or its block is hidden
    /// whole. Lays its block out if it has no layout.
    pub fn inline_geometry(
        &mut self,
        doc: &Document,
        id: &InstanceId,
        shaper: &dyn Shaper,
    ) -> Option<crate::view::inline::InlineGeometry> {
        if self.slots.is_empty() {
            return None;
        }
        if let Some(node) = doc.inline(id) {
            let block = node.block;
            let layout = self.ensure_block(doc, block, shaper);
            if layout.hiding.whole {
                return None;
            }
            let place = self.block_place(block);
            let children = doc.inline_children(&node);
            return Some(crate::view::inline::container_geometry(
                &layout,
                block,
                (place.x, place.y),
                self.block_start(block) + 1,
                &node,
                &children,
            ));
        }
        let pos = doc.atom(id)?.range?.start;
        let block = self.block_at_position(pos);
        let offset = pos.checked_sub(self.block_start(block) + 1)?;
        let layout = self.ensure_block(doc, block, shaper);
        let offset = layout.laid_char(offset);
        let atom = layout.atoms.iter().find(|atom| atom.offset == offset)?;
        let (row, x0, x1) = layout.atom_box(offset)?;
        let place = self.block_place(block);
        let cell = Rect::new(
            place.x + layout.text_x + x0,
            place.y + layout.text_y + layout.row_top(row),
            (x1 - x0).max(0.0),
            layout.style.line_height,
        );
        Some(crate::view::inline::atom_geometry(
            &layout,
            block,
            (cell, row),
            (id, pos),
            atom.requested_width,
        ))
    }

    /// Hit test a point, reporting the affinity a click there implies:
    /// a click past the end of a soft-wrapped row keeps the caret on that
    /// row (upstream).
    pub fn hit_test(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> (usize, Affinity) {
        let (end, affinity) = self.hit_test_end(doc, x, y, shaper);
        (end.pos, affinity)
    }

    /// [`Self::hit_test`] with drawn runs ([`crate::engine::drawn`]): a
    /// point among a run's characters is at the run's position and the
    /// offset into it nearest the point (the engine moves a press to a
    /// stop: [`crate::engine::Command::MoveToEnd`]).
    pub fn hit_test_end(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> (TextEnd, Affinity) {
        if self.slots.is_empty() {
            return (TextEnd::at(1), Affinity::Downstream);
        }
        let total = self.total_height();
        let y = y.clamp(0.0, (total - 0.001).max(0.0));
        let (block, layout, place, row) = self.row_under(doc, x, y, shaper);
        if layout.hiding.whole {
            let forward = y >= place.y + layout.height / 2.0;
            let side = self
                .visible_side(block, forward)
                .or_else(|| self.visible_side(block, !forward))
                .unwrap_or(self.block_start(block) + 1);
            return (TextEnd::at(side), Affinity::Downstream);
        }
        let (offset, affinity) = layout.hit_row(row, x - place.x - layout.text_x);
        let (offset, inner) = layout.block_offset(offset);
        (
            TextEnd::new(self.block_start(block) + 1 + offset, inner),
            affinity,
        )
    }

    fn visible_side(&self, block: usize, forward: bool) -> Option<usize> {
        let mut index = block;
        loop {
            index = if forward {
                Some(index + 1).filter(|&i| i < self.slots.len())?
            } else {
                index.checked_sub(1)?
            };
            let slot = &self.slots[index];
            if !slot.hiding.whole {
                let text = self.block_start(index) + 1;
                return Some(if forward { text } else { text + slot.chars });
            }
        }
    }

    fn row_under(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> (usize, Rc<BlockLayout>, Place, usize) {
        let block = self.block_at_point(x, y);
        let layout = self.ensure_block(doc, block, shaper);
        let place = self.block_place(block);
        let text_y = y - place.y - layout.text_y;
        let row = layout.row_at(text_y);
        (block, layout, place, row)
    }

    /// The block boundary a document-space point is in the **gap** of:
    /// above the first block, below the last, or in the space after one
    /// stacked item (a block's `gap_after`, a table's) and before the
    /// next. `None` over a block's own box. What a press asks before it
    /// asks [`Self::leaf_at_point`], so that a gap cursor can be put
    /// between two rules (prosemirror-gapcursor's
    /// `handleClick`); a rule's box less the gap after it is still the
    /// rule's.
    pub fn gap_boundary_at_point(&mut self, doc: &Document, _x: f32, y: f32) -> Option<usize> {
        self.ensure_places();
        if self.walk.stack.is_empty() || y.is_nan() {
            return None;
        }
        if y < 0.0 {
            return Some(0);
        }
        if y >= self.total_height() {
            return Some(self.slots.len());
        }
        let item = self.item_at_y(y);
        let top = self.walk.stack_y[item];
        if let StackItem::Block(index) = self.walk.stack[item]
            && self.slots[index].hiding.whole
        {
            return None;
        }
        let (height, gap_after) = match self.walk.stack[item] {
            StackItem::Block(index) => (
                self.slots[index].height,
                self.style_of(
                    doc.schema(),
                    &self.slots[index].block,
                    Some(self.slots[index].key),
                )
                .gap_after,
            ),
            StackItem::Table(t) => (self.tables[t].stack_height(), self.tables[t].gap_after),
        };
        if y < top + height - gap_after {
            return None;
        }
        Some(self.item_first_block(item + 1))
    }

    /// The place between blocks nearest a document-space point, and where
    /// its line is drawn: what a drag of a node shows and drops on
    /// ([`crate::engine::Command::MoveNode`]). `None` for an empty layout
    /// or a NaN point.
    ///
    /// The **boundary** is the edge of the block (or table) under `y`
    /// nearer to `y`: the top half of a block is the boundary before it,
    /// the bottom half the one after it, and the space between two blocks
    /// is the boundary between them. So a gap held open between two
    /// blocks, whatever its height, answers the boundary it stands at.
    /// Its line is drawn in the middle of the space between the two
    /// blocks, at the top of the first block and at the bottom of the
    /// last.
    ///
    /// A boundary can have several places, one per depth
    /// ([`crate::engine::Boundary`]): after an aside, or inside it at its
    /// end. **`x` chooses**: each place's line starts at the text edge of
    /// the node beside it in its parent, and the deepest place whose line
    /// starts at or left of `x` wins, a deeper one only when it starts
    /// further right than the one outside it (where a container draws no
    /// inset of its own, the outer place). A place inside a list item is
    /// past the item's marker. Places inside a table are not offered: a
    /// table's boundaries are its two edges.
    ///
    /// **Under a presentation** ([`Self::set_presentation`]) the answer
    /// holds still while the page makes room. A point inside a gap's room
    /// answers that gap's place, whatever `x`, with its line in the middle
    /// of the room. A collapsed node takes no room: the boundaries around
    /// it are one, and its two edges in the parent it stands in answer
    /// the place before it, which moving it there leaves where it is.
    pub fn boundary_at(&mut self, doc: &Document, x: f32, y: f32) -> Option<BoundaryLine> {
        self.ensure_places();
        if self.walk.stack.is_empty() || x.is_nan() || y.is_nan() {
            return None;
        }
        for (boundary, top, room, _, _) in self.gap_rooms_placed() {
            if room > 0.0 && y >= top && y < top + room {
                let places = crate::engine::moving::places_in(doc, boundary.index);
                let (left, right) = match crate::engine::moving::find_place(places, boundary) {
                    Some(place) => self.place_edges(doc, &place),
                    None => (0.0, self.width),
                };
                return Some(BoundaryLine {
                    boundary,
                    y: top + room / 2.0,
                    x: left,
                    width: (right - left).max(0.0),
                });
            }
        }
        let item = self.item_at_y(y.max(0.0));
        let (top, bottom) = self.item_box(doc, item);
        let next = if y < (top + bottom) / 2.0 {
            item
        } else {
            item + 1
        };
        let before = (0..next).rev().find(|&i| !self.item_collapsed(i));
        let after = (next..self.walk.stack.len()).find(|&i| !self.item_collapsed(i));
        let line_y = match (before, after) {
            (None, Some(after)) => self.walk.stack_y[after],
            (Some(before), None) => self.item_box(doc, before).1,
            (Some(before), Some(after)) => {
                let above = self.item_box(doc, before).1;
                (above + self.walk.stack_y[after]) / 2.0
            }
            (None, None) => top,
        };
        let index = self.item_first_block(next);
        let mut chosen: Option<(crate::engine::Boundary, f32, f32, Vec<String>)> = None;
        for place in crate::engine::moving::places_in(doc, index) {
            let (left, right) = self.place_edges(doc, &place);
            let better = match &chosen {
                None => true,
                Some((_, chosen_left, _, _)) => left > *chosen_left && left <= x,
            };
            if better {
                chosen = Some((place.boundary, left, right, place.chain));
            }
        }
        let (boundary, left, right, chain) = chosen?;
        let boundary = self.own_place(doc, boundary, &chain).unwrap_or(boundary);
        Some(BoundaryLine {
            boundary,
            y: line_y,
            x: left,
            width: (right - left).max(0.0),
        })
    }

    fn own_place(
        &self,
        doc: &Document,
        boundary: crate::engine::Boundary,
        chain: &[String],
    ) -> Option<crate::engine::Boundary> {
        let node = self.presented.iter().find(|node| {
            node.look.collapsed
                && (boundary.index == node.blocks.start || boundary.index == node.blocks.end)
        })?;
        let first = &self.slots[node.blocks.start].block;
        let above = node.level.unwrap_or(first.parents.len());
        if first.parents.get(..above) != Some(chain) {
            return None;
        }
        crate::engine::moving::places_in(doc, node.blocks.start)
            .into_iter()
            .find(|place| place.chain == chain)
            .map(|place| place.boundary)
    }

    fn item_box(&self, doc: &Document, item: usize) -> (f32, f32) {
        let top = self.walk.stack_y[item];
        let (height, gap_after) = match self.walk.stack[item] {
            StackItem::Block(index) => (
                self.slots[index].height,
                self.typography
                    .block_style(doc.schema(), &self.slots[index].block)
                    .gap_after,
            ),
            StackItem::Table(t) => (self.tables[t].stack_height(), self.tables[t].gap_after),
        };
        (top, top + (height - gap_after).max(0.0))
    }

    fn place_edges(&self, doc: &Document, place: &crate::engine::moving::Place) -> (f32, f32) {
        let schema = doc.schema();
        let probe = Block::new(schema.default_block_name()).with_parents(place.chain.clone());
        let mut left = f32::INFINITY;
        let mut right = 0.0_f32;
        for index in place.beside.start..place.beside.end {
            let Some(slot) = self.slots.get(index) else {
                continue;
            };
            let (x, width) = self.base_box(slot);
            left = left.min(x);
            right = right.max(x + width);
        }
        if left.is_infinite() {
            left = 0.0;
        }
        (left + self.probe_text_left(schema, &probe), right)
    }

    pub(crate) fn probe_text_left(&self, schema: &Schema, probe: &Block) -> f32 {
        self.host_padding(schema, probe, None).0 + self.style_of(schema, probe, None).indent
    }

    fn item_first_block(&self, item: usize) -> usize {
        match self.walk.stack.get(item) {
            Some(StackItem::Block(index)) => *index,
            Some(StackItem::Table(t)) => self.tables[*t]
                .cells
                .iter()
                .flat_map(|cell| cell.blocks.iter().copied())
                .min()
                .unwrap_or(self.slots.len()),
            None => self.slots.len(),
        }
    }

    /// The document-space top of a gap cursor's line that hangs `rise`
    /// above where the gap stands.
    ///
    /// prosemirror-gapcursor's widget is a zero-height block in its
    /// parent's flow: after the sibling before it, outside every box that
    /// sibling draws, or at the top of the parent's content when it is the
    /// parent's first. Its line hangs a little above it. Here:
    ///
    /// - with a sibling before the gap, the gap stands at the bottom of
    ///   that sibling -- of its block (its table, for a table) or of the
    ///   outermost node view's frame that closes there inside the parent
    ///   -- and the gap the sibling leaves below when another follows,
    ///   which is the next sibling's top. The gap a block leaves is
    ///   between two blocks, never a margin under the last
    ///   ([`Self::content_height`]), so a gap that ends its parent stands
    ///   at its last sibling's bottom, inside the parent and above its
    ///   bottom inset. The rise never takes the line above the sibling's
    ///   bottom;
    /// - at the parent's start, the gap stands at the top of what starts
    ///   there: the frame of the outermost node view that opens there
    ///   inside the parent, its insets included, else the block (its
    ///   table);
    /// - after a sibling the presentation collapses
    ///   ([`crate::view::presentation`]), which takes no room, the gap
    ///   stands where it would at the parent's start: at the top of what
    ///   follows.
    ///
    /// So the line is never inside the frame of a node view the gap is
    /// outside of, which is where that view's chrome is drawn.
    pub fn gap_top(&mut self, gap: &crate::engine::gap_cursor::GapContext, rise: f32) -> f32 {
        self.ensure_places();
        let level = gap.parents.len();
        if gap.boundary > gap.inside
            && let Some(before) = self.slots.get(gap.boundary - 1)
        {
            let index = gap.boundary - 1;
            let (item, top, height) = match self.cell_table(before, level) {
                Some(t) => (
                    StackItem::Table(t),
                    self.tables[t].y,
                    self.tables[t].stack_height(),
                ),
                None => (StackItem::Block(index), before.place.y, before.height),
            };
            let collapsed = match item {
                StackItem::Block(_) => before.collapsed,
                StackItem::Table(t) => self.table_collapsed.get(t).copied().unwrap_or(false),
            };
            if collapsed {
                return self.gap_top_before_next(gap, level, rise);
            }
            let trailing = self
                .item_trailing(item)
                .unwrap_or(0.0)
                .clamp(0.0, height.max(0.0));
            let bottom = marks_at(&self.edges.closes, index)
                .iter()
                .map(|&(_, n)| &self.nodes[n])
                .filter(|node| node.level >= level)
                .map(|node| node.bottom)
                .fold(top + height - trailing, f32::max);
            let room = if gap.boundary < gap.end {
                trailing
            } else {
                0.0
            };
            return bottom + (room - rise).max(0.0);
        }
        self.gap_top_before_next(gap, level, rise)
    }

    fn gap_top_before_next(
        &mut self,
        gap: &crate::engine::gap_cursor::GapContext,
        level: usize,
        rise: f32,
    ) -> f32 {
        let Some(slot) = self.slots.get(gap.boundary) else {
            return self.content_height() - rise;
        };
        let top = match self.cell_table(slot, level) {
            Some(t) => self.tables[t].y,
            None => slot.place.y,
        };
        marks_at(&self.edges.opens, gap.boundary)
            .iter()
            .map(|&(_, n)| &self.nodes[n])
            .filter(|node| node.level >= level)
            .map(|node| node.top)
            .fold(top, f32::min)
            - rise
    }

    pub(crate) fn gap_base_left(&self, gap: &crate::engine::gap_cursor::GapContext) -> f32 {
        match self.slots.get(gap.inside) {
            Some(slot) if self.cell_table(slot, gap.parents.len()).is_none() => {
                self.base_box(slot).0
            }
            _ => 0.0,
        }
    }

    fn cell_table(&self, slot: &Slot, level: usize) -> Option<usize> {
        let cell = slot.cell?;
        let table = slot
            .block
            .parents
            .iter()
            .rposition(|p| p == builtin::TABLE)?;
        (table >= level).then_some(cell.table)
    }

    /// The selectable **leaf** a document-space point is over, as the
    /// position that names it: a block atom's marker (a rule, an image
    /// block), or an inline atom's sentinel. `None` over text, over a
    /// hard break, or outside the page.
    ///
    /// prosemirror-view's `posAtCoords(...).inside` as `selectClickedLeaf`
    /// reads it (`input.ts`): the innermost node under the pointer, kept
    /// only when it is an atom. A block atom is its whole box, gaps
    /// included, since a rule is one pixel tall and a press near it
    /// means it; an inline atom is the cell its sentinel occupies on its
    /// row ([`BlockLayout::atom_box`]), which is also where its chip is
    /// drawn.
    pub fn leaf_at_point(
        &mut self,
        doc: &Document,
        x: f32,
        y: f32,
        shaper: &dyn Shaper,
    ) -> Option<usize> {
        if self.slots.is_empty() || !(0.0..self.total_height()).contains(&y) {
            return None;
        }
        let block = self.block_at_point(x, y);
        let place = self.block_place(block);
        if !(place.x..place.x + place.width).contains(&x) || self.slots[block].hiding.whole {
            return None;
        }
        let (start, is_atom) = {
            let slot = &self.slots[block];
            let is_atom = doc
                .schema()
                .block(&slot.block.type_name)
                .is_some_and(|spec| spec.content == BlockContent::Atom);
            (self.block_start(block), is_atom)
        };
        if is_atom {
            return Some(start);
        }
        let layout = self.ensure_block(doc, block, shaper);
        let local_x = x - place.x - layout.text_x;
        let local_y = y - place.y - layout.text_y;
        for atom in &layout.atoms {
            let Some((row, x0, x1)) = layout.atom_box(atom.offset) else {
                continue;
            };
            let top = layout.row_top(row);
            if local_y >= top
                && local_y < top + layout.style.line_height
                && local_x >= x0
                && local_x < x1
            {
                return Some(start + 1 + layout.block_offset(atom.offset).0);
            }
        }
        if !doc.schema().has_inlines() {
            return None;
        }
        let (block, layout, offset) = self.character_at_point(doc, x, y, shaper)?;
        let pos = self.block_start(block) + 1 + layout.block_offset(offset).0;
        let node = match layout.token(offset).filter(|token| token.paired()) {
            Some(token) => doc.inline(&token.id)?,
            None => doc.inline_at(pos).into_iter().next()?,
        };
        doc.schema()
            .inline(node.family())
            .is_some_and(|spec| spec.atom && spec.selectable)
            .then_some(node.open)
    }

    /// The caret rectangle for a position with an explicit affinity.
    pub fn bounds_for_caret(
        &mut self,
        doc: &Document,
        pos: usize,
        affinity: Affinity,
        shaper: &dyn Shaper,
    ) -> Rect {
        let row = self.caret_row(doc, pos, affinity, shaper);
        Rect::new(row.x, row.y, 0.0, row.line_height)
    }

    /// Where a caret is, in rows and document space.
    pub fn caret_row(
        &mut self,
        doc: &Document,
        pos: usize,
        affinity: Affinity,
        shaper: &dyn Shaper,
    ) -> CaretRow {
        self.caret_row_at(doc, TextEnd::at(pos), affinity, shaper)
    }

    /// The caret rectangle for an end with an offset into the run drawn at
    /// its position ([`crate::engine::drawn`]), with an explicit affinity:
    /// [`Self::bounds_for_caret`] for a caret on either side of a run.
    pub fn bounds_for_caret_at(
        &mut self,
        doc: &Document,
        end: TextEnd,
        affinity: Affinity,
        shaper: &dyn Shaper,
    ) -> Rect {
        let row = self.caret_row_at(doc, end, affinity, shaper);
        Rect::new(row.x, row.y, 0.0, row.line_height)
    }

    /// [`Self::caret_row`] for an end with an offset into the run drawn at
    /// its position.
    pub fn caret_row_at(
        &mut self,
        doc: &Document,
        end: TextEnd,
        affinity: Affinity,
        shaper: &dyn Shaper,
    ) -> CaretRow {
        let pos = end.pos;
        if self.slots.is_empty() {
            return CaretRow {
                block: 0,
                row: 0,
                x: 0.0,
                y: 0.0,
                line_height: self.typography.body_line_height,
            };
        }
        let (block, offset) = self.locate(pos);
        let layout = self.ensure_block(doc, block, shaper);
        let place = self.block_place(block);
        let inner = if self.block_start(block) + 1 + offset == pos {
            end.inner
        } else {
            0
        };
        let (row, x) = layout.caret_at(layout.layout_offset(offset, inner), affinity);
        CaretRow {
            block,
            row,
            x: place.x + layout.text_x + x,
            y: place.y + layout.text_y + layout.row_top(row),
            line_height: layout.style.line_height,
        }
    }

    pub(crate) fn reading_block(
        &mut self,
        doc: &Document,
        end: TextEnd,
        shaper: &dyn Shaper,
    ) -> Option<(usize, Rc<BlockLayout>, usize)> {
        if self.slots.is_empty() {
            return None;
        }
        let (block, offset) = self.locate(end.pos);
        let layout = self.ensure_block(doc, block, shaper);
        let inner = if self.block_start(block) + 1 + offset == end.pos {
            end.inner
        } else {
            0
        };
        let laid = layout.layout_offset(offset, inner);
        Some((block, layout, laid))
    }

    pub(crate) fn visual_step_at(
        &mut self,
        doc: &Document,
        (end, affinity): (TextEnd, Affinity),
        right: bool,
        shaper: &dyn Shaper,
    ) -> Option<(TextEnd, Affinity)> {
        let (block, layout, laid) = self.reading_block(doc, end, shaper)?;
        let (landed, affinity) = layout.visual_step(laid, affinity, right)?;
        let (offset, inner) = layout.block_offset(landed);
        Some((
            TextEnd::new(self.block_start(block) + 1 + offset, inner),
            affinity,
        ))
    }

    /// The position nearest `x` on a given row of a block.
    pub fn position_in_row(
        &mut self,
        doc: &Document,
        block: usize,
        row: usize,
        x: f32,
        shaper: &dyn Shaper,
    ) -> (usize, Affinity) {
        let (end, affinity) = self.position_in_row_end(doc, block, row, x, shaper);
        (end.pos, affinity)
    }

    /// [`Self::position_in_row`] with drawn runs
    /// ([`crate::engine::drawn`]): among a run's characters, its position
    /// and the offset into it nearest `x`.
    pub fn position_in_row_end(
        &mut self,
        doc: &Document,
        block: usize,
        row: usize,
        x: f32,
        shaper: &dyn Shaper,
    ) -> (TextEnd, Affinity) {
        let block = block.min(self.slots.len().saturating_sub(1));
        let layout = self.ensure_block(doc, block, shaper);
        let place = self.block_place(block);
        let row = row.min(layout.rows() - 1);
        let (offset, affinity) = layout.hit_row(row, x - place.x - layout.text_x);
        let (offset, inner) = layout.block_offset(offset);
        (
            TextEnd::new(self.block_start(block) + 1 + offset, inner),
            affinity,
        )
    }

    fn step_row(
        &mut self,
        doc: &Document,
        block: usize,
        row: usize,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<(usize, usize)> {
        if up {
            if row > 0 {
                return Some((block, row - 1));
            }
        } else {
            let rows = self.ensure_block(doc, block, shaper).rows();
            if row + 1 < rows {
                return Some((block, row + 1));
            }
        }
        match self.slots.get(block).and_then(|s| s.cell) {
            Some(slot) => self.step_out_of_cell(doc, block, slot, up, goal_x, shaper),
            None => {
                let mut next = block;
                loop {
                    next = if up {
                        next.checked_sub(1)?
                    } else {
                        let after = next + 1;
                        (after < self.slots.len()).then_some(after)?
                    };
                    if !self.slots[next].hiding.whole {
                        break;
                    }
                }
                match self.slots[next].cell {
                    Some(slot) => self.enter_table(doc, slot.table, up, goal_x, shaper),
                    None if up => {
                        let rows = self.ensure_block(doc, next, shaper).rows();
                        Some((next, rows - 1))
                    }
                    None => Some((next, 0)),
                }
            }
        }
    }

    fn step_out_of_cell(
        &mut self,
        doc: &Document,
        block: usize,
        slot: CellSlot,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<(usize, usize)> {
        let map = self.tables.get(slot.table)?.map.clone();
        let cell = map.cell_at(slot.row, slot.col)?;
        let at = cell.blocks.iter().position(|&b| b == block)?;
        if up {
            if at > 0 {
                let prev = cell.blocks[at - 1];
                let rows = self.ensure_block(doc, prev, shaper).rows();
                return Some((prev, rows - 1));
            }
            if cell.rect.top == 0 {
                return self.leave_table(doc, slot.table, true, goal_x, shaper);
            }
            let above = self.cell_with_blocks(&map, cell.rect.top - 1, slot.col)?;
            let last = *above.last()?;
            let rows = self.ensure_block(doc, last, shaper).rows();
            Some((last, rows - 1))
        } else {
            if at + 1 < cell.blocks.len() {
                return Some((cell.blocks[at + 1], 0));
            }
            if cell.rect.bottom >= map.height() {
                return self.leave_table(doc, slot.table, false, goal_x, shaper);
            }
            let below = self.cell_with_blocks(&map, cell.rect.bottom, slot.col)?;
            Some((*below.first()?, 0))
        }
    }

    fn cell_with_blocks(
        &self,
        map: &crate::model::tablemap::TableMap,
        row: usize,
        col: usize,
    ) -> Option<Vec<usize>> {
        if let Some(cell) = map.cell_at(row, col)
            && !cell.blocks.is_empty()
        {
            return Some(cell.blocks.clone());
        }
        (0..map.width())
            .filter(|c| *c != col)
            .min_by_key(|c| c.abs_diff(col))
            .and_then(|c| map.cell_at(row, c))
            .filter(|cell| !cell.blocks.is_empty())
            .map(|cell| cell.blocks.clone())
    }

    fn leave_table(
        &mut self,
        doc: &Document,
        table: usize,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<(usize, usize)> {
        self.ensure_places();
        let item = self
            .walk
            .stack
            .iter()
            .position(|i| *i == StackItem::Table(table))?;
        let mut next = item;
        loop {
            next = if up {
                next.checked_sub(1)?
            } else {
                let after = next + 1;
                (after < self.walk.stack.len()).then_some(after)?
            };
            let hidden = match self.walk.stack[next] {
                StackItem::Block(index) => self.slots[index].hiding.whole,
                StackItem::Table(t) => self.tables[t].hidden,
            };
            if !hidden {
                break;
            }
        }
        match self.walk.stack[next] {
            StackItem::Block(index) if up => {
                let rows = self.ensure_block(doc, index, shaper).rows();
                Some((index, rows - 1))
            }
            StackItem::Block(index) => Some((index, 0)),
            StackItem::Table(t) => self.enter_table(doc, t, up, goal_x, shaper),
        }
    }

    fn enter_table(
        &mut self,
        doc: &Document,
        table: usize,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<(usize, usize)> {
        self.ensure_places();
        let (map, col) = {
            let table = self.tables.get(table)?;
            (table.map.clone(), table.column_at(goal_x)?)
        };
        let row = if up { map.height().checked_sub(1)? } else { 0 };
        let blocks = self.cell_with_blocks(&map, row, col)?;
        if up {
            let last = *blocks.last()?;
            let rows = self.ensure_block(doc, last, shaper).rows();
            Some((last, rows - 1))
        } else {
            Some((*blocks.first()?, 0))
        }
    }

    /// Move a caret `delta` rows (negative is up) keeping the goal x.
    /// Past the first or last row the caret goes to the start or end of
    /// the document, as text systems do.
    pub fn move_vertical(
        &mut self,
        doc: &Document,
        pos: usize,
        affinity: Affinity,
        goal_x: f32,
        delta: isize,
        shaper: &dyn Shaper,
    ) -> (usize, Affinity) {
        let (end, affinity) =
            self.move_vertical_end(doc, TextEnd::at(pos), affinity, goal_x, delta, shaper);
        (end.pos, affinity)
    }

    /// [`Self::move_vertical`] from and to ends with offsets into the runs
    /// drawn at their positions ([`crate::engine::drawn`]): a caret among
    /// a run's characters moves from the row it is drawn on, and lands
    /// among a run's characters where the goal x is.
    pub fn move_vertical_end(
        &mut self,
        doc: &Document,
        from: TextEnd,
        affinity: Affinity,
        goal_x: f32,
        delta: isize,
        shaper: &dyn Shaper,
    ) -> (TextEnd, Affinity) {
        if self.slots.is_empty() || delta == 0 {
            return (from, affinity);
        }
        let caret = self.caret_row_at(doc, from, affinity, shaper);
        let up = delta < 0;
        let (mut block, mut row) = (caret.block, caret.row);
        for _ in 0..delta.unsigned_abs() {
            match self.step_row(doc, block, row, up, goal_x, shaper) {
                Some(next) => {
                    block = next.0;
                    row = next.1;
                }
                None => {
                    let end = if up {
                        TextEnd::at(1)
                    } else {
                        let last = self.slots.len() - 1;
                        let pos = self.block_start(last) + 1 + self.slots[last].chars;
                        let inner = self.slots[last]
                            .drawn
                            .iter()
                            .find(|(at, _)| *at == self.slots[last].chars)
                            .map_or(0, |(_, run)| run.len());
                        TextEnd::new(pos, inner)
                    };
                    return (end, Affinity::Downstream);
                }
            }
        }
        self.position_in_row_end(doc, block, row, goal_x, shaper)
    }

    /// The row a caret on `row` moves to going up or down, by the same
    /// step as [`Self::move_vertical`]: the next row of the block, else
    /// the nearest row of the next block that shows, and inside a table
    /// the cell above or below in the column under `goal_x`. `None` at
    /// the top or bottom of the document, or for a row that does not
    /// exist. For an extension that moves a target of its own a line at
    /// a time.
    pub fn adjacent_row(
        &mut self,
        doc: &Document,
        row: RowRef,
        up: bool,
        goal_x: f32,
        shaper: &dyn Shaper,
    ) -> Option<RowRef> {
        if row.block >= self.slots.len()
            || row.row >= self.ensure_block(doc, row.block, shaper).rows()
        {
            return None;
        }
        self.step_row(doc, row.block, row.row, up, goal_x, shaper)
            .map(|(block, row)| RowRef { block, row })
    }

    /// The positions a row holds: its first, and the last one hit testing
    /// returns for it (the [`Self::row_extent`] of a caret on it). Empty
    /// at the block's start for a row that does not exist.
    pub fn row_range(
        &mut self,
        doc: &Document,
        row: RowRef,
        shaper: &dyn Shaper,
    ) -> crate::model::Range {
        if row.block >= self.slots.len() {
            return crate::model::Range::new(0, 0);
        }
        let layout = self.ensure_block(doc, row.block, shaper);
        let base = self.block_start(row.block) + 1;
        if row.row >= layout.rows() {
            return crate::model::Range::new(base, base);
        }
        let (start, end) = layout.row_offsets(row.row);
        crate::model::Range::new(
            base + layout.block_offset(start).0,
            base + layout.block_offset(end).0,
        )
    }

    /// prosemirror-view's `endOfTextblock("up" | "down")`: whether a caret
    /// is on the first (`up`) or last visual row of its block, so that
    /// moving on would leave the block.
    pub fn at_block_row_edge(
        &mut self,
        doc: &Document,
        pos: usize,
        affinity: Affinity,
        up: bool,
        shaper: &dyn Shaper,
    ) -> bool {
        self.at_block_row_edge_at(doc, TextEnd::at(pos), affinity, up, shaper)
    }

    /// [`Self::at_block_row_edge`] for an end with an offset into the run
    /// drawn at its position: on the row that offset is drawn on.
    pub fn at_block_row_edge_at(
        &mut self,
        doc: &Document,
        end: TextEnd,
        affinity: Affinity,
        up: bool,
        shaper: &dyn Shaper,
    ) -> bool {
        if self.slots.is_empty() {
            return true;
        }
        let caret = self.caret_row_at(doc, end, affinity, shaper);
        if up {
            caret.row == 0
        } else {
            caret.row + 1 >= self.ensure_block(doc, caret.block, shaper).rows()
        }
    }

    /// The first and last positions of the visual row a caret is on
    /// (home / end, or cmd-left / cmd-right on a Mac).
    pub fn row_extent(
        &mut self,
        doc: &Document,
        pos: usize,
        affinity: Affinity,
        shaper: &dyn Shaper,
    ) -> (usize, usize) {
        let (start, end) = self.row_extent_ends(doc, TextEnd::at(pos), affinity, shaper);
        (start.pos, end.pos)
    }

    /// [`Self::row_extent`] for an end with an offset into the run drawn
    /// at its position ([`crate::engine::drawn`]): the row that offset is
    /// drawn on, and its first and last ends, offsets into a run that
    /// starts or ends the row included (a row that ends inside a run ends
    /// at the last offset on it).
    pub fn row_extent_ends(
        &mut self,
        doc: &Document,
        at: TextEnd,
        affinity: Affinity,
        shaper: &dyn Shaper,
    ) -> (TextEnd, TextEnd) {
        if self.slots.is_empty() {
            return (at, at);
        }
        let caret = self.caret_row_at(doc, at, affinity, shaper);
        let layout = self.ensure_block(doc, caret.block, shaper);
        let (start, end) = layout.row_offsets(caret.row);
        let base = self.block_start(caret.block) + 1;
        let end_of = |laid: usize| {
            let (offset, inner) = layout.block_offset(laid);
            TextEnd::new(base + offset, inner)
        };
        (end_of(start), end_of(end))
    }

    /// The bounds of a whole block (its full height, the content width).
    pub fn block_bounds(&mut self, index: usize) -> Rect {
        let place = self.block_place(index);
        Rect::new(place.x, place.y, place.width, self.block_height(index))
    }
}

/// Node views' frames ([`crate::extension::node`]).
impl DocumentLayout {
    /// The frame of a node a view is registered for, in document space:
    /// its whole frame, insets included, from this layout's placement
    /// (blocks not laid out stand at their estimates). `None` for a node
    /// no view is registered for, and for one whose blocks are all hidden
    /// whole, which has no frame. The twin of
    /// [`Self::laid_out_rects_for_range`] for a node.
    pub fn node_frame(&mut self, node: &NodeRef) -> Option<Rect> {
        self.ensure_places();
        let n = self.find_node(node)?;
        self.placed_frame(n)
    }

    /// The nodes a view is registered for whose frames meet `viewport`
    /// (document-space y), in document order, a node before the nodes
    /// inside it: each with its frame, text frame and insets, and its
    /// first and last rows when those blocks are laid out. Measures
    /// nothing. What a frame exposes
    /// ([`crate::extension::frame::Prepared::nodes`]), which also says which
    /// are selected; here none is, and each is fully opaque.
    pub fn nodes_in(&mut self, viewport: Range<f32>) -> Vec<ExposedNode> {
        self.ensure_places();
        let mut out = Vec::new();
        for n in 0..self.nodes.len() {
            let Some(frame) = self.placed_frame(n) else {
                continue;
            };
            if frame.bottom() < viewport.start || frame.y >= viewport.end {
                continue;
            }
            out.push(self.exposed_node(n, frame));
        }
        out
    }

    /// How many nodes a view is registered for the layout found, framed
    /// or not.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    fn find_node(&self, node: &NodeRef) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }
        match *node {
            NodeRef::Container { pos, level } => {
                let block = self.block_at_position(pos);
                self.nodes.iter().position(|n| {
                    n.entry.is_some() && n.level == level && n.blocks.contains(&block)
                })
            }
            NodeRef::Block { pos } => {
                let block = self.block_at_position(pos);
                self.nodes
                    .iter()
                    .position(|n| n.entry.is_none() && n.blocks.start == block)
            }
        }
    }

    fn placed_frame(&self, n: usize) -> Option<Rect> {
        let node = &self.nodes[n];
        node.shown?;
        let (x, width) = self.base_box(&self.slots[node.blocks.start]);
        Some(Rect::new(
            x + node.dx,
            node.top,
            (width - node.dwidth).max(0.0),
            (node.bottom - node.top).max(0.0),
        ))
    }

    fn exposed_node(&self, n: usize, frame: Rect) -> ExposedNode {
        let node = &self.nodes[n];
        let insets = node.insets;
        let text_frame = Rect::new(
            frame.x + insets.left,
            frame.y + insets.top,
            (frame.width - insets.left - insets.right).max(0.0),
            (frame.height - insets.top - insets.bottom).max(0.0),
        );
        let (first, last) = node
            .shown
            .or(node.own)
            .unwrap_or((node.blocks.start, node.blocks.start));
        ExposedNode {
            view: node.view.clone(),
            type_name: node.type_name.clone(),
            node: self.node_ref(node),
            entry: node.entry.clone(),
            attrs: node.attrs.clone(),
            level: node.level,
            block: node
                .entry
                .is_none()
                .then(|| self.slots[node.blocks.start].block.clone()),
            blocks: node.blocks.clone(),
            key: node.key,
            selected: false,
            opacity: node.fade,
            collapsed: false,
            frame,
            text_frame,
            insets,
            first_row: self.edge_row(first, true),
            last_row: self.edge_row(last, false),
            shown: (first, last),
        }
    }

    fn edge_row(&self, index: usize, first: bool) -> Option<RangeRow> {
        let slot = &self.slots[index];
        let layout = slot.layout.as_ref()?;
        if layout.hiding.whole {
            return None;
        }
        let row = if first { 0 } else { layout.rows() - 1 };
        let (x0, width) = match layout.fragment_at_row(row) {
            Some(frag) => {
                let x0 = frag.xs.first().copied().unwrap_or(0.0);
                (x0, (frag.width() - x0).max(0.0))
            }
            None => (0.0, 0.0),
        };
        let place = slot.place;
        let top = place.y + layout.text_y + layout.row_top(row);
        let x = place.x + layout.text_x + x0;
        Some(RangeRow {
            row: RowRef { block: index, row },
            line: Rect::new(x, top, width, layout.style.line_height),
            ink: Rect::new(
                x,
                top + layout.glyph_box_top(),
                width,
                layout.glyph_box_height(),
            ),
            baseline: layout.baseline_from_text_top(place.y + layout.text_y, row),
            ascent: layout.ascent,
            descent: layout.descent,
            font_size: layout.style.font_size,
        })
    }
}

/// The empty hint: what an empty document shows in place of its text.
impl DocumentLayout {
    /// Show `hint` ("Add a note…") while the document is empty, in the
    /// theme's [`Theme::empty_hint`] ink; `None` shows nothing. (HTML and
    /// ARIA call this a field's placeholder; here a placeholder is the
    /// room held for hidden text, [`crate::engine::hidden::Placeholder`].)
    ///
    /// Empty is one block of the schema's default type, outside any
    /// container, with no text: what a new note, a cleared comment field
    /// or a sent chat message is. The hint is not document text: the
    /// document, the selection, copying, the input method and assistive
    /// technology's value all see an empty block, and the caret sits at
    /// its start. It is laid out at the block's style and width and
    /// wraps, so the block is as tall as the hint (one line for a short
    /// one), which is what a view fitted to its content measures
    /// ([`crate::view::fit`]). A front end announces it to assistive
    /// technology as the field's placeholder ([`Self::empty_hint`]).
    ///
    /// The hint follows the document, not what is visible
    /// ([`crate::engine::hidden`]): a document whose text is all hidden is
    /// not empty, so it shows no hint, and with nothing visible it takes
    /// no room but its padding (a fitted view's minimum, or a band the
    /// application holds for the hidden range, keeps it open). An empty
    /// document whose one block the application hides shows no hint
    /// either: the hint is drawn in that block's place, and a block hidden
    /// whole has none.
    pub fn set_empty_hint(&mut self, hint: Option<String>) {
        if self.empty_hint == hint {
            return;
        }
        self.empty_hint = hint;
        if let Some(slot) = self.slots.first_mut()
            && slot.layout.is_some()
        {
            self.tally.invalidations += 1;
            slot.layout = None;
            slot.layout_generation = self.tally.invalidations;
        }
    }

    /// The hint an empty document shows, whether or not it is empty now.
    pub fn empty_hint(&self) -> Option<&str> {
        self.empty_hint.as_deref()
    }

    /// Whether the first block's layout paints the empty hint: the
    /// document was empty when it was laid out.
    pub fn shows_empty_hint(&self) -> bool {
        let generation = self
            .slots
            .first()
            .and_then(|slot| slot.layout.as_ref())
            .map(|layout| layout.generation);
        generation.is_some() && generation == self.empty_hint_generation
    }

    fn wants_empty_hint(&self, doc: &Document) -> bool {
        self.empty_hint.as_ref().is_some_and(|h| !h.is_empty())
            && self.slots.len() == 1
            && self.slots[0].chars == 0
            && self.slots[0].block.parents.is_empty()
            && self.slots[0].block.type_name == doc.schema().default_block_name()
            && !self.slots[0].hiding.whole
            && self.slots[0].drawn.is_empty()
            && self.slots[0].preview.is_none()
    }

    fn text_box_trim(
        &self,
        index: usize,
        block: &Block,
        style: &BlockStyle,
        (ascent, descent): (f32, f32),
        shaper: &dyn Shaper,
    ) -> (f32, f32) {
        let trim = self.typography.text_box_trim;
        let start = index == 0 && trim.start();
        let end = index + 1 == self.slots.len() && trim.end();
        if !(start || end)
            || style.panel
            || self.slots[index].cell.is_some()
            || self.registry.block_renderers.contains_key(&block.type_name)
        {
            return (0.0, 0.0);
        }
        let baseline = (style.line_height - ascent - descent) / 2.0 + ascent;
        let top = if start {
            let cap = shaper
                .line_metrics(style.font_size, style.bold, style.mono)
                .cap_height
                .filter(|cap| cap.is_finite())
                .unwrap_or(ascent);
            baseline - cap
        } else {
            0.0
        };
        let bottom = if end {
            style.line_height - baseline
        } else {
            0.0
        };
        (top, bottom)
    }

    fn refresh_empty_hint(&mut self, doc: &Document, stamp: u64) -> bool {
        let wants = self.wants_empty_hint(doc);
        let Some(slot) = self.slots.first_mut() else {
            return false;
        };
        let Some(layout) = slot.layout.as_ref() else {
            return false;
        };
        let shows = Some(layout.generation) == self.empty_hint_generation;
        if shows == wants {
            return false;
        }
        slot.layout = None;
        slot.layout_generation = stamp;
        true
    }

    fn shape_empty_hint(
        &self,
        doc: &Document,
        index: usize,
        style: &BlockStyle,
        (text_width, indent, setting): (f32, Indent, aligned::Setting),
        shaper: &dyn Shaper,
        (shaped, lefts): (&mut crate::view::shaper::ShapedText, &mut Vec<f32>),
    ) -> usize {
        if index != 0 || !self.wants_empty_hint(doc) {
            return 0;
        }
        let Some(text) = self.empty_hint.as_deref() else {
            return 0;
        };
        let runs = [StyledRun {
            italic: style.italic,
            letter_spacing: style.spacing.letter_at(style.font_size),
            features: style.features,
            ..styled_run(text.len(), &BTreeSet::new(), &self.typography)
        }];
        let runs = spaced::word_spaced(
            text,
            &runs,
            style.spacing.word_at(style.font_size),
            |_| false,
            false,
        );
        let Parts {
            shaped: hint,
            lefts: hint_lefts,
            ..
        } = shape_parts(
            shaper,
            &ShapeRequest {
                text,
                runs: &runs,
                font_size: style.font_size,
                line_height: style.line_height,
                bold: style.bold,
                mono: style.mono,
                ink: self.theme.empty_hint,
                marks: self.theme.marks(),
                wrap_width: text_width,
                scale: self.scale,
                direction: crate::model::TextDirection::Auto,
                no_break: &[],
            },
            &[],
            (
                indent,
                aligned::Setting {
                    hanging: aligned::Setting::START.hanging,
                    ..setting
                },
            ),
        );
        let rows = hint.rows();
        shaped.paint = hint.paint;
        *lefts = hint_lefts;
        shaped.fonts = hint.fonts;
        rows
    }
}

crate::model::pub_for_internals_item! {
    /// The scroll offset that keeps `rect` (document space) inside a viewport
    /// of `viewport_height`, with `margin` pixels of slack. `padding` is the
    /// page padding folded into the scroll offset (`scroll_y` 0 shows the top
    /// of the page, whose first block starts `padding` below it).
    pub fn scroll_to_reveal(
        scroll_y: f32,
        padding: f32,
        viewport_height: f32,
        rect: Rect,
        margin: f32,
    ) -> f32 {
        let top = scroll_y - padding;
        let bottom = top + viewport_height;
        let mut scroll = scroll_y;
        if rect.y - margin < top {
            scroll -= top - (rect.y - margin);
        } else if rect.bottom() + margin > bottom {
            scroll += rect.bottom() + margin - bottom;
        }
        scroll.max(0.0)
    }
}

struct Substitution<'a> {
    text: &'a str,
    runs: &'a [StyledRun],
    atoms: Vec<LaidOutAtom>,
    hiding: &'a BlockHiding,
    tokens: Vec<LaidOutToken>,
    drawn: &'a [LaidOutDrawn],
    cuts: &'a [usize],
    recased: &'a [(usize, String)],
}

struct Substituted {
    shaped: crate::view::shaper::ShapedText,
    atoms: Vec<LaidOutAtom>,
    atom_bytes: AtomByteMap,
    placeholders: Vec<LaidOutPlaceholder>,
    tokens: Vec<LaidOutToken>,
    violations: usize,
    first_rows: Vec<usize>,
    lefts: Vec<f32>,
    visual: Vec<Vec<bidi::Run>>,
    opening: f32,
}

fn token_glue(
    text: &str,
    hiding: &BlockHiding,
    tokens: &[LaidOutToken],
    sub_byte_of_real: &[usize],
    mut ranges: Vec<Range<usize>>,
) -> Vec<Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let width = |i: usize| sub_byte_of_real[i + 1] - sub_byte_of_real[i];
    let holds = |i: usize| width(i) > 0 && (hiding.hides(i) || !chars[i].is_whitespace());
    for token in tokens {
        let Some(node) = token.node.clone() else {
            continue;
        };
        let (open, close) = (node.start, node.end - 1);
        if token.role == TokenRole::Open && !token.wrap_inside {
            let mut from = sub_byte_of_real[open];
            for i in open..=close {
                if chars[i] == '\n' {
                    ranges.push(from..sub_byte_of_real[i]);
                    from = sub_byte_of_real[i + 1];
                }
            }
            ranges.push(from..sub_byte_of_real[close + 1]);
        }
        if token.placeholders == 0 {
            continue;
        }
        let at = token.offset;
        let room_end = {
            let end = sub_byte_of_real[at + 1];
            if token.break_after && end > sub_byte_of_real[at] {
                end - ' '.len_utf8()
            } else {
                end
            }
        };
        let range = match token.role {
            TokenRole::Open if token.break_after => continue,
            TokenRole::Open => {
                let with = (at + 1..=close)
                    .take_while(|&i| chars[i] != '\n')
                    .find(|&i| holds(i))
                    .unwrap_or(at);
                sub_byte_of_real[at]..sub_byte_of_real[with + 1]
            }
            TokenRole::Close => {
                let with = (open..at)
                    .rev()
                    .take_while(|&i| chars[i] != '\n')
                    .find(|&i| holds(i))
                    .unwrap_or(at);
                sub_byte_of_real[with]..room_end
            }
        };
        ranges.push(range);
    }
    ranges.retain(|range| !range.is_empty());
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start < last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

fn real_fragments(
    fragments: &[LineFragment],
    text: &str,
    sub_of_real: &[usize],
) -> Vec<LineFragment> {
    let char_bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    let total = sub_of_real.last().copied().unwrap_or(0);
    let real_count = sub_of_real.len().saturating_sub(1);
    let real_of = |sub: usize| -> usize {
        let i = sub_of_real.partition_point(|&x| x < sub);
        if sub_of_real.get(i) == Some(&sub) {
            i
        } else {
            i.saturating_sub(1)
        }
    };
    let mut out = Vec::with_capacity(fragments.len());
    for frag in fragments {
        let (s, e) = (frag.char_range.start, frag.char_range.end);
        let start = real_of(s);
        let end = if e >= total {
            real_count
        } else if frag.hard_break {
            sub_of_real.partition_point(|&x| x <= e).saturating_sub(1)
        } else {
            real_of(e)
        }
        .max(start);
        let xs: Vec<f32> = (start..=end)
            .map(|i| {
                let sub = sub_of_real[i].clamp(s, e);
                frag.xs[sub - s]
            })
            .collect();
        out.push(LineFragment {
            byte_range: char_bytes[start.min(char_bytes.len() - 1)]
                ..char_bytes[end.min(char_bytes.len() - 1)],
            char_range: start..end,
            xs,
            row: frag.row,
            hard_break: frag.hard_break,
        });
    }
    out
}

fn drawn_alike(a: &DrawnRun, b: &DrawnRun) -> bool {
    let DrawnRun {
        pos: _,
        text,
        marks,
        color,
        kind,
        spans,
        replaces,
    } = a;
    *text == b.text
        && *replaces == b.replaces
        && *marks == b.marks
        && *color == b.color
        && *kind == b.kind
        && *spans == b.spans
}

fn hidden_height(hiding: &BlockHiding) -> f32 {
    hiding.band.as_ref().map_or(0.0, Placeholder::extent)
}

fn is_list_entry(schema: &Schema, entry: &str) -> bool {
    schema
        .parent_spec(entry)
        .is_some_and(|spec| spec.list.is_some())
}

fn list_style(schema: &Schema, block: &Block) -> Option<ListStyle> {
    schema.block(&block.type_name).and_then(|spec| spec.list)
}

fn numbered_depth(schema: &Schema, block: &Block) -> Option<usize> {
    (list_style(schema, block) == Some(ListStyle::Number)).then(|| schema.list_depth(block))
}

fn continues(block: &Block) -> bool {
    ListNumbering::of(block) == ListNumbering::Continue
}

fn styled_run(
    len: usize,
    formatting: &std::collections::BTreeSet<Mark>,
    typography: &Typography,
) -> StyledRun {
    let has = |name: &str| formatting.iter().any(|mark| mark.name == name);
    let position = if has(builtin::SUPERSCRIPT) {
        RunPosition::Super(typography.superscript)
    } else if has(builtin::SUBSCRIPT) {
        RunPosition::Sub(typography.subscript)
    } else {
        RunPosition::Baseline
    };
    StyledRun {
        len,
        bold: has(builtin::BOLD),
        italic: has(builtin::ITALIC),
        underline: has(builtin::UNDERLINE),
        strikethrough: has(builtin::STRIKETHROUGH),
        code: has(builtin::CODE),
        link: has(builtin::LINK),
        color: None,
        position,
        small_caps: has(builtin::SMALL_CAPS).then_some(typography.small_caps),
        letter_spacing: 0.0,
        features: FontFeatures::default(),
    }
}

fn color_runs(text: &str, runs: &[StyledRun], ranges: &[ColoredRange]) -> Vec<StyledRun> {
    let mut by_byte: Vec<Option<Color>> = vec![None; text.len()];
    let mut char_bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    char_bytes.push(text.len());
    let chars = char_bytes.len() - 1;
    for colored in ranges {
        let start = colored.range.start.min(chars);
        let end = colored.range.end.min(chars);
        if start < end {
            by_byte[char_bytes[start]..char_bytes[end]].fill(Some(colored.color));
        }
    }
    let mut out = Vec::with_capacity(runs.len());
    let mut at = 0usize;
    for run in runs {
        let end = (at + run.len).min(text.len());
        let mut piece = at;
        while piece < end {
            let color = by_byte[piece];
            let mut next = piece + 1;
            while next < end && by_byte[next] == color {
                next += 1;
            }
            out.push(StyledRun {
                len: next - piece,
                color: color.or(run.color),
                ..*run
            });
            piece = next;
        }
        if run.len == 0 || end < at + run.len {
            out.push(StyledRun {
                len: at + run.len - end.max(at),
                ..*run
            });
        }
        at += run.len;
    }
    out
}

fn break_box(spans: &mut Vec<(f32, f32)>, frag: &LineFragment, rtl: bool, font_size: f32) {
    let width = BREAK_BOX_EM * font_size;
    let left = frag.xs.first().copied().unwrap_or(0.0);
    let right = frag.xs.last().copied().unwrap_or(left);
    let touching = |x: f32, edge: f32| (x - edge).abs() <= 0.01;
    if rtl {
        match spans.iter_mut().find(|span| touching(span.0, left)) {
            Some(span) => span.0 = left - width,
            None => spans.push((left - width, left)),
        }
    } else {
        match spans.iter_mut().find(|span| touching(span.1, right)) {
            Some(span) => span.1 = right + width,
            None => spans.push((right, right + width)),
        }
    }
}

fn baseline_from_text_top(
    text_top: f32,
    row: usize,
    line_height: f32,
    (ascent, descent): (f32, f32),
) -> f32 {
    text_top + row as f32 * line_height + (line_height - ascent - descent) / 2.0 + ascent
}

#[expect(
    clippy::too_many_arguments,
    reason = "the shaped block's parts and the two switches the one caller decides"
)]
fn run_decorations(
    text: &str,
    runs: &[StyledRun],
    (fragments, visual): (&[LineFragment], &[Vec<bidi::Run>]),
    style: &BlockStyle,
    text_origin: (f32, f32),
    metrics: (f32, f32),
    typography: &Typography,
    backgrounds: bool,
    rules: bool,
    hiding: &BlockHiding,
    parts: &[LaidOutPart],
) -> Vec<RunDecoration> {
    let wanted = |run: &StyledRun| {
        (backgrounds && run.has_background())
            || (rules && (run.underline || run.link || run.strikethrough))
    };
    if !runs.iter().any(wanted) {
        return Vec::new();
    }
    let (ascent, descent) = metrics;
    let glyph_box = ascent + descent;
    let (text_x, text_y) = text_origin;
    let inset = typography.code_inset;
    let rules_style = typography.decoration;
    let pad_y = ((style.line_height - glyph_box) / 2.0)
        .min(typography.code_inset_y)
        .max(0.0);
    let box_top = (style.line_height - glyph_box) / 2.0 - pad_y;
    let height = glyph_box + 2.0 * pad_y;
    let lifted = |row: usize| {
        if parts.is_empty() {
            text_y
        } else {
            text_y + part_lift(parts, row)
        }
    };
    let baseline_of =
        |row: usize| baseline_from_text_top(lifted(row), row, style.line_height, metrics);
    let mut out = Vec::new();
    let mut byte = 0usize;
    let mut chars = 0usize;
    let mut first_row = 0usize;
    for run in runs {
        let run_bytes = byte..(byte + run.len).min(text.len());
        let run_chars = chars..chars + text[run_bytes.clone()].chars().count();
        byte += run.len;
        chars = run_chars.end;
        if !wanted(run) {
            continue;
        }
        while fragments
            .get(first_row)
            .is_some_and(|frag| frag.char_range.end <= run_chars.start)
        {
            first_row += 1;
        }
        for frag in &fragments[first_row..] {
            if frag.char_range.start >= run_chars.end {
                break;
            }
            let start = run_chars.start.max(frag.char_range.start);
            let end = run_chars.end.min(frag.char_range.end);
            if start >= end {
                continue;
            }
            let row_runs = visual.get(frag.row).map_or(&[][..], Vec::as_slice);
            for (x0, x1) in visible_stretches(hiding, start, end)
                .into_iter()
                .flat_map(|(start, end)| bidi::spans(frag, row_runs, start..end))
            {
                if backgrounds && run.has_background() {
                    out.push(RunDecoration {
                        rect: Rect::new(
                            text_x + x0 - inset,
                            lifted(frag.row) + frag.row as f32 * style.line_height + box_top,
                            x1 - x0 + 2.0 * inset,
                            height,
                        ),
                        row: frag.row,
                        kind: DecorationKind::Code,
                        radius: 0.0,
                        wave: None,
                    });
                }
                if !rules {
                    continue;
                }
                let baseline = baseline_of(frag.row);
                let mut rule = |y: f32, kind: DecorationKind| {
                    out.push(RunDecoration {
                        rect: Rect::new(text_x + x0, y, x1 - x0, rules_style.thickness),
                        row: frag.row,
                        kind,
                        radius: 0.0,
                        wave: None,
                    });
                };
                if run.underline || run.link {
                    let thickness = rules_style.thickness;
                    let style = crate::view::rules::Pattern::from(rules_style.underline_style);
                    rule(
                        if rules_style.underline_below_descenders {
                            baseline + descent + style.half_band(thickness) - thickness / 2.0
                        } else {
                            baseline + descent * rules_style.underline_offset
                        },
                        if run.link {
                            DecorationKind::LinkUnderline
                        } else {
                            DecorationKind::Underline
                        },
                    );
                }
                if run.strikethrough {
                    let half_leading = (style.line_height - glyph_box) / 2.0;
                    rule(
                        baseline
                            - ascent * rules_style.strikethrough_offset
                            - half_leading * rules_style.strikethrough_leading,
                        DecorationKind::Strikethrough,
                    );
                }
            }
        }
    }
    out
}

pub(crate) fn char_bytes(text: &str, chars: Range<usize>) -> Range<usize> {
    let byte = |char: usize| {
        text.char_indices()
            .nth(char)
            .map_or(text.len(), |(byte, _)| byte)
    };
    byte(chars.start)..byte(chars.end)
}

fn mark_rows(layout: &BlockLayout, chars: Range<usize>) -> Vec<MarkRow> {
    let mut out: Vec<MarkRow> = Vec::new();
    if chars.start >= chars.end {
        return out;
    }
    for frag in &layout.fragments {
        let start = chars.start.max(frag.char_range.start);
        let end = chars.end.min(frag.char_range.end);
        if start >= end {
            continue;
        }
        let runs = layout.visual.row(frag.row);
        for (x0, x1) in visible_stretches(&layout.hiding, start, end)
            .into_iter()
            .flat_map(|(start, end)| bidi::spans(frag, runs, start..end))
        {
            let x0 = layout.text_x + x0;
            let x1 = layout.text_x + x1;
            let (x0, x1) = (x0.min(x1), x0.max(x1));
            let touches = |last: &MarkRow| {
                runs.is_empty()
                    || (x0 - (last.x + last.width)).abs() <= 0.01
                    || (x1 - last.x).abs() <= 0.01
            };
            match out.last_mut() {
                Some(last) if last.row == frag.row && touches(last) => {
                    let right = (last.x + last.width).max(x1);
                    last.x = last.x.min(x0);
                    last.width = right - last.x;
                }
                _ => out.push(MarkRow {
                    row: frag.row,
                    x: x0,
                    width: x1 - x0,
                }),
            }
        }
    }
    out
}

fn visible_stretches(hiding: &BlockHiding, start: usize, end: usize) -> Vec<(usize, usize)> {
    if hiding.spans.is_empty() {
        return vec![(start, end)];
    }
    let mut out = Vec::new();
    let mut at = start;
    for span in &hiding.spans {
        if span.end <= at {
            continue;
        }
        if span.start >= end {
            break;
        }
        if span.start > at {
            out.push((at, span.start));
        }
        at = span.end;
    }
    if at < end {
        out.push((at, end));
    }
    out
}

#[cfg(test)]
mod empty_hint_tests {
    use super::*;
    use crate::view::shaper::MonoShaper;

    #[test]
    fn an_empty_block_hidden_whole_wants_no_hint() {
        let shaper = MonoShaper { advance: 10.0 };
        let mut doc = crate::model::testing::fresh();
        doc.take_changes();
        let mut layout = DocumentLayout::new(Typography::default());
        layout.set_empty_hint(Some("hint".to_owned()));
        layout.sync(&doc);
        layout.layout_all(&doc, &shaper);
        assert!(layout.shows_empty_hint());
        layout.slots[0].hiding.whole = true;
        layout.slots[0].layout = None;
        layout.layout_all(&doc, &shaper);
        assert!(!layout.shows_empty_hint());
        assert_eq!(layout.block_height(0), 0.0);
        let stamp = layout.tally.invalidations + 1;
        assert!(!layout.refresh_empty_hint(&doc, stamp));
        assert!(layout.block_layout(0).is_some());
    }
}
