//! What an extension reads of the accessibility runs: the run nodes, their
//! geometry and children, and the snapshot a frame reports. A front end
//! builds the platform's nodes from them ([`crate::adapter::front_end::a11y`]).

pub use crate::view::a11y::{
    A11yChild, DrawnChars, InlineA11yNode, RunGeometry, TablePosition, TextRunNode,
};
pub use crate::view::accessible::A11ySnapshot;
