//! Key and pointer sequencing: the order one event's steps happen in,
//! with no window in it.

pub use crate::view::control::{
    Controller, Parts, Posture, Response, Session, accept_marked_text, apply_prepared, cursor,
    delete_surrounding, insert_from_input, replace_and_mark, replace_from_a11y,
    set_selection_from_a11y, set_value_from_a11y,
};
