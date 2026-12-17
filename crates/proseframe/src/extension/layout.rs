//! The block layout cache: virtualization, invalidation and the geometry
//! queries. Nothing here touches a window; the `Shaper` does.

#[cfg(feature = "internals")]
pub use crate::view::layout::scroll_to_reveal;
pub use crate::view::layout::{
    Affinity, Anchor, AtomByteMap, BlockGeometry, BlockLayout, BoundaryLine, CaretRow,
    DecorationKind, DocumentLayout, GlyphRect, HeaderBox, HidingChange, LaidOutAtom, LaidOutDrawn,
    LaidOutPart, LaidOutPlaceholder, LaidOutToken, LayoutPass, Marker, NodeImage, Place,
    PlaceholderBox, RangeRow, RowRef, RunDecoration, TokenRoom,
};
