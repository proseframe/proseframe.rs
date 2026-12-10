//! Error type for the model.

use std::fmt;

use crate::model::instances::InstanceId;
use crate::model::range::Range;
use crate::model::schema::SchemaError;

pub use crate::store::StoreError;

/// Everything that can go wrong in the model: the store's refusals plus
/// the model's own invariants (positions inside the document, the root
/// marker, valid block attributes, ...).
///
/// [`ModelError::Store`] and [`ModelError::Schema`] wrap the error that
/// caused them and print it as part of their own message, so `source()`
/// answers that error's own cause, not the error again.
#[derive(Debug)]
#[non_exhaustive]
pub enum ModelError {
    /// A refusal from the document store that is not one of the model's
    /// own kinds below (an unknown cursor, a missing object, a store
    /// invariant, bytes a store cannot load).
    Store(StoreError),
    /// Something this document's store cannot do: merging, forking or
    /// saving without the capability, or a read at a version it does
    /// not keep. The text says which.
    Unsupported(&'static str),
    /// A position that is not a valid edit position (0 is the root marker and
    /// is never editable; positions past the end are invalid).
    InvalidPosition(usize),
    /// A range that is empty where it must not be, out of bounds, or starts
    /// on the root marker.
    InvalidRange(Range),
    /// The position does not hold a block marker.
    NotABlock(usize),
    /// The first block has no block before it to join.
    RootMarker,
    /// A block or mark does not fit the document's schema (unknown type,
    /// bad parent, missing or invalid attribute), or a schema could not be
    /// built.
    Schema(SchemaError),
    /// Text cannot be inserted into an atom block (by index).
    AtomBlock(usize),
    /// No block with this index.
    UnknownBlock(usize),
    /// No range annotation with this id: neither a mark nor a payload
    /// of that name.
    UnknownAnnotation(InstanceId),
    /// A range annotation was asked for of a kind the schema does not
    /// declare [`crate::model::MarkSpec::annotated`].
    NotAnAnnotationFamily(String),
    /// No inline atom with this id: neither a sentinel nor a metadata
    /// object of that name.
    UnknownAtom(InstanceId),
    /// An inline atom was asked for of a family the schema does not
    /// declare [`crate::model::MarkSpec::atomic`].
    NotAnAtomFamily(String),
    /// No inline container with this id: neither a token nor an
    /// attribute object of that name ([`crate::model::inline`]).
    UnknownInline(InstanceId),
    /// An inline container was asked for of a type the schema does not
    /// declare ([`crate::model::Schema::add_inline`]).
    NotAnInlineFamily(String),
    /// An inline container edit the derived tree refuses, in its own
    /// words: a wrap whose range crosses a node's boundary or a block's,
    /// a restore of an instance with no token left to restore from.
    BadInlineEdit(String),
    /// A local edit that would leave an inline container's content
    /// refused by its type's content expression
    /// ([`crate::model::InlineSpec::content`]): text where the expression
    /// takes none, a child it does not take there, the last child of a
    /// node that needs one. Content a merge left refused is read, and an
    /// edit inside it is not refused.
    InlineContent {
        /// The node's type.
        family: String,
        /// The node, or `None` for one the edit was making.
        id: Option<InstanceId>,
    },
    /// A local edit would split an inline container whose type refuses
    /// to be split ([`crate::model::InlineSpec::on_split`]).
    InlineSplit {
        /// The node's type.
        family: String,
        /// The node.
        id: InstanceId,
    },
    /// No table with this id: no `table:<id>` side object.
    UnknownTable(crate::model::tables::TableId),
    /// A row or column id the table's order lists do not hold, or a cell
    /// that is not in the table's grid.
    UnknownCell(String),
    /// A table operation the grid refuses: a merge over a rectangle a
    /// cell crosses, a split of a cell that spans nothing, a delete of
    /// the last row or column.
    BadTableEdit(String),
    /// A byte offset that is not on a code point boundary or is out of range
    /// for the block.
    InvalidByteOffset {
        /// Block index.
        block: usize,
        /// UTF-8 byte offset into the block's text.
        byte: usize,
    },
    /// Two different documents were merged: `merge` takes only replicas
    /// of the same document.
    DocumentMismatch {
        /// The document merged into.
        expected: String,
        /// The document merged from.
        actual: String,
    },
    /// No field text where an [`crate::model::AttrRef`] points (named
    /// `object.key`): no side object of that name, or none holding a field
    /// text at the key. A field is made with its node, never by its first
    /// edit (`crate::model::fields`).
    UnknownField(String),
    /// The store's document does not have the shape this model expects.
    Invariant(String),
    /// A [`crate::model::Place`] or [`crate::model::TextRange`] that no
    /// longer names text in this document, or an offset that names none.
    Place(crate::model::PlaceError),
    /// Content written from code that this document does not take: what
    /// a paste would change to fit, code is refused instead. Says what.
    DoesNotFit(String),
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModelError::Store(e) => write!(f, "store: {e}"),
            ModelError::Unsupported(what) => {
                write!(f, "unsupported by this document's store: {what}")
            }
            ModelError::InvalidPosition(p) => write!(f, "invalid position {p}"),
            ModelError::InvalidRange(r) => write!(f, "invalid range {r}"),
            ModelError::NotABlock(p) => write!(f, "position {p} is not a block marker"),
            ModelError::RootMarker => write!(f, "the first block has no block before it to join"),
            ModelError::Schema(e) => write!(f, "schema: {e}"),
            ModelError::AtomBlock(i) => write!(f, "block {i} is an atom and holds no text"),
            ModelError::UnknownBlock(i) => write!(f, "no block with index {i}"),
            ModelError::UnknownAnnotation(id) => write!(f, "no annotation {id}"),
            ModelError::NotAnAnnotationFamily(name) => {
                write!(f, "{name:?} is not an annotation kind in this schema")
            }
            ModelError::UnknownAtom(id) => write!(f, "no atom {id}"),
            ModelError::NotAnAtomFamily(name) => {
                write!(f, "{name:?} is not an atomic mark family in this schema")
            }
            ModelError::UnknownInline(id) => write!(f, "no inline container {id}"),
            ModelError::NotAnInlineFamily(name) => {
                write!(f, "{name:?} is not an inline container type in this schema")
            }
            ModelError::BadInlineEdit(why) => write!(f, "{why}"),
            ModelError::InlineContent { family, id } => match id {
                Some(id) => write!(
                    f,
                    "the content of {id} would not match its type's expression"
                ),
                None => write!(
                    f,
                    "the content of a new {family:?} does not match its type's expression"
                ),
            },
            ModelError::InlineSplit { id, .. } => write!(f, "{id} cannot be split"),
            ModelError::UnknownTable(id) => write!(f, "no table {id}"),
            ModelError::UnknownCell(what) => write!(f, "no such cell: {what}"),
            ModelError::BadTableEdit(why) => write!(f, "{why}"),
            ModelError::InvalidByteOffset { block, byte } => {
                write!(f, "byte offset {byte} is not valid in block {block}")
            }
            ModelError::DocumentMismatch { expected, actual } => {
                write!(
                    f,
                    "document {actual} is not a replica of document {expected}"
                )
            }
            ModelError::UnknownField(attr) => write!(f, "no field text at {attr}"),
            ModelError::Invariant(s) => write!(f, "document invariant violated: {s}"),
            ModelError::Place(e) => e.fmt(f),
            ModelError::DoesNotFit(what) => write!(f, "this document does not take {what}"),
        }
    }
}

