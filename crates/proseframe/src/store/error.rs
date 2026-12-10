use std::fmt;
use std::ops::Range;

use crate::store::ids::ObjectId;

/// A store's refusal. Every fallible trait method answers one of these.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StoreError {
    /// A position past the end of the sequence (or, for an insert, past
    /// the end plus one).
    InvalidPosition(usize),
    /// A range that is inverted or reaches past the end.
    InvalidRange(Range<usize>),
    /// A cursor whose element this store never issued; its string form.
    InvalidCursor(String),
    /// An index past the end of a list.
    InvalidIndex(usize),
    /// An object id this store does not hold.
    NoSuchObject(ObjectId),
    /// The object at that id is not what the call needs (a list read on
    /// a map, a key put on a list).
    WrongKind(ObjectId),
    /// A value that is a scalar where an object was needed.
    NotAnObject,
    /// Something this store cannot do: a capability it does not have, or
    /// a read at a version it no longer holds. The text says which.
    Unsupported(&'static str),
    /// A merge between stores of different kinds or of different
    /// documents.
    Mismatch(String),
    /// Bytes a store cannot read as one of its documents: damaged (a torn
    /// write, bit rot), crafted, or written by something else. The text
    /// says what was wrong.
    InvalidData(String),
    /// The store found itself in a state it never expects. A bug.
    Invariant(String),
}

/// `Result` with a [`StoreError`].
pub type Result<T> = std::result::Result<T, StoreError>;

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::InvalidPosition(p) => write!(f, "invalid position {p}"),
            StoreError::InvalidRange(r) => write!(f, "invalid range {}..{}", r.start, r.end),
            StoreError::InvalidCursor(c) => write!(f, "invalid cursor {c}"),
            StoreError::InvalidIndex(i) => write!(f, "invalid list index {i}"),
            StoreError::NoSuchObject(id) => write!(f, "no object {id}"),
            StoreError::WrongKind(id) => write!(f, "object {id} is not of the kind this needs"),
            StoreError::NotAnObject => f.write_str("a scalar where an object was needed"),
            StoreError::Unsupported(what) => write!(f, "unsupported by this store: {what}"),
            StoreError::Mismatch(why) => write!(f, "stores do not match: {why}"),
            StoreError::InvalidData(why) => write!(f, "not a document this store reads: {why}"),
            StoreError::Invariant(why) => write!(f, "store invariant broken: {why}"),
        }
    }
}

impl std::error::Error for StoreError {}
