//! For a store author: the [`Store`] trait Proseframe's document layer
//! is written against, its vocabulary, and the backend traits that say
//! what else a backend can do.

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
