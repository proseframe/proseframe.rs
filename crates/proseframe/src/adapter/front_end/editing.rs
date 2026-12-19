//! The interaction layer: caret affinity, pointer selection, line-based
//! movement and scroll-to-caret, all headless.

pub use crate::view::autoscroll::{autoscroll_velocity, edge_velocity};
pub use crate::view::editing::{ColumnResize, EditState};
