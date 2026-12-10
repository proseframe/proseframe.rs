//! Text shaping behind a trait, so the layout core and its tests do not
//! need a window. `MonoShaper` is a deterministic monospace stand-in for
//! tests; a backend implements [`Shaper`] over its own text system (GPUI's
//! is `crate::gpui::shaper::GpuiShaper`).
//!
//! A shaped block is a list of [`LineFragment`]s (visual rows) carrying
//! per-character x positions. Everything downstream (hit testing, caret
//! rectangles, selection rectangles, accessibility runs) reads those
//! arrays and never touches a shaper's byte-indexed glyphs again. Positions
//! in a fragment are relative to the fragment's left edge, in logical
//! pixels.

pub use crate::view::shaper::{
    FontFace, FontId, GlyphDetail, GlyphId, LineFragment, PaintGlyphs, PaintLine, RunPosition,
    Script, Shaper, StyledRun,
};
