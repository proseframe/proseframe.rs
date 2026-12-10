use crate::store::{MemoryStore, Store, StoreError};

/// Where a document's store comes from: a type that makes a fresh one.
/// The traits beside it name what else a backend can do, so a document
/// offers only the calls its backend supports.
pub trait Backend: 'static {
    /// A fresh, empty store for a new document.
    ///
    /// # Errors
    ///
    /// The store's error.
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError>;
}

/// A backend whose stores have a persistent form: a saved document opens
/// again ([`crate::Document::open`]).
pub trait Persistent: Backend {
    /// The store a saved document's bytes hold.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidData`] for bytes this backend did not save, and
    /// the store's error.
    fn load_store(&self, bytes: &[u8]) -> Result<Box<dyn Store>, StoreError>;
}

/// A backend whose replicas take each other's changes.
pub trait Replicated: Persistent {}

/// A backend that takes another replica's changes on a private copy, away
/// from the document, and puts the copy back.
pub trait BackgroundMerge: Replicated {}

/// A backend that keeps each change's record: who made it, when, and why.
pub trait RetainedHistory: Persistent {}

/// The in-memory store ([`MemoryStore`]): editing and Undo, with no
/// persistent form, no replicas and no history.
#[derive(Clone, Copy, Debug, Default)]
pub struct Memory;

impl Backend for Memory {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(MemoryStore::new()))
    }
}

/// The Automerge store ([`crate::store::automerge::AutomergeStore`]): it
/// saves, merges on or off the owner thread, and keeps a record with each
/// change ([`crate::store::automerge::ChangeRecord`]).
#[cfg(feature = "automerge")]
#[cfg_attr(docsrs, doc(cfg(feature = "automerge")))]
#[derive(Clone, Copy, Debug, Default)]
pub struct Automerge;

#[cfg(feature = "automerge")]
impl Backend for Automerge {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(crate::store::automerge::AutomergeStore::new()))
    }
}

#[cfg(feature = "automerge")]
impl Persistent for Automerge {
    fn load_store(&self, bytes: &[u8]) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(crate::store::automerge::AutomergeStore::load(
            bytes,
        )?))
    }
}

#[cfg(feature = "automerge")]
impl Replicated for Automerge {}

#[cfg(feature = "automerge")]
impl BackgroundMerge for Automerge {}

#[cfg(feature = "automerge")]
impl RetainedHistory for Automerge {}

/// The Yrs store ([`crate::store::yrs::YrsStore`]): it saves and merges.
/// It keeps no record of who made a change or when.
#[cfg(feature = "yrs")]
#[cfg_attr(docsrs, doc(cfg(feature = "yrs")))]
#[derive(Clone, Copy, Debug, Default)]
pub struct Yrs;

#[cfg(feature = "yrs")]
impl Backend for Yrs {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(crate::store::yrs::YrsStore::new()))
    }
}

#[cfg(feature = "yrs")]
impl Persistent for Yrs {
    fn load_store(&self, bytes: &[u8]) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(crate::store::yrs::YrsStore::load(bytes)?))
    }
}

#[cfg(feature = "yrs")]
impl Replicated for Yrs {}

pub(crate) mod markers {
    #[cfg(feature = "automerge")]
    pub use super::Automerge;
    pub use super::Memory;
    #[cfg(feature = "yrs")]
    pub use super::Yrs;
}
