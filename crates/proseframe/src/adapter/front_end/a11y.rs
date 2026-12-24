//! Accessibility exposure of the text, without a platform accessibility
//! API in it: every visual row of every laid-out block becomes a
//! [`TextRunNode`](crate::extension::a11y::TextRunNode) — its value, per-character byte lengths, positions,
//! widths and word starts, its bounds, and where it sits in a table — and
//! every other block's text is there too, without the geometry.

#[doc(hidden)]
pub use crate::view::a11y::{A11yStats, stats};
pub use crate::view::a11y::{
    MAX_CHARS_PER_RUN, RunPosition, document_position, text_runs_with_tables,
};
#[cfg(feature = "internals")]
pub use crate::view::a11y::{NamedInline, named_inlines, text_runs};
pub use crate::view::accessible::{A11yNode, A11yRequest};
