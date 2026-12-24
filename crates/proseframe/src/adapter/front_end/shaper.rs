//! What a shaper hands back: the request it is given, the shaped rows and
//! their glyphs, and the line-breaking helpers a shaper shares. The
//! [`crate::extension::shaper::Shaper`] trait and the values an extension reads
//! are in the extension API.

#[cfg(feature = "internals")]
#[cfg_attr(docsrs, doc(cfg(feature = "internals")))]
pub use crate::view::bullet::{BulletShape, DrawnBullet};
pub use crate::view::shaper::{
    GlyphIndex, HardLine, LineGlyph, LineMetrics, LineShape, MarkerInk, RTL_MARK, ShapeRequest,
    ShapedLineData, ShapedLines, ShapedMarker, ShapedText, hard_lines, is_emoji, line_fragments,
    line_no_break_ranges, needs_rtl_mark, no_break_violations, rising_row_starts, splits_no_break,
    wrap_row_starts,
};
