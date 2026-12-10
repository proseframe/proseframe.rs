use std::ops::Range;

use crate::store::ids::{ElementId, ObjectId};
use crate::store::value::{Entry, MarkSet, PathKey, Scalar};

/// One change, where it landed, and how to get there from the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// The object the action applies to.
    pub obj: ObjectId,
    /// The chain from the root down to `obj`, exclusive: each entry is
    /// an ancestor and the key or index taken from it. Empty for the
    /// root; `[(root, Key("content"))]` for the content sequence;
    /// `[(root, Key("content")), (content, Index(p))]` for the block
    /// marker at position `p`.
    ///
    /// The objects on the path are exact; an `Index` on it is
    /// informational and may be taken at any point of the log (where the
    /// marker was when the patch was made, or where it is when the log
    /// is taken: the in-memory store and Automerge differ). A reader
    /// routes on the objects.
    pub path: Vec<(ObjectId, PathKey)>,
    /// What happened there.
    pub action: PatchAction,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PatchAction {
    /// Characters were inserted into the sequence, all carrying `marks`.
    SpliceText {
        /// Where the first character went.
        index: usize,
        /// The characters.
        text: String,
        /// The marks every one of them carries.
        marks: MarkSet,
    },
    /// `len` consecutive elements were removed from a sequence or list,
    /// starting at `index`.
    DeleteSeq {
        /// The first element removed.
        index: usize,
        /// How many.
        len: usize,
    },
    /// Elements were inserted into a sequence or list: block markers in
    /// the content, scalars or objects in a list. `values[k]` sits at
    /// `index + k`. A marker's [`ElementId`] is its object's id. The marks
    /// a new marker takes from its neighbors are not reported (see
    /// [`Store::take_patches`](crate::store::Store::take_patches)).
    Insert {
        /// Where the first value went.
        index: usize,
        /// The values, each with its element's identity.
        values: Vec<(Entry, ElementId)>,
    },
    /// Marks were set or cleared over ranges of the sequence. A cleared
    /// mark is a `None` value.
    Mark {
        /// Each range, the mark's name and its value (`None`: cleared).
        ranges: Vec<(Range<usize>, String, Option<Scalar>)>,
    },
    /// A key of a map was set to a scalar or to a (new, empty) object.
    PutMap {
        /// The key.
        key: String,
        /// What it holds now.
        value: Entry,
    },
    /// A key was removed from a map.
    DeleteMap {
        /// The key.
        key: String,
    },
    /// The value at a key changed in a way no other action names, and the
    /// reader re-reads that key: two replicas put it concurrently and the
    /// store now holds both, or a replica that wrote around the socket
    /// changed it in place (Automerge's counter increment). Never emitted
    /// by a store without merge, nor by one that keeps a single value per
    /// key ([`Store::get_all`](crate::store::Store::get_all)). The same happening
    /// at a list index is not reported: the socket's reads answer the
    /// winning value, which did not change.
    Conflict {
        /// The key to re-read.
        key: String,
    },
    /// Everything may have changed: the reader re-reads the whole
    /// document. Answered alone (the only patch taken), with `obj` the
    /// root and an empty `path`, and only for a log that took a merge by a
    /// store that cannot describe what the merge did in the actions above
    /// (a Yjs store would have to translate its events against a state
    /// that no longer exists). A reader that keeps a cache rebuilds it;
    /// what it tells its own readers is "all of it changed".
    Reset,
}
