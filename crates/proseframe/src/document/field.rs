use std::fmt;

use crate::document::{Backend, Document, Error};
use crate::engine::Outcome;
use crate::engine::binding::{Binding, FieldEdit, SyncHint};
use crate::store::ChangeKind;

/// A document that is a field of another: a caption, a title, a line of
/// attribution, shown in an editor of its own while the text belongs to an
/// outer document ([`crate::adapter::front_end::binding`]).
///
/// [`Field::new`] binds the document. From then on:
///
/// - **It keeps no Undo history.** Undo and Redo answer
///   [`Outcome::Forward`] (a GPUI view emits `EditorEvent::ForwardUndo`),
///   for the application to run on the outer document.
/// - **Its edits are handed over** ([`Field::take_edits`]): the person's
///   typing, in the field's positions, for the application to write into
///   the outer document as it keeps the text there.
/// - **The outer value comes in without resetting the caret**
///   ([`Field::take_in`]): the smallest change that makes the field show
///   the value, recorded as no edit of the field's.
/// - **Formatting commands are refused**
///   ([`crate::engine::Rejection::FormattingDisabled`]): a field is plain
///   text, though the application may still mark it from code.
///
/// The field's text is its blocks' text, a block boundary read as a line
/// break, so a field document is meant to hold one block. What it shows need
/// not be the outer value itself: an application that shows a display of
/// it takes the display in and maps the edits back.
///
/// ```
/// use proseframe::adapter::front_end::binding::SyncHint;
/// use proseframe::document::{Field, Initial, Memory, Profile, Session};
/// use proseframe::engine::{Command, Placed};
/// use proseframe::model::Schema;
/// use proseframe::{Document, SurfaceConfig};
///
/// let profile = Profile::new("caption", Schema::builtin(), SurfaceConfig::rich_text());
/// let caption = Document::create(Memory, profile, Session::new("p-17"), Initial::new())?;
/// let field = Field::new(&caption)?;
/// field.take_in("Figure 1", SyncHint::Remote)?;
/// let end = caption.read(|read| read.end())?;
/// caption.execute(Placed::MoveTo { place: end, extend: false })?;
/// caption.execute(Command::InsertText(".".into()))?;
/// let typed = field.take_edits()?;
/// assert_eq!(typed[0].splice.at, 8);
/// assert_eq!(typed[0].splice.insert, ".");
/// let undo = caption.execute(Command::Undo)?;
/// assert_eq!(undo.forwarded(), Some(&Command::Undo));
/// # Ok::<(), proseframe::document::Error>(())
/// ```
pub struct Field<B: Backend> {
    doc: Document<B>,
}

impl<B: Backend> Clone for Field<B> {
    fn clone(&self) -> Self {
        Field {
            doc: self.doc.clone(),
        }
    }
}

impl<B: Backend> fmt::Debug for Field<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Field").field("doc", &self.doc).finish()
    }
}

impl<B: Backend> Field<B> {
    /// Bind `doc` as a field. The Undo history it had is forgotten. A
    /// document already bound stays as it is.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call on `doc` is running.
    pub fn new(doc: &Document<B>) -> Result<Field<B>, Error> {
        let shared = &*doc.shared;
        if shared.publishing.get() {
            return Err(Error::Busy);
        }
        let mut editor = shared.editor.try_borrow_mut().map_err(|_| Error::Busy)?;
        if !editor.is_bound() {
            editor.bind(Binding::forwarding());
        }
        Ok(Field { doc: doc.clone() })
    }

    /// Make the field show `value`, by the smallest change that does it.
    /// It is not an edit of the field's: [`Self::take_edits`] does not hand
    /// it back, and it is taken in whether or not the document is writable,
    /// as a teammate's change is. With [`SyncHint::Remote`] the selection
    /// follows the text it was on, so text put in before the caret keeps
    /// the caret on its letter; with [`SyncHint::Undo`] the caret goes to
    /// the end of the range the outer Undo changed. A value the field
    /// already shows changes nothing.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running; the engine's or the
    /// store's error as [`Error::Model`].
    pub fn take_in(&self, value: &str, hint: SyncHint) -> Result<Outcome, Error> {
        Ok(self.doc.run(ChangeKind::Maintenance, None, |editor| {
            editor.sync_from(value, hint)
        })??)
    }

    /// The edits made to the field's text since the last call, oldest
    /// first, in the field's positions (0 before its first letter). Each
    /// says whether an input method's composition is open now
    /// ([`FieldEdit::composing`]): the next letters of a composition join
    /// the outer document's Undo entry for it
    /// ([`crate::document::EditOptions::joining`]). Call it after each
    /// change to the field.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] when another call is running.
    pub fn take_edits(&self) -> Result<Vec<FieldEdit>, Error> {
        let shared = &*self.doc.shared;
        let mut editor = shared.editor.try_borrow_mut().map_err(|_| Error::Busy)?;
        Ok(editor.take_splices())
    }
}
