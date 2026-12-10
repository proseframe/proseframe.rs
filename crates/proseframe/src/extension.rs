//! The extension API: how an application layers its own interaction and
//! drawing on the editor without the editor knowing what they are.
//!
//! A feature — review comments, a spelling checker's squiggles, a
//! custom selection model, margin notes — is usually four things: an
//! [`Extension`] that sees input and paints, a [`BlockRenderer`] or an
//! [`InlineRenderer`] for the block types and atom families it draws,
//! the annotation kinds it draws, and a line of engine configuration.
//! A [`crate::document::Feature`] holds them together, every view of a
//! document picks them up, and a test host drives the result with no
//! window.
//!
//! - **Input.** Every pointer and key event reaches the extensions before
//!   the view, in installation order, and stops at the first that answers
//!   [`Handled::Consumed`]. [`InputOwner`] says what happens to an event
//!   they all pass: the view handles it, or nobody does.
//! - **Measurement.** Once a frame an extension's `prepaint` borrows the
//!   engine and the layout through a [`Host`]: hit testing, the rows of a
//!   range with their baselines ([`crate::extension::layout::RangeRow`]), block
//!   geometry, label widths.
//! - **Painting.** An extension paints in [`Slot`]s of four [`Layer`]s
//!   named for what is under and over them, through a [`Canvas`] that
//!   carries this frame's annotations already measured. Everything is in
//!   document space; the [`Painter`] vocabulary is rectangles, bordered
//!   rectangles, labels (measured and drawn) and stroked polylines, the
//!   same on every front end.
//! - **Text color.** A [`TextColors`] gives ranges of text an ink of their
//!   own, computed from outside and not stored in the document (syntax
//!   highlighting, search matches); every front end draws it.
//! - **Colors.** The editor's [`Theme`](crate::view::Theme) is its own ink. An extension's
//!   colors are its own style data, handed to it by whoever installs it
//!   the way a host hands the view its theme, with plain fallbacks
//!   derived from the theme so it looks reasonable on any page.
//!
//! What stays the editor's: focus, the OS pointer (never hidden),
//! scrolling, the accessibility tree, and the document's text layout.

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
