mod doors;
mod paint;
#[cfg(any(test, feature = "testing"))]
mod recording;
mod toolkit;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::view::a11y::TextRunNode;

#[allow(unused_imports, reason = "the GPUI adapter uses it")]
pub(crate) use doors::Board;
pub(crate) use doors::Seam;
pub use doors::{A11yAction, Accessible, Framed, Response};
#[allow(unused_imports, reason = "the GPUI adapter uses them")]
pub(crate) use paint::{Painting, Piece};
pub use paint::{Scene, draw, draw_image, draw_part};
#[cfg(feature = "reflow")]
pub(crate) use paint::{SurfacePainter, run};
#[cfg(any(test, feature = "testing"))]
pub use recording::Drawn;
#[cfg(any(test, feature = "testing"))]
#[allow(
    unused_imports,
    reason = "a recording front end is built with internals or GPUI"
)]
pub(crate) use recording::{Recording, Written, text_inks};
#[allow(unused_imports, reason = "the GPUI adapter uses it")]
pub(crate) use toolkit::LabelKind;
pub use toolkit::{
    Area, BlockText, ClipContent, ClipKinds, Clipboard, Event, GlyphPlace, Glyphs, ImeAnswer,
    ImeEvent, ImeQuery, Label, PartKey, Platform, Pointer, Surface, Toolkit,
};

pub(crate) fn run_key(run: &TextRunNode, chunk: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    ("proseframe-run", run.block_key, run.row, chunk).hash(&mut hasher);
    hasher.finish()
}
