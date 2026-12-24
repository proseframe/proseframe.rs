//! Positioned glyphs of a laid-out row, read from the layout's cached
//! shaping without re-shaping: what a text effect needs to build glyph
//! outlines (an underline that breaks around descenders, a highlight cut
//! around the letters).

#[cfg(feature = "internals")]
pub use crate::view::glyphs::locate_paint_row;
pub use crate::view::glyphs::{PositionedGlyph, row_glyphs_at};
