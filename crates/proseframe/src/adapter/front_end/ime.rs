//! The platform input method's side of the editor: the coordinate space
//! it works in, and the composition sequence.

pub use crate::view::ime::char_to_utf16;
#[cfg(feature = "internals")]
pub use crate::view::ime::{
    bounds_for_range, caret_block, delete_surrounding, doc_range, end_composition, insert_text,
    marked_range_utf16, replace_and_mark, reported_selection, selected_range_utf16, text_for_range,
    utf16_of, utf16_to_char,
};
