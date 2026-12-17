use std::fmt;

use crate::document::{Backend, Document, Error};
use crate::engine::Outcome;
use crate::engine::binding::{Binding, FieldEdit, SyncHint};
use crate::store::ChangeKind;

/// A document that is a field of another: a caption, a title, a line of
/// attribution, shown in an editor of its own while the text belongs to an
/// outer document ([`crate::adapter::front_end::binding`]).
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
    /// as a teammate's change is.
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
    /// first, in the field's positions (0 before its first letter).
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
