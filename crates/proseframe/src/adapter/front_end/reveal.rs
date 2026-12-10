//! What the next frame scrolls into view, and in what order.
//!
//! Three things can ask: the **caret**, after any edit or movement; a
//! **range**, which an extension asks for through
//! [`crate::extension::Host::reveal_range`] because while the extensions
//! own input the caret is not what moves; and the **cell** the caret
//! landed in, when a move between table cells changed it.
//!
//! They do not simply queue. [`Reveal::apply`] is the precedence:
//!
//! - **A range beats the caret.** A range asked for during *this*
//!   frame's prepaint is honored by this frame; one asked for by a key
//!   or a click, by the next.
//! - **A cell is revealed only alongside its caret, and never with a
//!   range.** The cell comes first, so a cell that fits comes on screen
//!   whole; the caret's own reveal follows and wins when it does not.
//! - **Only a move that changed cell asks for the cell.** Typing in a
//!   cell is not a reason to scroll a cell taller than the viewport
//!   whole; the caret's reveal is right for that, and runs either way.
//!   [`Reveal::note_selection`] is what tells them apart.
//! - **A reveal that moved the scroll must lay the visible region out
//!   again**, because the blocks it scrolled to may not be measured.
//!   [`Reveal::apply`] says so in its answer.
//!
//! All of it happens *before* the content column is fixed for the frame,
//! so the per-frame scroll anchor still holds the content under the
//! cursor still while blocks above are re-laid-out.

pub use crate::view::reveal::union_rect;
pub use crate::view::reveal::{Reveal, Revealed, Scroll};
