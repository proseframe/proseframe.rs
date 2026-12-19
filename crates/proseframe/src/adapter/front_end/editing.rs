//! The interaction layer: caret affinity, pointer selection, line-based
//! movement and scroll-to-caret, all headless.
//!
//! The engine has no notion of a line, so everything that needs rows lives
//! here: this module turns points, drags and vertical keys into
//! [`Command::MoveTo`](crate::engine::Command::MoveTo) (or [`Command::SelectUnit`](crate::engine::Command::SelectUnit)) against an
//! `Editor`, using a `DocumentLayout` for geometry. A front end's
//! [`crate::adapter::front_end::FrontEnd`] owns one [`EditState`], and the
//! front ends do nothing else with rows; the tests drive the same type
//! with the monospace shaper.
//!
//! # Affinity
//!
//! A position at a soft wrap is on two rows at once, and a position where a
//! row's text changes direction is in two places on it.
//! [`EditState::affinity`] says which character the caret belongs to, so
//! where it is drawn and which row vertical movement starts from:
//! `Affinity::Upstream` the character before it, `Affinity::Downstream`
//! the one after.
//!
//! - clicking (or dragging) past the end of a wrapped row gives
//!   `Upstream`: the caret stays at the end of that row;
//! - a click on a character gives that character's side of its nearer
//!   edge, `Downstream` wherever both sides are drawn in one place;
//! - Left and Right through a row that changes direction give the side of
//!   the place they land on;
//! - after an edit, the caret keeps the side of the letter just typed
//!   where the row changes direction at the caret;
//! - every other movement gives `Downstream`: at a wrap the caret is drawn
//!   at the start of the lower row.
//!
//! # Goal column
//!
//! Vertical movement (up, down, page up, page down) keeps the x the caret
//! had when the run of vertical moves started, so moving through a short
//! row and out the other side returns to the original column. Anything
//! else — typing, deleting, clicking, horizontal movement — clears it.

pub use crate::view::autoscroll::{autoscroll_velocity, edge_velocity};
pub use crate::view::editing::{ColumnResize, EditState};
