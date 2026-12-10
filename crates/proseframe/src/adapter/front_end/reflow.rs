//! Drawing a reflow: one motion frame of the view's text, as the front
//! end paints it ([`frame`], [`paint`]). The motion itself is
//! [`crate::view::reflow`].

pub use crate::view::reflow::paint::{GlyphRun, Pass, ReflowFrame, frame, paint};
