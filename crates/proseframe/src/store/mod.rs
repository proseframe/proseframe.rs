//! The document store socket.
//!
//! A rich-text model needs a place to keep one sequence of characters
//! and block markers, the marks over it, some named maps and lists
//! beside it, a feed of what changed, stable cursors and a version to
//! compare. [`Store`] is that place, as a trait; everything a model does
//! with a document is written once against it. [`MemoryStore`] is the
//! store with nothing behind it but Rust collections, and `testing`
//! (behind the `testing` feature) holds the cases every store must pass.
//! The crate README is the newcomer's tour.
//!
//! **The ruler.** A place in a document is one number: a code point
//! index into the sequence, in which every block marker takes one
//! position and index 0 is the first block's marker. Removing the first
//! block removes its marker, and the next block's marker becomes index 0.
//! Every store presents itself this way.

#![forbid(unsafe_code)]

pub(crate) mod backend;
mod chunked;
mod common;
pub(crate) mod error;
mod fenwick;
pub(crate) mod ids;
mod memory;
pub(crate) mod patch;
pub(crate) mod read;
pub(crate) mod socket;
#[cfg(any(test, feature = "testing"))]
#[cfg_attr(docsrs, doc(cfg(feature = "testing")))]
pub mod testing;
pub(crate) mod value;

#[cfg(feature = "automerge")]
#[cfg_attr(docsrs, doc(cfg(feature = "automerge")))]
pub mod automerge;
#[cfg(feature = "yrs")]
#[cfg_attr(docsrs, doc(cfg(feature = "yrs")))]
pub mod yrs;

pub(crate) use error::Result;
pub use error::StoreError;
pub use ids::{Cursor, IdParseError, Version};
pub(crate) use ids::{ElementId, ObjectId, Replaced, Side};
pub use memory::MemoryStore;
pub(crate) use patch::{Patch, PatchAction};
pub use socket::ChangeKind;
pub(crate) use socket::{Capabilities, ChangeContext, Delivery, Detached, Receipt, Store};
#[cfg(any(test, feature = "testing", feature = "yrs"))]
pub(crate) use value::ListItem;
pub(crate) use value::{At, Element, Entry, Expand, Kind, MarkSet, PathKey, Segment};
pub use value::{Map, Scalar, Value};

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static OUTSIDE_THE_PASS_COUNT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(debug_assertions)]
pub(crate) fn outside_the_pass_count<T>(read: impl FnOnce() -> T) -> T {
    #[cfg(any(test, feature = "testing"))]
    {
        let was = OUTSIDE_THE_PASS_COUNT.with(|outside| outside.replace(true));
        let out = read();
        OUTSIDE_THE_PASS_COUNT.with(|outside| outside.set(was));
        out
    }
    #[cfg(not(any(test, feature = "testing")))]
    read()
}

#[cfg(all(feature = "automerge", any(test, feature = "testing")))]
pub(crate) fn passes_counted() -> bool {
    !OUTSIDE_THE_PASS_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
mod object_safety {
    use super::*;

    const _: fn() -> Box<dyn Store> = || Box::new(MemoryStore::new());
}
