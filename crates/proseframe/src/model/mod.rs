//! Rich-text document model: blocks, formatting, annotations and
//! selective undo over a document store. Headless; a UI is built on top
//! of it and never below it.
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
        $crate::model::pub_for_internals_item! {
            $(#[$attr])* fn $name $(<$($lt),+>)? ($($args)*) $(-> $ret)? $body
        }
    )*};
}
#[allow(
    unused_imports,
    reason = "the front ends reach it by path; with neither built, nothing does"
)]
pub(crate) use pub_for_internals;

macro_rules! pub_for_internals_item {
    ([$(#[$public:meta])*] [$(#[$crate_only:meta])*] $(#[$attr:meta])* pub $($item:tt)+) => {
        #[cfg(feature = "internals")]
        $(#[$public])*
        $(#[$attr])*
        pub $($item)+
        #[cfg(not(feature = "internals"))]
        $(#[$crate_only])*
        $(#[$attr])*
        pub(crate) $($item)+
    };
    ($(#[$attr:meta])* $(pub)? fn $($item:tt)+) => {
        $crate::model::pub_for_internals_item! {
            [#[allow(missing_docs, clippy::missing_errors_doc, clippy::missing_panics_doc)]]
            [#[allow(dead_code, reason = "a write or a constructor that only suites outside the crate call")]]
            $(#[$attr])* pub fn $($item)+
        }
    };
    ($(#[$attr:meta])* pub use $($item:tt)+) => {
        $crate::model::pub_for_internals_item! { [] [] $(#[$attr])* pub use $($item)+ }
    };
    ($(#[$attr:meta])* pub $($item:tt)+) => {
        $crate::model::pub_for_internals_item! { [#[allow(missing_docs)]] [] $(#[$attr])* pub $($item)+ }
    };
}
#[allow(
    unused_imports,
    reason = "the layers above the model reach it by path; the model alone does not"
)]
pub(crate) use pub_for_internals_item;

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
pub(crate) mod letter_lists;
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
pub(crate) mod sums;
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
            fn new() -> Document {
                Document::with_schema(Schema::builtin())
            }
        }

        pub_for_internals_item! {
            fn with_schema(schema: Schema) -> Document {
                Document::with_store(Box::new(AutomergeStore::new()), schema)
                    .expect("a fresh document has the expected shape")
            }
        }

        pub_for_internals_item! {
            fn load(bytes: &[u8]) -> Result<Document> {
                Document::load_with_schema(bytes, Schema::builtin())
            }
        }

        pub_for_internals_item! {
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
