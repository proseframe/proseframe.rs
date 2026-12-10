//! What one frame prepares, from the scroll anchor to the list of things to
//! draw, with no window in it.
//!
//! A frame ([`crate::adapter::front_end::Bound::prepare`], or a view's
//! [`crate::adapter::front_end::View::frame`]) is what a view does between
//! "the element has been given a size" and "the backend starts drawing",
//! and answers a [`Prepared`]. The order of its steps *is* the behavior:
//!
//! 1. the theme and the content width go to the layout, and the
//!    document's changes since the last sync are taken in;
//! 2. the **scroll anchor** is taken from the old geometry, before
//!    anything is laid out;
//! 3. `layout_visible` shapes the blocks near the viewport (and a
//!    requested `layout_all` runs here, so its timing is this frame's);
//! 4. the extensions get `focus_changed` (once per change) and then
//!    `prepaint`, *before* the anchor is re-derived — so a block an
//!    extension lays out on demand cannot shift the content under the
//!    reader;
//! 5. the caret's block is laid out, then `scroll_for(anchor)` puts the
//!    old anchor back where it was, and the scroll is clamped to the new
//!    total height — nothing after this lays out a block the frame does
//!    not expose, so nothing moves the page under what it places;
//! 6. what was asked to come into view (the caret, a range an extension
//!    asked for with [`crate::extension::Host::reveal_range`], the table
//!    cell the caret moved into) is scrolled to, and if that moved the
//!    scroll the visible region is laid out **again** — the blocks it
//!    scrolled to may never have been shaped;
//! 7. the column is fixed (this frame's content width and height are what
//!    the *next* frame's extension callbacks will see as the viewport)
//!    and the exposed blocks are collected;
//! 8. the selected atoms, then the caret / selection / composition
//!    rectangles (on the exposed blocks' rows only, measuring nothing),
//!    then the exposed tables and a cell selection's hull, then the range
//!    annotations of the kinds the extensions draw;
//! 9. [`crate::adapter::front_end::paint::steps`] turns all of it into one ordered list.
//!
//! Everything a frame returns is in **document space**. An adapter
//! adds the window coordinates of document `(0, 0)` — which it can only
//! compute after step 7, because the column's top is `padding -
//! scroll_y` — and that is the whole of its per-frame arithmetic.

#[cfg(feature = "internals")]
pub use crate::view::frame::{Conditions, Inputs, prepare};
pub use crate::view::frame::{MeasuredAnnotation, Prepared, Viewport};
