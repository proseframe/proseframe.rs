//! What one frame draws that the view owns, in document space, in
//! order.

pub use crate::view::paint::{
    Chip, ClampCut, Decorations, Ellipsis, ExposedBlock, ImageRefusal, ImageTransform, PaintParts,
    Part, Quad, Step, Table, TextShadow, chip, chip_label_origin, over, parts, steps,
};
#[cfg(feature = "internals")]
pub use crate::view::paint::{atom_cell, marker_gap, quote_bar};
pub use crate::view::seam::{Scene, draw, draw_image, draw_part};
