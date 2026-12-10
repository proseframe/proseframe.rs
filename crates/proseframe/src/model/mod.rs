//! Rich-text document model: blocks, formatting, annotations and
//! selective undo over a document store. Headless; a UI is built on top
//! of it and never below it.
//!
//! # The model
//!
//! A document lives in a **document store** ([`Store`](crate::store::Store), from
//! `proseframe::store`), which the backend a [`crate::Document`] is made
//! with makes: the in-memory store ([`crate::document::Memory`]),
//! Automerge (the `automerge` feature) or Yrs (the `yrs` feature).
//! [`Contents::capabilities`] says whether it can merge, fork and save.
//!
//! A document is one sequence in its store holding all text and *block
//! markers*, plus a map of free-form metadata and a map of side objects
//! ([`objects`]). Every position in the API is a Unicode code point index into
//! that sequence; a block marker counts as exactly one position. Index 0
//! is always the first block's marker, so every text position is inside a
//! block by construction. Every block keeps its own marker: removing the
//! first block removes its marker, and the next block's marker becomes
//! index 0. A [`Range`] is
//! half-open in these positions.
//!
//! Which blocks and marks a document may hold is a [`Schema`]: one
//! [`BlockSpec`] per block type and one [`MarkSpec`] per mark type, each
//! carrying the behavior an editor needs (what Enter creates, what
//! Backspace at the start does, list numbering, legal attributes, mark
//! expansion and exclusion). [`Schema::builtin`] holds paragraph, heading,
//! blockquote, the table container, code block, the two list items, the
//! two block atoms (`horizontal-rule` and `image`) and the six formatting
//! marks. A block is a [`Block`]: a type name, a parent chain (nesting,
//! outermost first) and an attribute map, stored on its marker in the
//! shape the Automerge ProseMirror bridge uses (`type`, `parents`, `attrs`);
//! [`BlockType`] is a closed *constructor* for the built-in blocks, and
//! converts only to a [`Block`].
//! [`crate::document::Edit::split`] inserts a marker,
//! [`crate::document::Edit::join`] removes one and
//! [`crate::document::Edit::set_block`] rewrites one in place.
//!
//! Formatting (bold, italic, links, ...) is the store's marks, whose
//! expansion policy comes from the schema.
//!
//! Everything beside the text is one **instance** ([`instances`]): one
//! mark named `<family>:<id>` of a family the schema declares
//! instanced, plus a [`Payload`] under that same name. Distinct mark
//! names mean concurrent instances never collide; marks follow the text
//! through splits, merges and concurrent typing; and an instance whose
//! mark no longer covers text is reported as *dangling* with its payload
//! intact, never silently lost. Ranges are always derived from the span
//! cache, never from cursors.
//!
//! An instance covers one of two things, and the schema says which. A
//! **range annotation** ([`annotations`], [`MarkSpec::annotated`])
//! covers a span of the document's own text: a comment, a highlight, a
//! suggestion. An **inline atom** ([`atoms`],
//! [`MarkSpec::atomic`]) covers exactly one [`atoms::SENTINEL`]
//! character (U+FFFC), so it is one position and every range, selection,
//! movement and undo step already knows what to do with it.
//! Block-level atoms are something else: ordinary blocks whose
//! [`BlockSpec`] says [`BlockContent::Atom`].
//!
//! An **inline container** ([`inline`], [`InlineSpec`]) is an inline node
//! that holds text and other inline nodes: two sentinels, an open and a
//! close token, each covered alone by the instance's mark with its role as
//! the mark's value, the content between them, and the attributes in the
//! side object. The tree is derived per block at read time by matching the
//! tokens, and a token a merge left unpaired is read and reported
//! ([`Contents::inline_problems`]), never repaired by writing.
//!
//! Every read (`spans`, `spans_in`, `text`, `blocks`, `block_at`,
//! `annotations`, ...) is served from an incremental span cache that is
//! updated from the store's change feed after every edit, merge, undo and
//! redo. Each of those also records a [`Change`] summary (affected block
//! range, whether structure changed, whether anything beside the text
//! changed) that the engine and a view read to invalidate only what they
//! must. Code outside reads the same records by block id, through
//! [`crate::Document::watch`] and [`crate::Document::changed`].
//!
//! Cursors ([`Cursor`]) are stable references to elements of the text.
//! Resolving one may scan the sequence (on Automerge it does), so they
//! exist for persistence (the recorded selection, references a caller
//! stores) and for undo; they are never used per frame.
//!
//! Undo is *selective*: undoing an edit applies its inverse as a fresh change
//! against the current document, preserving concurrent edits merged since.
//! See [`undo`] for the mechanism. Undo history is in memory only; it does
//! not survive a checkpoint ([`crate::Document::checkpoint`],
//! [`crate::Document::open`]).
//!
//! A **table** ([`tables`], [`tablemap`]) is a grid of cells addressed by
//! row and column **ids**: the cells are ordinary text blocks carrying
//! `table`, `row` and `col` inside a table container, and a side object
//! `table:<id>` holds the store's lists that say which rows and columns
//! there are, so two replicas that each insert a row keep both. The grid
//! a reader sees ([`TableMap`]) is *derived* — overlong and colliding
//! spans are clamped, missing slots are filled with phantom cells and a
//! cell naming a row that is gone is reported as an orphan — and the
//! derivation is never written back, so two replicas cannot race to
//! repair one table. An orphan a merge leaves is taken out of its table
//! by the merge repair, which every replica writes alike. See
//! `SCHEMA.md` §10e.
//!
//! Text layout works in UTF-8 byte offsets; [`encoding`] converts between
//! the two per block.
//!
//! See `README.md` for the API tour, invariants and measured performance,
//! and `SPIKE.md` for the design spike this crate grew out of.
//!
//! # Attribution
//!
//! [`tablemap`] and the table operations in [`tables`] are a port of
//! [prosemirror-tables](https://github.com/ProseMirror/prosemirror-tables)
//! (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke <marijnh@gmail.com>
//! and others). See `NOTICE` for the license and for what was ported.

