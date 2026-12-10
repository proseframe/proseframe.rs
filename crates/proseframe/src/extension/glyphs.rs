//! Positioned glyphs of a laid-out row, read from the layout's cached
//! shaping without re-shaping: what a text effect needs to build glyph
//! outlines (an underline that breaks around descenders, a highlight cut
//! around the letters).
//!
//! A shaper keeps each paragraph line's glyphs as runs of `(font id,
//! glyph id, byte index, x, y)` plus the wrap boundaries, and shows them
//! through [`crate::adapter::front_end::shaper::ShapedLineData`]; [`row_glyphs`](crate::adapter::front_end::row_glyphs) walks exactly
//! the span of that array one visual row occupies and yields every glyph
//! with its baseline position in document space. It allocates nothing and
//! does one comparison per glyph (plus, only for a block holding an inline
//! atom, one binary search to map the glyph's byte index back onto the
//! block's own text), so it is cheap enough to run whenever the layout or
//! the affected ranges change.
//!
//! Glyph ids are the font's own glyph indices (CoreText `CGGlyph` on
//! macOS), so an outline can be built from the face's bytes with `skrifa`;
//! [`crate::view::fonts::FontRegistry`] finds the bytes for a
//! [`crate::extension::shaper::FontFace`] — but only from a shaper that reports
//! [`crate::extension::shaper::GlyphDetail::Identified`]. A shaper that positions
//! glyphs without naming them (the monospace stand-in, whose lines are
//! synthetic — one glyph per character, id 0, no face — and any text
//! stack that drops the shaping result after it renders) yields the same
//! positions with `glyph` 0, and a caller that wants outlines is meant to
//! ask [`crate::extension::shaper::Shaper::glyph_detail`] first rather than cut
//! glyph 0 out of whatever face `font` happens to name. The synthetic
//! lines are what lets the walk and the inline-atom byte remap be pinned
//! without a window.

#[cfg(feature = "internals")]
pub use crate::view::glyphs::locate_paint_row;
pub use crate::view::glyphs::{PositionedGlyph, row_glyphs_at};
