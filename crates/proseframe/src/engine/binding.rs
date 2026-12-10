use std::ops::Range as Indices;

#[cfg(feature = "internals")]
use crate::model::{AttrRef, Change};
use crate::model::{Result, Splice};

use crate::engine::command::{Applied, Command, Outcome};
use crate::engine::config::Rejection;
use crate::engine::editor::Editor;
use crate::engine::selection::Selection;

/// How an editor is bound (`Editor::bind`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Binding {}

impl Binding {
    /// The binding a field's editor has: no history of its own, Undo and
    /// Redo passed on ([`Outcome::Forward`]), its text's edits recorded as
    /// splices (`Editor::take_splices`), and the commands that set marks
    /// refused ([`Rejection::FormattingDisabled`]): a field is plain text.
    pub fn forwarding() -> Binding {
        Binding {}
    }
}

/// One edit made to a field's text, in the field's positions
/// ([`crate::document::Field::take_edits`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldEdit {
    /// The edit.
    pub splice: Splice,
    /// Made while an input method's composition was open: it belongs in
    /// one outer undo entry with the composition's other edits.
    pub composing: bool,
}

/// Why a value comes into a field ([`crate::document::Field::take_in`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncHint {
    /// A change from elsewhere: a peer's, a host's write, a move. The
    /// selection follows the text it was on.
    Remote,
    /// The outer document's Undo or Redo, which changed the field at this
    /// range of the new value (field positions): the caret goes to its
    /// end, where the text changed, as the field's own Undo would have
    /// put it.
    Undo(Indices<usize>),
}

impl Editor {
    /// Bind this editor to a field ([`crate::adapter::front_end::binding`]): its
    /// document's history goes off, Undo and Redo are passed on, and its
    /// text's edits are recorded as splices from here on. Its document is
    /// meant to hold one block, whose text is the field's; a block boundary
    /// reads as a line break.
    pub fn bind(&mut self, binding: Binding) {
        self.doc.set_history_enabled(false);
        self.doc.record_splices(true);
        self.bound = Some(binding);
    }

    /// Whether this editor is bound ([`Self::bind`]).
    pub fn is_bound(&self) -> bool {
        self.bound.is_some()
    }

    /// The edits this bound editor made to its text since the last call,
    /// oldest first, in the field's positions: the document's positions
    /// less one, its root marker. Empty when the editor is not bound.
    /// [`FieldEdit::composing`] says whether a composition is open now, so
    /// call this after each command, as [`TextBinding::forward`] does.
    pub fn take_splices(&mut self) -> Vec<FieldEdit> {
        let composing = self.is_composing();
        self.doc
            .take_recorded_splices()
            .into_iter()
            .map(|splice| FieldEdit { splice, composing })
            .collect()
    }

    /// The text this editor shows as a field's value: its document's text
    /// after the root marker, a block boundary as a line break.
    pub fn bound_value(&self) -> String {
        let mut out = String::new();
        for index in 0..self.doc.block_count() {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(&self.doc.block_text(index).unwrap_or_default());
        }
        out
    }

