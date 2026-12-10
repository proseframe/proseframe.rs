//! The block layout cache: virtualization, invalidation and the geometry
//! queries. Nothing here touches a window; the `Shaper` does.
//!
//! # Coordinates
//!
//! *Document space*: x from the left edge of the content column, y from
//! the top of the first block, logical pixels, unscrolled. The view adds
//! its column origin and subtracts the scroll offset to get window
//! coordinates.
//!
//! *Positions* are the model's: code points, block markers included. A
//! block with marker at `s` and `n` text characters has text positions
//! `s + 1 .. s + 1 + n`; the caret position `s + 1 + n` is its end.
//!
//! # Contracts of the geometry queries
//!
//! - [`DocumentLayout::position_for_point`]: any point maps to a position.
//!   y is clamped into the document; the row is the one under y (clamped
//!   to the block's first / last row); x clamps to the row's start or its
//!   *last drawn* position: the row end for the last row of a paragraph
//!   line, and for a soft-wrapped row the position before the whitespace
//!   the wrap consumed (so a click past the end of a wrapped row does not
//!   land on the next row). Inside the row the nearest character boundary
//!   wins.
//! - [`DocumentLayout::bounds_for_position`]: a zero-width, line-height
//!   tall rectangle at the caret. A position at the end of a soft-wrapped
//!   row is drawn at the start of the next row (downstream affinity), and
//!   a position where a row changes direction at the leading edge of the
//!   character after it. A block marker position (`pos > 0`) is the end
//!   of the previous block, as the engine defines it; position 0 is the
//!   start of the root block.
//! - [`DocumentLayout::rects_for_range`]: one rectangle per stretch of a
//!   row that holds selected characters side by side: one per row for
//!   left-to-right text, several on a row where the range crosses a change
//!   of direction. A line break the range holds (a `\n`, or the end of a
//!   block when the range goes on into the next) adds a box a quarter of
//!   the font size wide at the end of its row, on the paragraph's end
//!   side, joined to the row's rectangle when they touch; on an empty
//!   row the box starts at the caret, on the start side, so a selection
//!   across empty lines reads as one piece, as a browser draws it. A break
//!   at the end of a block in a table cell, or of a block an application
//!   draws, adds none. Either order of ends is accepted. The other range
//!   queries ([`DocumentLayout::range_rows`],
//!   [`DocumentLayout::glyph_rects_for_range`]) cover characters only.
//! - [`DocumentLayout::line_bounds_for_block`]: one rectangle per row,
//!   from the row's first character to its last (zero width for an empty
//!   row).
//!
//! Every query lays out the block(s) it needs on demand, which is why
//! they take the document and a shaper.
//!
//! # Right-to-left and mixed text
//!
//! Each row is ordered by the Unicode Bidirectional Algorithm (UAX #9)
//! after the paragraph is wrapped, from the paragraph's direction
//! ([`crate::model::TextDirection`]: the block's `dir` attribute, or its
//! first strong character). A right-to-left paragraph sets its start
//! alignment, its indents and its list marker on the right. Carets, hit
//! tests and selections follow the characters where they are drawn; a
//! fragment's `xs` count advances in logical order
//! ([`crate::extension::shaper::LineFragment::xs`]). Accessibility describes
//! every run as left to right.

#[cfg(feature = "internals")]
pub use crate::view::layout::scroll_to_reveal;
pub use crate::view::layout::{
    Affinity, Anchor, AtomByteMap, BlockGeometry, BlockLayout, BoundaryLine, CaretRow,
    DecorationKind, DocumentLayout, GlyphRect, HeaderBox, HidingChange, LaidOutAtom, LaidOutDrawn,
    LaidOutPart, LaidOutPlaceholder, LaidOutToken, LayoutPass, Marker, NodeImage, Place,
    PlaceholderBox, RangeRow, RowRef, RunDecoration, TokenRoom,
};
