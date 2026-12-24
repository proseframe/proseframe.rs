//! The extension API: how an application layers its own interaction and
//! drawing on the editor without the editor knowing what they are.

pub mod a11y;
pub mod frame;
pub mod glyphs;
pub mod inline;
pub mod layout;
pub mod node;
pub mod shaper;
pub mod tables;

#[allow(
    unused_imports,
    unreachable_pub,
    reason = "empty without the GPUI adapter, which src/lib.rs alone names"
)]
pub use crate::gpui_extension::*;
#[cfg(feature = "internals")]
pub use crate::view::extension::slot_groups;
pub use crate::view::extension::{
    AtomInfo, Autoscroll, BlockChange, BlockInfo, BlockParts, BlockRenderer, Canvas, ColoredRange,
    CursorIcon, Dispatch, Effects, Extension, Frame, Gesture, GestureEvent, Handled, Host,
    InlineRenderer, InputOwner, Layer, MITER_LIMIT, MeasureText, MeasuredMark, Modifiers, Painter,
    Part, PartsBlock, PointerButton, PointerEvent, PointerInput, PointerKind, Slot, TextBlock,
    TextColors, find, polyline_is_drawable,
};
#[cfg(feature = "reflow")]
#[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
pub use crate::view::reflow::motion::{GapShot, Snapshot, TableShot};