impl std::error::Error for ModelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ModelError::Store(e) => std::error::Error::source(e),
            ModelError::Schema(e) => std::error::Error::source(e),
            _ => None,
        }
    }
}

impl From<crate::model::PlaceError> for ModelError {
    fn from(e: crate::model::PlaceError) -> ModelError {
        ModelError::Place(e)
    }
}

/// A store's refusal as the model's: a bad position or range is the
/// model's own kind of that error (the model checks both before every
/// call, so one from the store is the same fact), a missing capability
/// is [`ModelError::Unsupported`], and everything else is
/// [`ModelError::Store`].
impl From<StoreError> for ModelError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::InvalidPosition(p) => ModelError::InvalidPosition(p),
            StoreError::InvalidRange(r) => ModelError::InvalidRange(Range::new(r.start, r.end)),
            StoreError::Unsupported(what) => ModelError::Unsupported(what),
            other => ModelError::Store(other),
        }
    }
}

impl From<SchemaError> for ModelError {
    fn from(e: SchemaError) -> Self {
        ModelError::Schema(e)
    }
}

/// Result alias used throughout the crate.
pub type Result<T> = std::result::Result<T, ModelError>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn a_wrapped_error_is_printed_once_in_the_chain() {
        let e = ModelError::Store(StoreError::Invariant("x".into()));
        assert_eq!(e.to_string(), "store: store invariant broken: x");
        assert!(e.source().is_none());
        let e = ModelError::Schema(SchemaError::UnknownMark("m".into()));
        assert_eq!(e.to_string(), "schema: unknown mark type \"m\"");
        assert!(e.source().is_none());
    }
}
