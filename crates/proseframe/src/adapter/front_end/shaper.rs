//! What a shaper hands back: the request it is given, the shaped rows and
//! their glyphs, and the line-breaking helpers a shaper shares. The
//! [`crate::extension::shaper::Shaper`] trait and the values an extension reads
//! are in the extension API.

#[cfg(feature = "internals")]
#[cfg_attr(docsrs, doc(cfg(feature = "internals")))]
pub use crate::view::bullet::{BulletShape, DrawnBullet};
pub use crate::view::shaper::{
    GlyphIndex, LineGlyph, LineMetrics, LineShape, MarkerInk, ShapeRequest, ShapedLineData,
    ShapedMarker, ShapedText, line_fragments, line_no_break_ranges, no_break_violations,
    splits_no_break, wrap_row_starts,
};
