//! The view of **inline nodes**: inline containers ([`crate::model::inline`]:
//! a footnote whose text is inline, a mention with an editable qualifier,
//! a group of references) and inline atoms ([`crate::model::atoms`]).

pub use crate::view::inline::{
    ExposedAtom, ExposedInline, InlineGeometry, InlineHit, InlineHover, InlineKind, InlineNodeInfo,
    InlineNodeView, InlinePart, InlineRole, InlineRow, InlineState, Slack,
};
