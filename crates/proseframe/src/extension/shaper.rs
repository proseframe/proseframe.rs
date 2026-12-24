//! Text shaping behind a trait, so the layout core and its tests do not
//! need a window. `MonoShaper` is a deterministic monospace stand-in for
//! tests; a backend implements [`Shaper`] over its own text system (GPUI's
//! is `crate::gpui::shaper::GpuiShaper`).

pub use crate::view::shaper::{
    FontFace, FontId, GlyphDetail, GlyphId, LineFragment, PaintGlyphs, PaintLine, RunPosition,
    Script, Shaper, StyledRun,
};
