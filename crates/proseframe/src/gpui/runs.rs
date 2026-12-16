//! What a host's GPUI text runs carry beyond upstream GPUI's
//! ([`set_run_fields`]).
//!
//! Upstream GPUI shapes a line at one size, with no letter spacing, and
//! wraps it where its own wrapper says. A program built on a GPUI whose
//! text runs take a size and a baseline shift of their own, letter
//! spacing, or whose wrapper names its break opportunities, says how to
//! reach those fields once, here. With nothing installed the front end
//! draws what upstream GPUI can: superscript and subscript and small
//! capitals only where the face has the glyphs, and no letter spacing.

use std::sync::RwLock;

use gpui::{Pixels, ShapedRun, TextRun};

/// The text-run fields of the GPUI a program links, for those upstream
/// GPUI lacks. Every method defaults to what upstream GPUI does, so an
/// implementation spells only the fields its GPUI has.
pub trait RunFields: Sync {
    /// The byte offsets in `text` where a line may break, as the GPUI's
    /// wrapper finds them, for rows that bidirectional reordering has to
    /// re-wrap. `None` lets the front end find them itself.
    fn line_breaks(&self, _text: &str) -> Option<Vec<usize>> {
        None
    }

    /// The size a shaped run was shaped at, when it has one of its own.
    /// `None` means the line's size.
    fn shaped_size(&self, _run: &ShapedRun) -> Option<Pixels> {
        None
    }

    /// Give `run` a size and a baseline shift of its own (superscript and
    /// subscript drawn by scaling, when the face has no glyphs for them).
    fn set_size(&self, _run: &mut TextRun, _font_size: Pixels, _baseline_shift: Pixels) {}

    /// Space the letters of `run` apart by `letter_spacing` pixels.
    fn set_letter_spacing(&self, _run: &mut TextRun, _letter_spacing: f32) {}

    /// `run` at `scale` times its own size, or the line's size `line` when
    /// it has none (small capitals drawn by scaling capitals). `None`
    /// leaves the run at the line's size.
    fn scaled(&self, _run: &TextRun, _line: Pixels, _scale: f32) -> Option<TextRun> {
        None
    }
}

struct Upstream;

impl RunFields for Upstream {}

static RUN_FIELDS: RwLock<Option<&'static dyn RunFields>> = RwLock::new(None);

/// Install the host's [`RunFields`], which every editor's GPUI front end
/// uses to reach text-run fields upstream GPUI lacks; `None` takes them
/// away. Answers the fields it replaced.
///
/// It is one for the process because the fields are a fact of the GPUI the
/// program links, not of an editor. Install it before the first frame:
/// text an editor already shaped keeps its runs until it is laid out
/// again.
pub fn set_run_fields(fields: Option<&'static dyn RunFields>) -> Option<&'static dyn RunFields> {
    let mut slot = RUN_FIELDS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::mem::replace(&mut *slot, fields)
}

pub(crate) fn run_fields() -> &'static dyn RunFields {
    RUN_FIELDS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .unwrap_or(&Upstream)
}