    /// Make this bound editor's text `value`, by the smallest splice that
    /// does it, off the record: nothing for [`Self::take_splices`] to hand
    /// back. A value it already shows touches nothing, and answers no
    /// change. With [`SyncHint::Remote`] the selection follows the text it
    /// was on, as a merge maps it, so a peer's insert before the caret
    /// keeps the caret on its character; with [`SyncHint::Undo`] the caret
    /// goes to the end of the range the undo changed.
    ///
    /// Refused with [`Rejection::NotBound`] on an editor that is not bound,
    /// whose history would keep the change.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn sync_from(&mut self, value: &str, hint: SyncHint) -> Result<Outcome> {
        if self.bound.is_none() {
            return Ok(Outcome::Rejected(Rejection::NotBound));
        }
        let current = self.bound_value();
        let Some(splice) = Splice::between(&current, value) else {
            return Ok(Outcome::Applied(Applied::default()));
        };
        let before = self.selection.clone();
        let log = self.doc.splices.take();
        let at = splice.at + 1;
        let applied = (|| -> Result<()> {
            if splice.delete > 0 {
                self.doc.delete(at..at + splice.delete)?;
            }
            if !splice.insert.is_empty() {
                self.doc.insert(at, &splice.insert)?;
            }
            Ok(())
        })();
        self.doc.splices = log;
        applied?;
        let undo = matches!(hint, SyncHint::Undo(_));
        match hint {
            SyncHint::Remote => {
                self.selection = match self.doc.recorded_selection() {
                    Some(record) => self.selection_from_record(record),
                    None => self.resolve_selection(self.selection.clone()),
                };
            }
            SyncHint::Undo(range) => {
                let end = (range.end + 1).min(self.doc.len());
                self.move_selection(Selection::caret(end));
            }
        }
        let mut outcome = self.finish_taking_in(before)?;
        if let Outcome::Applied(applied) = &mut outcome {
            applied.scroll_to = undo.then_some(self.selection.head());
        }
        Ok(outcome)
    }

    pub(crate) fn bound_refuses(&self, cmd: &Command) -> bool {
        self.bound.is_some()
            && matches!(
                cmd,
                Command::ToggleFormat(_)
                    | Command::ClearFormatting
                    | Command::SetLink { .. }
                    | Command::UnsetLink
                    | Command::ToggleLink { .. }
                    | Command::SetAlignment(_)
                    | Command::SetTextDirection(_)
            )
    }
}

/// One bound editor connected to one field of an outer editor
/// ([module docs](crate::adapter::front_end::binding)). It holds no editor: the host owns both and hands
/// them to each call, after each of its own commands.
///
/// ```
/// # #[cfg(feature = "automerge")] {
/// use std::collections::BTreeMap;
/// use proseframe::adapter::front_end::binding::{Binding, TextBinding};
/// use proseframe::engine::{Command, Editor, SurfaceConfig};
/// use proseframe::model::{AttrKind, AttrRef, AttrSpec, BlockSpec, Document, Schema};
///
/// let mut schema = Schema::builtin();
/// schema
///     .add_block(
///         BlockSpec::container("card")
///             .instanced()
///             .attr(AttrSpec::new("label", AttrKind::Text).single_line()),
///     )
///     .unwrap();
/// let mut config = SurfaceConfig::rich_text();
/// config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
/// let mut outer = Editor::with_document(Document::with_schema(schema), config);
/// outer.execute(Command::WrapInContainer { name: "card".into(), attrs: BTreeMap::new() }).unwrap();
/// let card = outer.document().containers()[0].clone();
///
/// let plain = SurfaceConfig::rich_text().formatting(false);
/// let mut inner = Editor::with_document(Document::in_memory(), plain);
/// inner.bind(Binding::forwarding());
/// let mut binding = TextBinding::new(AttrRef::container(&card, "label"));
///
/// let typed = inner.execute(Command::InsertText("Hi".into())).unwrap();
/// binding.after_inner(&typed, &mut inner, &mut outer).unwrap();
/// assert_eq!(outer.document().text_attr(binding.attr()), "Hi");
///
/// // Undo in the field is the outer editor's.
/// let undo = inner.execute(Command::Undo).unwrap();
/// binding.after_inner(&undo, &mut inner, &mut outer).unwrap();
/// assert_eq!(inner.bound_value(), "");
/// # }
/// ```
#[cfg(feature = "internals")]
#[derive(Clone, Debug)]
pub struct TextBinding {
    attr: AttrRef,
    composing: Option<String>,
}

#[cfg(feature = "internals")]
impl TextBinding {
    /// A binding to the field `attr` of the outer editor's document.
    pub fn new(attr: AttrRef) -> TextBinding {
        TextBinding {
            attr,
            composing: None,
        }
    }

    /// The field.
    pub fn attr(&self) -> &AttrRef {
        &self.attr
    }

    /// Bring the field's value into the bound editor, when it differs from
    /// what the editor shows ([`SyncHint::Remote`]).
    ///
    /// # Errors
    ///
    /// The engine's or the store's error.
    pub fn sync(&self, outer: &Editor, inner: &mut Editor) -> Result<Outcome> {
        let value = outer.document().text_attr(&self.attr);
        inner.sync_from(&value, SyncHint::Remote)
    }

