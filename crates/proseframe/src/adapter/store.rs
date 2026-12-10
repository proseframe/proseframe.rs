//! For a store author: the [`Store`] trait Proseframe's document layer
//! is written against, its vocabulary, and the backend traits that say
//! what else a backend can do.
//!
//! A store keeps one sequence of characters and block markers, the marks
//! over it, named maps and lists beside it, a feed of what changed
//! ([`Patch`]), stable cursors and a version to compare
//! ([`crate::store`] has the ruler every store presents). A backend is
//! the type that makes a store ([`crate::document::Backend`]); the
//! traits here are what a document asks of it beyond that:
//! [`Persistent`] stores reopen from bytes, [`Replicated`](crate::document::Replicated) stores take
//! each other's changes, [`BackgroundMerge`] takes a replica's changes
//! away from the document, and [`RetainedHistory`] keeps each change's
//! record. Each of the first three has a store side, which the stores
//! such a backend makes implement and name in [`Store::tier`]:
//! [`PersistentStore`], [`ReplicatedStore`] and [`BackgroundMergeStore`].
//! A store that keeps its document in memory only implements [`Store`]
//! alone. The shipped stores
//! ([`crate::store::MemoryStore`], and Automerge and Yrs behind their
//! features) are the examples.

pub use crate::document::sync::Merging;
pub use crate::store::backend::{BackgroundMerge, Persistent, RetainedHistory};
pub use crate::store::error::Result;
pub use crate::store::ids::{ElementId, ObjectId, Replaced, Side};
pub use crate::store::patch::{Patch, PatchAction};
pub use crate::store::socket::{
    BackgroundMergeStore, Capabilities, ChangeContext, Delivery, Detached, PersistentStore,
    Receipt, ReplicatedStore, Store, Tier,
};
pub use crate::store::value::{At, Element, Entry, Expand, Kind, MarkSet, PathKey, Segment};