macro_rules! pub_for_internals {
    ($(
        $(#[$attr:meta])*
        fn $name:ident $(<$($lt:lifetime),+>)? ($($args:tt)*) $(-> $ret:ty)? $body:block
    )*) => {$(
        #[cfg(feature = "internals")]
        #[allow(missing_docs, clippy::missing_errors_doc, clippy::missing_panics_doc)]
        $(#[$attr])*
        pub fn $name $(<$($lt),+>)? ($($args)*) $(-> $ret)? $body
        #[cfg(not(feature = "internals"))]
        $(#[$attr])*
        pub(crate) fn $name $(<$($lt),+>)? ($($args)*) $(-> $ret)? $body
    )*};
}
#[allow(
    unused_imports,
    reason = "the front ends reach it by path; with neither built, nothing does"
)]
pub(crate) use pub_for_internals;

macro_rules! pub_for_internals_item {
    ($(#[$attr:meta])* $(pub)? fn $($item:tt)+) => {
        #[cfg(feature = "internals")]
        $(#[$attr])*
        pub fn $($item)+
        #[cfg(not(feature = "internals"))]
        #[allow(dead_code, reason = "a write or a constructor that only suites outside the crate call")]
        $(#[$attr])*
        pub(crate) fn $($item)+
    };
    ($(#[$attr:meta])* pub use $($item:tt)+) => {
        #[cfg(feature = "internals")]
        $(#[$attr])*
        pub use $($item)+
        #[cfg(not(feature = "internals"))]
        $(#[$attr])*
        pub(crate) use $($item)+
    };
    ($(#[$attr:meta])* pub $($item:tt)+) => {
        #[cfg(feature = "internals")]
        #[allow(missing_docs)]
        $(#[$attr])*
        pub $($item)+
        #[cfg(not(feature = "internals"))]
        $(#[$attr])*
        pub(crate) $($item)+
    };
}
#[allow(
    unused_imports,
    reason = "the layers above the model reach it by path; the model alone does not"
)]
pub(crate) use pub_for_internals_item;

#[allow(
    unused_macros,
    reason = "only the GPUI front end's headless reads use it"
)]
macro_rules! pub_for_testing {
    ($(
        $(#[$attr:meta])*
        fn $name:ident $(<$($lt:lifetime),+>)? ($($args:tt)*) $(-> $ret:ty)? $body:block
    )*) => {$(
        #[cfg(feature = "testing")]
        #[allow(missing_docs, clippy::missing_errors_doc, clippy::missing_panics_doc)]
        $(#[$attr])*
        pub fn $name $(<$($lt),+>)? ($($args)*) $(-> $ret)? $body
        #[cfg(not(feature = "testing"))]
        $(#[$attr])*
        pub(crate) fn $name $(<$($lt),+>)? ($($args)*) $(-> $ret)? $body
    )*};
}
#[allow(
    unused_imports,
    reason = "a headless view read; with no front end built, nothing uses it"
)]
pub(crate) use pub_for_testing;

#[allow(
    unused_macros,
    reason = "only the GPUI front end's headless reads use it"
)]
macro_rules! pub_for_testing_item {
    ($(#[$attr:meta])* pub $($item:tt)+) => {
        #[cfg(feature = "testing")]
        #[allow(missing_docs)]
        $(#[$attr])*
        pub $($item)+
        #[cfg(not(feature = "testing"))]
        $(#[$attr])*
        pub(crate) $($item)+
    };
}
#[allow(
    unused_imports,
    reason = "a headless view read; with no front end built, nothing uses it"
)]
pub(crate) use pub_for_testing_item;

mod align;
pub mod annotations;
pub mod atoms;
pub mod blocks;
pub(crate) mod changes;
pub mod containers;
pub mod content;
mod copy;
pub mod cursor;
pub(crate) mod direction;
#[cfg(feature = "internals")]
pub mod document;
#[cfg(not(feature = "internals"))]
pub(crate) mod document;
pub mod encoding;
pub mod error;
pub mod fields;
pub mod fragment;
mod indent;
pub mod inline;
pub mod instances;
pub(crate) mod list;
pub mod marks;
pub mod objects;
mod patches;
pub mod place;
pub mod range;
pub mod ranges;
mod repair;
pub mod schema;
pub mod spans;
pub mod tablemap;
pub mod tables;
mod tabs;
#[cfg(any(test, feature = "testing"))]
#[doc(hidden)]
pub mod testing;
pub mod undo;
pub mod validate;

pub use align::Alignment;
pub use annotations::{Annotated, Annotation};
pub use atoms::Atom;
pub use blocks::{Block, BlockType, ListKind, PositionedBlock};
pub use containers::{ContainerId, ContainerRef};
pub use content::{ContentExpr, ContentMatch, ContentSyntaxError};
pub use cursor::{Anchor, AnchorRange, Cursor, RecordedSelection};
pub use direction::TextDirection;
#[cfg(feature = "internals")]
pub use document::Document;
#[cfg(not(feature = "internals"))]
pub(crate) use document::Document;
/// A document's contents as they stand, to read: what a [`crate::Read`]
/// and an [`crate::Edit`] read through, and what the engine hands the
/// providers an application gives it
/// ([`HiddenText`](crate::engine::hidden::HiddenText),
/// [`DrawnText`](crate::engine::drawn::DrawnText),
/// [`DrawnBlocks`](crate::engine::drawn::DrawnBlocks),
/// [`BlockParts`](crate::extension::BlockParts)) and a
/// [`BlockCache`](crate::engine::block_cache::BlockCache) brings up to date.
///
/// Positions are Unicode code points into one sequence of text and block
/// markers ([the model](self)). A provider reads the blocks
/// (`block_count`, `block`, `block_text`, `block_runs`), the marks, the
/// attributes, the inline containers and the side objects, and
/// [`stamp`](Contents::stamp) says whether they are in the state it last
/// read. An application writes through [`crate::Document::edit`], not here.
pub use document::Document as Contents;
pub use document::{Change, ChangeMark, DocumentId, Stamp, Touched};
pub use encoding::BlockOffset;
pub use error::{ModelError, Result};
pub use fields::{AttrRef, Splice};
pub use fragment::{
    CellBuilder, Fragment, FragmentAnnotation, FragmentAnnotationKey, FragmentAtom, FragmentBlock,
    FragmentBuilder, FragmentContainer, FragmentRun, FragmentToken, RowBuilder, RunsBuilder,
    TableBuilder,
};
pub use indent::HangingIndent;
pub use inline::{
    InlineChild, InlineFault, InlineFragment, InlineItem, InlineProblem, InlineRef, InlineRepair,
    InlineToken,
};
pub use instances::{InstanceId, InstanceKind, Payload, TokenRole};
pub use list::{ListMarker, ListNumbering};
pub use marks::{Expansion, Mark, UNKNOWN_MARK_ATTR};
pub use objects::ObjectValue;
pub use place::{BlockId, BlockRef, Place, PlaceError, PlainText, RunRef, TextRange, Unit};
pub use range::Range;
pub use ranges::{saved_range_cursors, saved_range_key};
pub use schema::{
    AttrKind, AttrSpec, AttrValue, BackspaceAtStart, BlockContent, BlockSpec, DeleteFromOutside,
    Enter, EnterOnEmpty, InlineSpec, InnerEdge, ListStyle, MarkSpec, OnSplit, PasteOpen, Schema,
    SchemaError, TokenBoundary, TokenSide, WhenEmpty, builtin,
};
pub use spans::{Span, TextRun};
pub use tablemap::{CellRect, CellRef, MAX_GRID_SLOTS, TableMap};
pub use tables::{
    COL_ATTR, COLSPAN_ATTR, HEADER_ATTR, MAX_TABLE_CELLS, ROW_ATTR, ROWSPAN_ATTR, TABLE_ATTR,
    TableId,
};
pub use tabs::{TabKind, TabStop, TabStops};
pub_for_internals_item! {
    pub use tables::TableMaps;
}
pub use validate::Malformed;

#[cfg(feature = "automerge")]
mod automerge_constructors {
    use crate::store::automerge::AutomergeStore;

    use crate::model::document::Document;
    use crate::model::error::Result;
    use crate::model::schema::Schema;

    impl Default for Document {
        fn default() -> Self {
            Document::new()
        }
    }

    impl Document {
        pub_for_internals_item! {
            /// A fresh document on an Automerge store under the built-in
            /// schema: a single empty default block (a paragraph) and a new
            /// id.
            fn new() -> Document {
                Document::with_schema(Schema::builtin())
            }
        }

        pub_for_internals_item! {
            /// A fresh document on an Automerge store under `schema`: a
            /// single empty block of the schema's default type and a new id.
            #[cfg_attr(
                feature = "internals",
                expect(
                    clippy::missing_panics_doc,
                    reason = "the expects state invariants of a fresh store; no argument reaches them"
                )
            )]
            fn with_schema(schema: Schema) -> Document {
                Document::with_store(Box::new(AutomergeStore::new()), schema)
                    .expect("a fresh document has the expected shape")
            }
        }

        pub_for_internals_item! {
            /// Load a document saved with [`Document::save`] under the
            /// built-in schema. The loaded replica gets a fresh actor id and
            /// an empty undo history.
            ///
            /// # Errors
            ///
            /// [`ModelError::Store`](crate::model::ModelError::Store) for bytes that are
            /// not a saved document, and
            /// [`ModelError::Invariant`](crate::model::ModelError::Invariant) for one
            /// without the model's layout.
            fn load(bytes: &[u8]) -> Result<Document> {
                Document::load_with_schema(bytes, Schema::builtin())
            }
        }

        pub_for_internals_item! {
            /// [`Document::load`] under `schema`. Bytes that are not a saved
            /// document are [`ModelError::Store`](crate::model::ModelError::Store).
            ///
            /// Automerge's bytes only: this is the adapter's `load` followed by
            /// [`Document::open`], which is how a document saved on any other
            /// store that persists is opened.
            ///
            /// # Errors
            ///
            /// As [`Document::load`].
            fn load_with_schema(bytes: &[u8], schema: Schema) -> Result<Document> {
                let store = AutomergeStore::load(bytes)?;
                Document::open(Box::new(store), schema)
            }
        }
    }
}

#[cfg(any(test, feature = "testing"))]
pub(crate) mod default_choice {
    use crate::model::document::Document;
    use crate::model::error::Result;
    use crate::model::schema::Schema;

    #[cfg(feature = "automerge")]
    pub(crate) const NAME: Option<&str> = Some(crate::store::automerge::AutomergeStore::NAME);
    #[cfg(not(feature = "automerge"))]
    pub(crate) const NAME: Option<&str> = None;

    #[cfg(feature = "automerge")]
    pub(crate) fn store() -> Option<Box<dyn crate::store::Store>> {
        Some(Box::new(crate::store::automerge::AutomergeStore::new()))
    }
    #[cfg(not(feature = "automerge"))]
    pub(crate) fn store() -> Option<Box<dyn crate::store::Store>> {
        None
    }

    #[cfg(feature = "automerge")]
    pub(crate) fn with_schema(schema: Schema) -> Option<Document> {
        Some(Document::with_schema(schema))
    }
    #[cfg(not(feature = "automerge"))]
    pub(crate) fn with_schema(_schema: Schema) -> Option<Document> {
        None
    }

    #[cfg(feature = "automerge")]
    pub(crate) fn load(bytes: &[u8]) -> Option<Result<Box<dyn crate::store::Store>>> {
        Some(
            crate::store::automerge::AutomergeStore::load(bytes)
                .map(|s| Box::new(s) as Box<dyn crate::store::Store>)
                .map_err(Into::into),
        )
    }
    #[cfg(not(feature = "automerge"))]
    pub(crate) fn load(_bytes: &[u8]) -> Option<Result<Box<dyn crate::store::Store>>> {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn document_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<crate::model::Document>();
    }
}