    /// Hand what the bound editor typed since the last call to the outer
    /// editor, as one [`Command::EditTextAttr`]: one outer transaction,
    /// grouped there as typing. An input method's composition is one outer
    /// undo entry: the binding opens an outer undo group at its first edit
    /// and closes it once the composition has ended (canceling it, so no
    /// entry is left, when the composition ended where it began). When the
    /// outer editor refuses the edit (a line break in a single-line field),
    /// the bound editor is brought back to the field's value. Answers the
    /// outer outcome, `None` when there was nothing to hand over.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error.
    pub fn forward(&mut self, inner: &mut Editor, outer: &mut Editor) -> Result<Option<Outcome>> {
        let edits = inner.take_splices();
        if edits.iter().any(|e| e.composing) && self.composing.is_none() {
            self.composing = Some(outer.document().text_attr(&self.attr));
            outer.document_mut().begin_undo_group();
        }
        let outcome = if edits.is_empty() {
            None
        } else {
            let splices = edits.into_iter().map(|e| e.splice).collect();
            let outcome = outer.execute(Command::EditTextAttr {
                attr: self.attr.clone(),
                splices,
            })?;
            if !outcome.is_applied() {
                self.sync(outer, inner)?;
            }
            Some(outcome)
        };
        if !inner.is_composing() {
            self.close_composition(outer)?;
        }
        Ok(outcome)
    }

    /// Run a bound editor's forwarded Undo or Redo on the outer editor,
    /// then bring the field's value back in with the caret where the text
    /// changed ([`SyncHint::Undo`]). An undo of something other than the
    /// field leaves the bound editor alone. Answers the outer outcome.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error.
    pub fn forward_history(
        &mut self,
        command: Command,
        inner: &mut Editor,
        outer: &mut Editor,
    ) -> Result<Outcome> {
        self.forward(inner, outer)?;
        self.close_composition(outer)?;
        let before = outer.document().text_attr(&self.attr);
        let outcome = outer.execute(command)?;
        let after = outer.document().text_attr(&self.attr);
        if let Some(splice) = Splice::between(&before, &after) {
            let range = splice.at..splice.at + splice.insert_len();
            inner.sync_from(&after, SyncHint::Undo(range))?;
        }
        Ok(outcome)
    }

    /// What a host calls after each command it ran on the bound editor:
    /// a forwarded Undo or Redo runs on the outer editor
    /// ([`Self::forward_history`]), anything else hands its splices over
    /// ([`Self::forward`]). Answers the outer outcome, if anything ran
    /// there.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error.
    pub fn after_inner(
        &mut self,
        outcome: &Outcome,
        inner: &mut Editor,
        outer: &mut Editor,
    ) -> Result<Option<Outcome>> {
        match outcome.forwarded() {
            Some(command) => self
                .forward_history(command.clone(), inner, outer)
                .map(Some),
            None => self.forward(inner, outer),
        }
    }

    /// What a host calls after the outer editor changed, with the change
    /// records it gave ([`Outcome::changes`], or what a view collected): a
    /// change naming the field's side object, or one whose objects are not
    /// known, brings the field's value in ([`Self::sync`]); any other
    /// leaves the bound editor alone. Answers the bound editor's outcome
    /// when it synced.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error.
    pub fn after_outer(
        &self,
        changes: &[Change],
        outer: &Editor,
        inner: &mut Editor,
    ) -> Result<Option<Outcome>> {
        let name = self.attr.object_name();
        let touched = changes.iter().any(|c| c.objects.includes(name));
        if !touched {
            return Ok(None);
        }
        self.sync(outer, inner).map(Some)
    }

    fn close_composition(&mut self, outer: &mut Editor) -> Result<()> {
        let Some(start) = self.composing.take() else {
            return Ok(());
        };
        if outer.document().text_attr(&self.attr) == start {
            outer.document_mut().cancel_undo_group()?;
        } else {
            outer.document_mut().end_undo_group();
        }
        Ok(())
    }
}
