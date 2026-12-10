//! Fields shown in an editor of their own: a document whose text and
//! history belong to a field of another document.
//!
//! A caption, a callout's title, a card's label is a field of its node
//! (`crate::model::fields`): the outer document keeps it, undoes it and
//! merges it. The user edits it in place in an editor of its own, with the
//! same caret, input method and accessibility, hosted in the node's frame
//! (`crate::extension::node`). That editor is a window onto the field, as the
//! footnote editor in ProseMirror's footnote example is a window onto the
//! footnote's content. Its document is a [`crate::document::Field`]:
//!
//! - **It has no history of its own.** Undo and Redo come back as
//!   [`Outcome::Forward`](crate::engine::Outcome::Forward) for the host to
//!   run on the outer document, whose history holds the field's edits.
//! - **Its edits go out as splices**
//!   ([`crate::document::Field::take_edits`]), in the field's positions,
//!   which the host writes into the outer document as
//!   [`Command::EditTextAttr`](crate::engine::Command::EditTextAttr) (an
//!   input method's composition one outer Undo step).
//! - **Outer values come in without resetting the caret**
//!   ([`crate::document::Field::take_in`]): the smallest change that makes
//!   the field's text the value, off the record, with the selection mapped
//!   through it as a remote change maps it. After an outer Undo
//!   ([`SyncHint::Undo`]) the caret goes where the text changed, as the
//!   field's own Undo would have put it.

pub use crate::engine::binding::SyncHint;
#[cfg(feature = "internals")]
pub use crate::engine::binding::{Binding, TextBinding};
