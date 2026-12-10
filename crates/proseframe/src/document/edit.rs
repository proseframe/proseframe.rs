use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;

use crate::document::Error;
use crate::document::observe::What;
use crate::engine::drawn::TextEnd;
use crate::engine::plugin::{Followed, Request};
use crate::engine::{Command, Editor, Outcome};
use crate::model;
use crate::model::fields::{AttrRef, Splice};
use crate::model::tablemap::Axis;
use crate::model::tables::AxisId;
use crate::model::{
    Anchor, AnchorRange, Annotation, AttrValue, Block, BlockId, BlockRef, CellRef, ChangeMark,
    ContainerId, Fragment, InlineFragment, InlineRepair, InstanceId, Mark, ObjectValue, Payload,
    Place, PlaceError, PlainText, Range, TableId, TextRange,
};
use crate::store::{ChangeKind, ObjectId, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Door {
    Undoable,
    Joining,
    Maintenance,
    OutsideUndo,
}

/// How an edit from code is recorded ([`crate::Document::edit`]), and
/// why it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditOptions {
    pub(crate) door: Door,
    pub(crate) reason: String,
}

impl EditOptions {
    /// An edit the person can take back: one Undo entry of its own, never
    /// joined with the typing before or after it. A composition in
    /// progress is finished first, so its letters are an Undo entry of
    /// their own too.
    pub fn undoable(reason: impl Into<String>) -> EditOptions {
        EditOptions {
            door: Door::Undoable,
            reason: reason.into(),
        }
    }

    /// An edit that belongs to the newest Undo entry: its writes join that
    /// entry, so one Undo takes back both. This is for a step that finishes
    /// what the person just did, such as settling a citation after the
    /// keystroke that emptied it, or the next letters of a composition
    /// typed in a field another editor shows. With no Undo entry to join,
    /// it is an entry of its own, as [`Self::undoable`] makes. A
    /// composition in progress is finished first, so the entry it joins is
    /// the composition's.
    pub fn joining(reason: impl Into<String>) -> EditOptions {
        EditOptions {
            door: Door::Joining,
            reason: reason.into(),
        }
    }

    /// An edit the person never made and must not take back, such as a
    /// value the application derives from the text: no Undo entry. The
    /// person's Undo and Redo apply over it, as over a teammate's change.
    /// It runs at once, even during a composition, whose letters and Undo
    /// entry it leaves alone. To wait for a composition to finish, use
    /// [`crate::Document::after_composition`].
    ///
    /// A maintenance edit that fails is rolled back whole, as an undoable
    /// one is: a repair that cannot finish leaves the document as it
    /// found it.
    pub fn maintenance(reason: impl Into<String>) -> EditOptions {
        EditOptions {
            door: Door::Maintenance,
            reason: reason.into(),
        }
    }

    /// An edit the person made that Undo must skip, such as a mark the
    /// application puts on text for them: it is recorded as their edit,
    /// with their authorship, but makes no Undo entry. The person's Undo
    /// and Redo apply over it, as over a teammate's change, and typing
    /// before and after it undoes as typing. It runs at once, even during
    /// a composition, whose letters and Undo entry it leaves alone. To
    /// wait for a composition to finish, use
    /// [`crate::Document::after_composition`].
    ///
    /// An outside-Undo edit that fails is rolled back whole, as an
    /// undoable one is.
    pub fn outside_undo(reason: impl Into<String>) -> EditOptions {
        EditOptions {
            door: Door::OutsideUndo,
            reason: reason.into(),
        }
    }

    /// Why the edit was made, as its change record keeps it.
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Whether the edit makes an Undo entry.
    pub fn is_undoable(&self) -> bool {
        matches!(self.door, Door::Undoable | Door::Joining)
    }

    pub(crate) fn kind(&self) -> ChangeKind {
        match self.door {
            Door::Undoable | Door::Joining | Door::OutsideUndo => ChangeKind::Edit,
            Door::Maintenance => ChangeKind::Maintenance,
        }
    }
}

/// Where whole blocks go ([`Edit::insert_blocks`], [`Edit::insert_table`]):
/// before or after a block, never inside one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    /// Just before this block.
    Before(BlockId),
    /// Just after this block.
    After(BlockId),
}

#[derive(Clone, Copy, Debug)]
struct Step {
    at: usize,
    removed: usize,
    inserted: usize,
    keep_left: bool,
}

impl Step {
    fn map(self, pos: usize) -> Option<usize> {
        let end = self.at + self.removed;
        if pos < self.at || (pos == self.at && (self.removed > 0 || self.keep_left)) {
            Some(pos)
        } else if pos >= end {
            Some(pos - self.removed + self.inserted)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Stale {
    step: usize,
    start: usize,
    gone: bool,
}

#[derive(Debug, Default)]
struct Moves {
    steps: Vec<Step>,
    stale: HashMap<(ObjectId, u64), Stale>,
}

/// The writer an edit from code gets ([`crate::Document::edit`]): writes
/// that take [`Place`]s and [`TextRange`]s and answer where their text
/// went, and every read of the document as its writes so far left it. It
/// has no store, save, merge or Undo controls; its borrow ends with the
/// closure.
///
/// **A place read before a write moves through it.** Inside one edit, a
/// place or range read beforehand (from the document, or answered by an
/// earlier write) is carried through this edit's own earlier writes, so
/// several writes from one reading land where they were meant in any
/// order: deleting every match of a word works front to back as well as
/// back to front. A place at the spot where text went in moves after it;
/// a place at the spot where a paragraph is split stays at the end of the
/// first half. A place inside text this edit removed, or in a paragraph
/// it removed, is refused.
///
/// **A stale place is refused.** A place whose paragraph changed in some
/// other way since it was read (a teammate's change, typing, an earlier
/// edit) is refused with [`PlaceError::Changed`]; nothing is written
/// somewhere else. Read again. Reads ([`Self::read`]) take places as the
/// document is now; [`Self::moved`] carries an older place forward first.
///
/// **Content is checked.** A fragment or block type the document's schema
/// or surface does not take is refused ([`model::ModelError::Schema`],
/// [`model::ModelError::DoesNotFit`] and their kin), where a paste of the same
/// content would be made to fit. Blocks the application puts in itself,
/// which the surface does not let the person write, go in as
/// [`SchemaOnly`], checked against the schema alone.
///
/// **A plugin's follow-up.** [`crate::document::Plugin::after_edit`] gets
/// this writer inside the command's Undo entry, with what the command was,
/// the range a composition wrote and what changed ([`Self::followed`]).
pub struct Edit<'a> {
    editor: &'a mut Editor,
    moves: Moves,
    followed: Option<Followed<'a>>,
    since: ChangeMark,
}

impl<'a> Edit<'a> {
    pub(crate) fn new(editor: &'a mut Editor) -> Edit<'a> {
        let since = editor.document().change_mark();
        Edit {
            editor,
            moves: Moves::default(),
            followed: None,
            since,
        }
    }

    pub(crate) fn following(
        editor: &'a mut Editor,
        followed: Followed<'a>,
        since: ChangeMark,
    ) -> Edit<'a> {
        Edit {
            editor,
            moves: Moves::default(),
            followed: Some(followed),
            since,
        }
    }

    /// Every read of the document, as this edit's writes so far left it:
    /// its blocks, places, text, marks, anchors and the selection. A
    /// place read here is a place in the document as it is now;
    /// [`Self::moved`] carries one read before a write forward first.
    pub fn read(&self) -> super::Read<'_> {
        super::Read::new(self.editor)
    }

    /// What this edit follows, for a plugin's
    /// [`crate::document::Plugin::after_edit`]: the command or composition
    /// it was asked for, the command that ran, the text a composition
    /// left, and what changed since. In an edit from code only
    /// [`FollowUp::changes`] says anything.
    pub fn followed(&self) -> FollowUp<'_> {
        let committed = self
            .followed
            .and_then(|followed| followed.committed)
            .map(|range| {
                let len = self.doc().len();
                self.range_at(range.start.min(len), range.end.min(len))
            });
        FollowUp {
            request: self.followed.map(|followed| followed.request),
            ran: self.followed.and_then(|followed| followed.ran),
            committed,
            changes: match self.doc().touches_since(self.since) {
                Some(records) => What::of(records),
                None => What::default(),
            },
        }
    }

    /// Run `command` at the selection, inside this edit: its writes belong
    /// to the edit's Undo entry, its reason and its change record. This is
    /// how code runs an engine command with a reason of its own, or as part
    /// of a step the person already took ([`EditOptions::joining`]), on
    /// every path that writes: an edit from code ([`crate::Document::edit`]),
    /// a plugin's [`crate::document::Plugin::after_edit`] and a feature's
    /// command ([`crate::document::Feature::command`]).
    ///
    /// To run it somewhere else, move the selection first with a command
    /// that moves: [`crate::engine::Placed::MoveTo`] takes a [`Place`], and
    /// a second one with `extend` selects up to another.
    ///
    /// In an edit from code it is asked of the plugins as a key is. In a
    /// plugin's `after_edit` and in a feature's command it is a command run
    /// inside another, and no plugin is asked again. Places are not carried
    /// through it: a place read before it is good while its paragraph is
    /// unchanged. Undo and Redo fail here, as they do inside any command.
    ///
    /// ```
    /// use proseframe::document::{EditOptions, Initial, Memory, Profile, Session};
    /// use proseframe::engine::{Command, Placed};
    /// use proseframe::model::{Fragment, Mark, Schema};
    /// use proseframe::{Document, SurfaceConfig};
    ///
    /// let profile = Profile::new("notes", Schema::builtin(), SurfaceConfig::rich_text());
    /// let content = Fragment::build(|f| {
    ///     f.paragraph().text("Agenda for Monday");
    /// });
    /// let initial = Initial::new().content(content);
    /// let doc = Document::create(Memory, profile, Session::new("p-17"), initial)?;
    /// doc.edit(EditOptions::undoable("Bold the title"), |edit| {
    ///     let start = edit.read().start();
    ///     let end = start.after(6)?;
    ///     edit.execute(Placed::MoveTo { place: start, extend: false })?;
    ///     edit.execute(Placed::MoveTo { place: end, extend: true })?;
    ///     edit.execute(Command::ToggleFormat(Mark::flag("bold")))
    /// })?;
    /// let title = doc.read(|read| read.marks_at(&read.start()))??;
    /// assert!(title.contains(&Mark::flag("bold")));
    /// # Ok::<(), proseframe::document::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, as [`Error::Model`]. A refused
    /// command is `Ok(Outcome::Rejected(..))`.
    pub fn execute(&mut self, command: impl Into<Command>) -> Result<Outcome, Error> {
        let command = command.into();
        self.moves = Moves::default();
        self.editor.follow_recorded_selection();
        let nested = self.followed.is_some();
        if nested {
            self.editor.depth += 1;
        }
        let outcome = self.editor.execute(command);
        if nested {
            self.editor.depth -= 1;
        }
        Ok(outcome?)
    }

    /// Put the selection at `selection`, in the document as this edit's
    /// writes so far left it: the selection [`super::Read::selection`]
    /// reads, with each end's offset into a drawn run
    /// ([`crate::engine::drawn::TextEnd`]). It is taken as it is given,
    /// resolved only to the nearest selection the document can hold (an
    /// end inside a block atom or past the end comes back to text), where
    /// [`crate::engine::Placed::MoveTo`] through [`Self::execute`] moves
    /// the head the way a press does, onto the nearest caret stop.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error, as [`Error::Model`].
    pub fn select(&mut self, selection: crate::engine::Selection) -> Result<(), Error> {
        self.editor.set_selection(selection)?;
        Ok(())
    }

    /// Ask every drawn-text and hidden-text provider again, because their
    /// answers changed for a reason of the application's own inside this
    /// edit: what the providers draw from (a library entry, a style) was
    /// changed beside the document, a setting beside it switched, or a
    /// section was folded. A selection now inside hidden text moves to its
    /// edge. Reads in this edit and after it see the new answers, and a
    /// view takes them in at its next sync. A change to the document needs
    /// no call: the providers are asked again after every one.
    pub fn redraw(&mut self) {
        self.editor.rehide();
        self.editor.redraw();
    }

    /// Draw `preview` where it says, in place of the preview there was, or
    /// take it away with `None` ([`crate::engine::drawn`], "A preview"): what
    /// a command would put in at the caret, such as the reference a search
    /// has highlighted. It is not text and this call writes nothing: the
    /// document, its Undo, the selection and every provider's answer stay as
    /// they are, and it is not stored or sent. There is one preview per
    /// document, drawn in every view of it, and an edit or a merge before it
    /// moves it. Replacing it lays out again only the blocks it left and
    /// entered, at each view's next sync, so a host replaces it on every
    /// keystroke. A place that is no caret position of a textblock's text,
    /// or is inside hidden text, draws nothing. [`super::Read::drawn`] reads
    /// it back.
    pub fn preview(&mut self, preview: Option<crate::engine::drawn::DrawnPreview>) {
        self.editor.set_drawn_preview(preview);
    }

    /// Keep this edit's writes out of the Undo entry before it: however
    /// soon after that entry they come, and however near its text, they
    /// start an entry of their own. For a feature's command whose writes
    /// must go back on their own, as when they go back with a change the
    /// application made beside the document.
    pub fn start_undo_entry(&mut self) {
        self.editor.doc.close_history();
    }
}

/// What an edit follows ([`Edit::followed`]).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FollowUp<'a> {
    /// The command as it was asked for, or a composition. `None` in an
    /// edit from code.
    pub request: Option<Request<'a>>,
    /// The command that ran, after any plugin's
    /// [`crate::document::Plugin::rewrite`]. `None` for a composition and
    /// in an edit from code.
    pub ran: Option<&'a Command>,
    /// The text a composition left, where it is now: what a plugin applies
    /// to composed text what it applies to typed text with. Empty when the
    /// composition was cleared. `None` for a command and in an edit from
    /// code.
    pub committed: Option<TextRange>,
    /// What changed since the command, the composition or the edit began,
    /// by block id: the request's writes and every write since.
    pub changes: What,
}

/// A place or a range: what [`Edit::moved`] carries through an edit's
/// writes.
pub trait Carried: Sized + carried::Sealed {}

mod carried {
    use crate::model::{Place, PlaceError, TextRange};

    pub trait Sealed: Sized {
        fn carry(&self, edit: &super::Edit<'_>) -> Result<Self, PlaceError>;
    }

    impl Sealed for Place {
        fn carry(&self, edit: &super::Edit<'_>) -> Result<Place, PlaceError> {
            let pos = edit.position(self)?;
            Ok(edit.doc().place_at_position(pos))
        }
    }

    impl Sealed for TextRange {
        fn carry(&self, edit: &super::Edit<'_>) -> Result<TextRange, PlaceError> {
            let r = edit.positions(self)?;
            Ok(edit.range_at(r.start, r.end))
        }
    }
}

impl Carried for Place {}
impl Carried for TextRange {}

/// Content [`Edit::insert_fragment`] puts in: a [`Fragment`] of whole
/// blocks, or an [`InlineFragment`] of text and inline nodes.
pub trait Insertable: insertable::Sealed {}

mod insertable {
    use crate::engine::Editor;
    use crate::model::{self, Fragment, InlineFragment};

    pub trait Sealed {
        fn insert_at(&self, editor: &mut Editor, pos: usize) -> model::Result<()>;
    }

    impl Sealed for Fragment {
        fn insert_at(&self, editor: &mut Editor, pos: usize) -> model::Result<()> {
            editor.insert_fragment_at(pos, self).map(|_| ())
        }
    }

    impl Sealed for InlineFragment {
        fn insert_at(&self, editor: &mut Editor, pos: usize) -> model::Result<()> {
            editor.doc.insert_inline_fragment(pos, self).map(|_| ())
        }
    }
}

impl Insertable for Fragment {}
impl Insertable for InlineFragment {}

/// Blocks [`Edit::insert_blocks`] puts in whole: a [`Fragment`], checked
/// as code's content is, against the schema and the surface, or a
/// [`SchemaOnly`] fragment, checked against the schema alone.
pub trait WholeBlocks: whole_blocks::Sealed {}

/// A fragment of blocks the application puts in itself, which the person
/// could not type or paste there: a label the surface does not let them
/// write, for one. [`Edit::insert_blocks`] checks it against the schema
/// only, as [`Edit::split`] and [`Edit::set_block`] check a block type,
/// and never against the profile's surface.
#[derive(Clone, Copy, Debug)]
pub struct SchemaOnly<'a>(pub &'a Fragment);

mod whole_blocks {
    use crate::engine::Editor;
    use crate::model::{self, Fragment};

    pub trait Sealed {
        fn insert_whole(&self, editor: &mut Editor, pos: usize) -> model::Result<Vec<usize>>;
    }

    impl Sealed for Fragment {
        fn insert_whole(&self, editor: &mut Editor, pos: usize) -> model::Result<Vec<usize>> {
            editor.insert_whole_blocks(pos, None, self, true)
        }
    }

    impl Sealed for super::SchemaOnly<'_> {
        fn insert_whole(&self, editor: &mut Editor, pos: usize) -> model::Result<Vec<usize>> {
            editor.insert_whole_blocks(pos, None, self.0, false)
        }
    }
}

impl WholeBlocks for Fragment {}
impl WholeBlocks for SchemaOnly<'_> {}

/// What [`Edit::save_range`] saves: a [`TextRange`], or an
/// [`AnchorRange`], whose ends keep naming the characters they stood on
/// after those characters are deleted.
pub trait Savable: savable::Sealed {}

mod savable {
    use crate::document::Error;
    use crate::model::{AnchorRange, TextRange};

    pub trait Sealed {
        fn save(&self, edit: &mut super::Edit<'_>, name: &str) -> Result<(), Error>;
    }

    impl Sealed for TextRange {
        fn save(&self, edit: &mut super::Edit<'_>, name: &str) -> Result<(), Error> {
            let r = edit.positions(self)?;
            edit.unmoved(|ed| ed.doc.save_range(name, r))
        }
    }

    impl Sealed for AnchorRange {
        fn save(&self, edit: &mut super::Edit<'_>, name: &str) -> Result<(), Error> {
            let start = edit.doc().cursor_of_anchor(&self.start)?;
            let end = edit.doc().cursor_of_anchor(&self.end)?;
            edit.unmoved(|ed| ed.doc.save_cursor_range(name, &start, &end))
        }
    }
}

impl Savable for TextRange {}
impl Savable for AnchorRange {}

impl Deref for Edit<'_> {
    type Target = model::Contents;

    fn deref(&self) -> &model::Contents {
        self.editor.document()
    }
}

macro_rules! place_reads {
    ($reader:ty) => {
        impl $reader {
            /// Every block, in document order.
            pub fn blocks(&self) -> impl Iterator<Item = BlockRef<'_>> + '_ {
                self.places().block_refs()
            }

            /// The block with this id, when the document has it.
            pub fn block(&self, id: &BlockId) -> Option<BlockRef<'_>> {
                self.places().block_ref(id)
            }

            /// The first block.
            pub fn first_block(&self) -> BlockRef<'_> {
                self.places().first_block_ref()
            }

            /// The last block.
            pub fn last_block(&self) -> BlockRef<'_> {
                self.places().last_block_ref()
            }

            /// The start of the first block's text.
            pub fn start(&self) -> Place {
                self.places().start_place()
            }

            /// The end of the last block's text.
            pub fn end(&self) -> Place {
                self.places().end_place()
            }

            /// The whole document's text as one range.
            pub fn everything(&self) -> TextRange {
                self.places().everything()
            }

            /// The range between two places, whichever comes first.
            ///
            /// # Errors
            ///
            /// Either place's [`PlaceError`].
            pub fn range(&self, a: &Place, b: &Place) -> Result<TextRange, PlaceError> {
                self.places().range_between(a, b)
            }

            /// The text of `range`, its paragraphs separated by one line break, as
            /// [`PlainText`] separates them.
            ///
            /// # Errors
            ///
            /// The [`PlaceError`] of an end whose paragraph changed or went.
            pub fn text_of(&self, range: &TextRange) -> Result<String, PlaceError> {
                self.places().text_of(range)
            }

            /// The text as one plain string, with what turns offsets in it back
            /// into ranges.
            pub fn plain_text(&self) -> PlainText {
                self.places().plain_text()
            }

            /// The first occurrence of `text`, matched exactly. A match never
            /// crosses from one paragraph into the next.
            pub fn find(&self, text: &str) -> Option<TextRange> {
                self.places().find_text(text)
            }

            /// Every occurrence of `text` that does not overlap an earlier one,
            /// in document order.
            pub fn find_all(&self, text: &str) -> Vec<TextRange> {
                self.places().find_all_text(text)
            }

            /// The formatting of the character after `place`; none at the end of
            /// its paragraph.
            ///
            /// # Errors
            ///
            /// The place's [`PlaceError`].
            pub fn marks_at(&self, place: &Place) -> Result<BTreeSet<Mark>, PlaceError> {
                self.places().marks_at_place(place)
            }

            /// The range annotations over the character after `place`.
            ///
            /// # Errors
            ///
            /// The place's [`PlaceError`].
            pub fn annotations_at(&self, place: &Place) -> Result<Vec<InstanceId>, PlaceError> {
                self.places().annotations_at_place(place)
            }

            /// The content of `range` as a value: its blocks, their runs, and the
            /// annotations and containers they carry. Nothing is left out for
            /// being hidden, as a copy for the clipboard leaves it out.
            ///
            /// # Errors
            ///
            /// The [`PlaceError`] of an end whose paragraph changed or went.
            pub fn fragment(&self, range: &TextRange) -> Result<Fragment, PlaceError> {
                let positions = self.places().range_positions(range)?;
                Ok(self.editor().fragment_of(positions))
            }

            /// The range saved under `name` ([`Edit::save_range`]), where its
            /// text is now.
            pub fn saved_range(&self, name: &str) -> Option<TextRange> {
                let doc = self.places();
                doc.saved_range(name).map(|r| doc.range_at_positions(r))
            }

            /// Every saved range, by name.
            pub fn saved_ranges(&self) -> Vec<(String, TextRange)> {
                let doc = self.places();
                doc.saved_ranges()
                    .into_iter()
                    .map(|(name, r)| (name, doc.range_at_positions(r)))
                    .collect()
            }

            /// An anchor at `place`: a place the document keeps current
            /// through every later change, Undo and Redo included.
            ///
            /// # Errors
            ///
            /// The place's [`PlaceError`].
            pub fn anchor(&self, place: &Place) -> Result<Anchor, PlaceError> {
                self.places().anchor_at_place(place)
            }

            /// Anchors at both ends of `range`.
            ///
            /// # Errors
            ///
            /// The [`PlaceError`] of either end.
            pub fn anchor_range(&self, range: &TextRange) -> Result<AnchorRange, PlaceError> {
                self.places().anchor_range_at(range)
            }

            /// The anchor an anchor's string (`to_string()`) was written
            /// from, current again. A cursor string saved by Proseframe 0.2
            /// reads too.
            ///
            /// # Errors
            ///
            /// [`PlaceError::NotHere`] for a string that names nothing in
            /// this document.
            pub fn anchor_from_str(&self, saved: &str) -> Result<Anchor, PlaceError> {
                self.places().anchor_from_saved(saved)
            }

            /// Where `anchor` is now. When its character was deleted, the
            /// place of the next character that survived.
            ///
            /// # Errors
            ///
            /// [`PlaceError::NotHere`] for an anchor another document
            /// handed out.
            pub fn place_of(&self, anchor: &Anchor) -> Result<Place, PlaceError> {
                self.places().place_of_anchor(anchor)
            }

            /// Where `anchors` is now; empty where its text was when every
            /// character of it was deleted.
            ///
            /// # Errors
            ///
            /// As [`Self::place_of`].
            pub fn range_of(&self, anchors: &AnchorRange) -> Result<TextRange, PlaceError> {
                self.places().range_of_anchors(anchors)
            }

            /// Where the inline container `id` stands: from its open token
            /// to just past its close token, each token one character of
            /// its paragraph. Its content is the range one character in
            /// from each end. `None` when the document has no such
            /// container.
            pub fn inline_range(&self, id: &InstanceId) -> Option<TextRange> {
                let doc = self.places();
                doc.inline(id)
                    .map(|node| doc.range_at_positions(node.range()))
            }

            /// The place a selection end stands at
            /// ([`super::Read::selection`]): where code writes at the
            /// caret, or at an end it kept from an earlier read of the
            /// selection. An end's offset into a drawn run is no part of a
            /// place: the place is where the run is drawn.
            pub fn place_of_end(&self, end: &TextEnd) -> Place {
                self.places().place_at_position(end.pos)
            }
        }
    };
}

place_reads!(super::Read<'_>);

impl super::Read<'_> {
    fn places(&self) -> &model::Document {
        self.editor.document()
    }

    fn editor(&self) -> &Editor {
        self.editor
    }
}

impl std::fmt::Debug for Edit<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Edit")
            .field("document", self.editor.document())
            .finish()
    }
}

impl<'a> Edit<'a> {
    pub(super) fn doc(&self) -> &model::Document {
        self.editor.document()
    }

    fn position(&self, place: &Place) -> Result<usize, PlaceError> {
        let refused = match self.doc().place_position(place) {
            Ok(pos) => return Ok(pos),
            Err(e @ (PlaceError::Changed { .. } | PlaceError::Gone { .. })) => e,
            Err(e) => return Err(e),
        };
        let key = (place.block().object().clone(), place.revision());
        let Some(stale) = self.moves.stale.get(&key) else {
            return Err(refused);
        };
        let gone = || PlaceError::Gone {
            block: place.block().clone(),
        };
        if stale.gone {
            return Err(gone());
        }
        let mut pos = stale.start + 1 + place.offset();
        for step in &self.moves.steps[stale.step..] {
            pos = step.map(pos).ok_or_else(gone)?;
        }
        Ok(pos)
    }

    fn positions(&self, range: &TextRange) -> Result<Range, PlaceError> {
        let start = self.position(range.start())?;
        let end = self.position(range.end())?;
        if start > end {
            return Err(PlaceError::Reversed {
                start: range.start().block().clone(),
                end: range.end().block().clone(),
            });
        }
        Ok(Range::new(start, end))
    }

    fn block_index(&self, id: &BlockId) -> Result<usize, PlaceError> {
        self.doc().block_index_of(id)
    }

    fn written<T>(
        &mut self,
        at: usize,
        removed: usize,
        keep_left: bool,
        gone: Option<&BlockId>,
        write: impl FnOnce(&mut Editor) -> model::Result<T>,
    ) -> Result<(T, usize), Error> {
        let before = self.doc().len();
        let touched = self.doc().blocks_touching(at, at + removed);
        let out = write(self.editor)?;
        let after = self.doc().len();
        let Some(inserted) = (after + removed).checked_sub(before) else {
            self.moves = Moves::default();
            return Ok((out, 0));
        };
        let step = self.moves.steps.len();
        self.moves.steps.push(Step {
            at,
            removed,
            inserted,
            keep_left,
        });
        for (id, revision, start, hint) in touched {
            if self.doc().revision_of(&id, hint) == Some(revision) {
                continue;
            }
            let gone = gone.is_some_and(|block| *block.object() == id);
            self.moves
                .stale
                .entry((id, revision))
                .or_insert(Stale { step, start, gone });
        }
        Ok((out, inserted))
    }

    fn unmoved<T>(
        &mut self,
        write: impl FnOnce(&mut Editor) -> model::Result<T>,
    ) -> Result<T, Error> {
        let before = self.doc().len();
        let out = write(self.editor)?;
        if self.doc().len() != before {
            self.moves = Moves::default();
        }
        Ok(out)
    }

    fn range_at(&self, start: usize, end: usize) -> TextRange {
        self.doc().range_at_positions(Range::new(start, end))
    }

    /// A place or a range as this edit's writes so far moved it: where it
    /// is in the document as it is now.
    ///
    /// # Errors
    ///
    /// The [`PlaceError`] of the place or of either end: changed outside
    /// this edit, or inside text this edit removed.
    pub fn moved<P: Carried>(&self, place: &P) -> Result<P, PlaceError> {
        place.carry(self)
    }

    /// Insert `text` at `at`, and answer where it went.
    ///
    /// # Errors
    ///
    /// The place's [`PlaceError`], as [`Error::Model`]; [`model::ModelError::AtomBlock`] in a block
    /// that holds no text, [`model::ModelError::InlineContent`] inside an inline container whose
    /// content takes no text there, and the store's error.
    pub fn insert(&mut self, at: &Place, text: &str) -> Result<TextRange, Error> {
        let pos = self.position(at)?;
        let (_, n) = self.written(pos, 0, false, None, |ed| ed.doc.insert(pos, text))?;
        Ok(self.range_at(pos, pos + n))
    }

    /// Delete `range`, and answer the place where it was.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`]; [`model::ModelError::InvalidRange`] for an empty range,
    /// [`model::ModelError::AtomBlock`] in a block that holds no text,
    /// [`model::ModelError::InlineContent`] for a deletion that would leave an inline container's
    /// content refused by its type; and the store's error.
    pub fn delete(&mut self, range: &TextRange) -> Result<Place, Error> {
        let r = self.positions(range)?;
        self.written(r.start, r.len(), false, None, |ed| ed.doc.delete(r))?;
        Ok(self.doc().place_at_position(r.start))
    }

    /// Replace `range` with `text`, and answer where the new text went.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`], and what [`Self::delete`] and
    /// [`Self::insert`] refuse.
    pub fn replace(&mut self, range: &TextRange, text: &str) -> Result<TextRange, Error> {
        let r = self.positions(range)?;
        let (_, n) = self.written(r.start, r.len(), false, None, |ed| ed.doc.replace(r, text))?;
        Ok(self.range_at(r.start, r.start + n))
    }

    /// Respell `range` as `text`, one character for one, each keeping the
    /// marks of the one it replaces.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`]; [`model::ModelError::InvalidRange`] for a range that
    /// holds a block marker or `text` not as long as `range`; and what
    /// [`Self::replace`] refuses.
    pub fn respell(&mut self, range: &TextRange, text: &str) -> Result<TextRange, Error> {
        let r = self.positions(range)?;
        let (_, n) = self.written(r.start, r.len(), false, None, |ed| ed.doc.respell(r, text))?;
        Ok(self.range_at(r.start, r.start + n))
    }

    /// Turn `mark` on or off over `range`.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`], [`model::ModelError::Schema`] for a mark the
    /// schema refuses, and the store's error.
    pub fn format(&mut self, range: &TextRange, mark: &Mark, on: bool) -> Result<(), Error> {
        let r = self.positions(range)?;
        self.unmoved(|ed| ed.doc.set_mark(r, mark, on))
    }

    /// Annotate `range`, and answer the new annotation's id.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`], [`model::ModelError::NotAnAnnotationFamily`] for a kind
    /// the schema does not declare, and the store's error.
    pub fn annotate(
        &mut self,
        range: &TextRange,
        annotation: &Annotation,
    ) -> Result<InstanceId, Error> {
        let r = self.positions(range)?;
        self.unmoved(|ed| ed.doc.annotate(r, annotation))
    }

    /// Insert an inline atom of `family` at `at`, and answer its id.
    ///
    /// # Errors
    ///
    /// The place's [`PlaceError`]; [`model::ModelError::NotAnAtomFamily`] for a family the
    /// schema does not declare, [`model::ModelError::AtomBlock`] in a block that holds no
    /// text, [`model::ModelError::InlineContent`] inside an inline container whose content
    /// does not take the family there; and the store's error.
    pub fn insert_atom(
        &mut self,
        at: &Place,
        family: &str,
        meta: &Payload,
    ) -> Result<InstanceId, Error> {
        let pos = self.position(at)?;
        let (id, _) = self.written(pos, 0, false, None, |ed| {
            ed.doc.insert_atom(pos, family, meta)
        })?;
        Ok(id)
    }

    /// Split `at`'s paragraph there: the text after `at` moves into a new
    /// block of type `block`, whose id this answers.
    ///
    /// # Errors
    ///
    /// The place's [`PlaceError`]; [`model::ModelError::Schema`] for a block the schema
    /// refuses, [`model::ModelError::AtomBlock`] in a block that holds no text; and the
    /// store's error.
    pub fn split(&mut self, at: &Place, block: impl Into<Block>) -> Result<BlockId, Error> {
        let pos = self.position(at)?;
        let block = block.into();
        self.written(pos, 0, true, None, |ed| ed.doc.split_block(pos, block))?;
        let index = self.doc().cache.block_index_at(pos);
        Ok(self.doc().block_id_at(index))
    }

    /// Join `block` to the block before it, and answer the place where
    /// the two met.
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`] for a block not in the document; [`model::ModelError::RootMarker`]
    /// for the first block, [`model::ModelError::AtomBlock`] for a block that holds no
    /// text; and the store's error.
    pub fn join(&mut self, block: &BlockId) -> Result<Place, Error> {
        let index = self.block_index(block)?;
        let marker = self.doc().cache.block_start(index);
        self.written(marker, 1, false, None, |ed| ed.doc.join_block(marker))?;
        Ok(self.doc().place_at_position(marker))
    }

    /// Give `block` a new type, parents and attributes. Its text and every
    /// place in it stay good.
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`], [`model::ModelError::Schema`] for a type the schema
    /// refuses, and the store's error.
    pub fn set_block(&mut self, block: &BlockId, kind: impl Into<Block>) -> Result<(), Error> {
        let index = self.block_index(block)?;
        let kind = kind.into();
        self.unmoved(|ed| ed.doc.set_block_type(index, kind))
    }

    /// Remove `block` whole, its marker and its text. Every other block
    /// keeps its id, the first block included: removing the first block
    /// leaves the next one first, under its own id. The document's only
    /// block is emptied instead.
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`], and the store's error.
    pub fn remove_block(&mut self, block: &BlockId) -> Result<(), Error> {
        let index = self.block_index(block)?;
        let doc = self.doc();
        let len = doc.cache.block_parts(index).1;
        let (at, removed) = if doc.cache.block_count() == 1 {
            (1, len)
        } else if index == 0 {
            (0, len + 1)
        } else {
            (doc.cache.block_start(index), len + 1)
        };
        self.written(at, removed, false, Some(block), |ed| {
            ed.doc.delete_block(index)
        })?;
        Ok(())
    }

    /// Wrap the blocks from `first` to `last` in a new instance of
    /// `container` at `level`.
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`] for either block; [`model::ModelError::Schema`] for
    /// attributes the spec refuses, a missing required one, or a block the
    /// schema refuses inside the instance; [`model::ModelError::Invariant`] when a
    /// block's chain is shorter than `level`; and the store's error.
    pub fn wrap_in_container(
        &mut self,
        first: &BlockId,
        last: &BlockId,
        level: usize,
        container: &ContainerId,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<(), Error> {
        let (a, z) = (self.block_index(first)?, self.block_index(last)?);
        self.unmoved(|ed| ed.doc.wrap_in_container(a..z + 1, level, container, attrs))
    }

    /// Set some of `container`'s attributes, each key on its own, so a
    /// teammate's change to another key at the same time survives the
    /// merge. A key not named is left as it is. One Undo step; changes to
    /// one container in quick succession are one.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Schema`] for attributes the container's spec refuses,
    /// and the store's error.
    pub fn set_container_attrs(
        &mut self,
        container: &ContainerId,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<(), Error> {
        self.unmoved(|ed| ed.doc.set_container_attrs(container, attrs))
    }

    /// Insert `content` at `at`, as a paste puts it there, and answer the
    /// range of what went in. A [`Fragment`]'s paragraph is split at `at`:
    /// its first block's text joins the text before `at` and its last
    /// block's the text after it. An [`InlineFragment`] goes into `at`'s
    /// paragraph.
    ///
    /// # Errors
    ///
    /// The place's [`PlaceError`]; [`model::ModelError::Schema`],
    /// [`model::ModelError::DoesNotFit`] and their kin for content this document
    /// does not take, which a paste would have made to fit.
    pub fn insert_fragment(
        &mut self,
        at: &Place,
        content: &impl Insertable,
    ) -> Result<TextRange, Error> {
        let pos = self.position(at)?;
        let (_, n) = self.written(pos, 0, false, None, |ed| content.insert_at(ed, pos))?;
        Ok(self.range_at(pos, pos + n))
    }

    /// Insert `content`'s blocks whole, with their own types, between two
    /// blocks, and answer their ids. A [`Fragment`] is checked against the
    /// schema and the surface, as [`Self::insert_fragment`] checks it; a
    /// block the application puts in itself, which the surface does not
    /// let the person write, goes in as [`SchemaOnly`].
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`] for the block named, and what
    /// [`Self::insert_fragment`] refuses; for [`SchemaOnly`], only what the
    /// schema refuses.
    pub fn insert_blocks(
        &mut self,
        at: Where,
        content: &impl WholeBlocks,
    ) -> Result<Vec<BlockId>, Error> {
        let pos = self.boundary(&at)?;
        let (indices, _) = self.written(pos, 0, true, None, |ed| content.insert_whole(ed, pos))?;
        Ok(indices
            .into_iter()
            .map(|index| self.doc().block_id_at(index))
            .collect())
    }

    fn boundary(&self, at: &Where) -> Result<usize, PlaceError> {
        let doc = self.doc();
        Ok(match at {
            Where::Before(id) => doc.cache.block_start(self.block_index(id)?),
            Where::After(id) => {
                let next = self.block_index(id)? + 1;
                if next < doc.cache.block_count() {
                    doc.cache.block_start(next)
                } else {
                    doc.len()
                }
            }
        })
    }

    /// Set `key` of the document's metadata to `value`, a scalar or a
    /// whole map or list of them, replacing what was there. Not undoable.
    ///
    /// # Errors
    ///
    /// The store's error.
    pub fn set_meta(&mut self, key: &str, value: impl Into<Value>) -> Result<(), Error> {
        self.unmoved(|ed| ed.doc.set_meta(key, value))
    }

    /// Edit the field `attr` by `splices`, applied in order, each in the
    /// positions the one before left: one Undo step, grouped as typing in
    /// the field is. A container's field is checked against the
    /// attribute's spec as it ends up (one line, a length) before anything
    /// is written.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownField`] when the field is not there,
    /// [`model::ModelError::InvalidRange`] for a splice past its end, [`model::ModelError::Schema`]
    /// for a result the spec refuses, and the store's error.
    pub fn edit_text_attr(&mut self, attr: &AttrRef, splices: &[Splice]) -> Result<(), Error> {
        self.unmoved(|ed| ed.doc.edit_text_attr(attr, splices))
    }

    /// Insert an inline container of `family` at `at`, empty or holding
    /// `content`, and answer its id.
    ///
    /// # Errors
    ///
    /// The place's [`PlaceError`]; [`model::ModelError::NotAnInlineFamily`] for a type the
    /// schema does not declare (here or nested), [`model::ModelError::NotAnAtomFamily`] for an
    /// atom family it does not, [`model::ModelError::Schema`] for attributes a spec
    /// refuses or a required one left out, [`model::ModelError::InlineContent`] when the
    /// container's parent does not take it there or its content (or empty
    /// content, without `content`) is refused by its type, [`model::ModelError::AtomBlock`]
    /// in a block that holds no text; and the store's error.
    pub fn insert_inline(
        &mut self,
        at: &Place,
        family: &str,
        attrs: &BTreeMap<String, AttrValue>,
        content: Option<&InlineFragment>,
    ) -> Result<InstanceId, Error> {
        let pos = self.position(at)?;
        let (id, _) = self.written(pos, 0, false, None, |ed| match content {
            Some(content) => ed.doc.insert_inline_with(pos, family, attrs, content),
            None => ed.doc.insert_inline(pos, family, attrs),
        })?;
        Ok(id)
    }

    /// Wrap `range` in a new inline container of `family`, and answer its
    /// id.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`]; what [`Self::insert_inline`] refuses;
    /// [`model::ModelError::BadInlineEdit`] for a range that covers a block marker or
    /// crosses a container; and [`model::ModelError::InlineContent`] when the new
    /// container's content (what the range holds) or its parent's would be
    /// refused by its type.
    pub fn wrap_inline(
        &mut self,
        range: &TextRange,
        family: &str,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<InstanceId, Error> {
        let r = self.positions(range)?;
        let (id, _) = self.written(r.end, 0, true, None, |ed| {
            ed.doc.wrap_inline(r, family, attrs)
        })?;
        if let Some(close) = self.moves.steps.pop() {
            self.moves.steps.push(Step {
                inserted: close.inserted.min(1),
                ..close
            });
            self.moves.steps.push(Step {
                at: r.start,
                removed: 0,
                inserted: close.inserted.saturating_sub(1),
                keep_left: false,
            });
        }
        Ok(id)
    }

    /// Save `range` inside the document under `name`, so it can be found
    /// again on every replica and after a reload
    /// ([`super::Read::saved_range`]). An [`AnchorRange`] is saved at the
    /// characters its anchors stand on, deleted ones included: a range
    /// saved where letters were taken out reads empty there, and text a
    /// teammate typed beside those letters merges on the side of them it
    /// was typed.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`] ([`PlaceError::NotHere`] for an anchor
    /// another document handed out), [`model::ModelError::Invariant`] for an empty
    /// name, and the store's error.
    pub fn save_range(&mut self, name: &str, range: &impl Savable) -> Result<(), Error> {
        range.save(self, name)
    }

    /// Forget the range saved under `name`.
    ///
    /// # Errors
    ///
    /// The store's error.
    pub fn forget_range(&mut self, name: &str) -> Result<(), Error> {
        self.unmoved(|ed| ed.doc.forget_range(name))
    }

    /// Insert an empty `rows` x `cols` table between two blocks, and
    /// answer its id.
    ///
    /// # Errors
    ///
    /// [`PlaceError::Gone`] for the block named, [`model::ModelError::BadTableEdit`] for
    /// an empty or oversized grid, and the store's error.
    pub fn insert_table(&mut self, at: Where, rows: usize, cols: usize) -> Result<TableId, Error> {
        let pos = self.boundary(&at)?;
        let (id, _) = self.written(pos, 0, true, None, |ed| {
            ed.doc.insert_table(pos, rows, cols)
        })?;
        Ok(id)
    }

    /// The writer of the range annotation `id`: move it, change its
    /// payload, remove it or put it back.
    pub fn annotation(&mut self, id: &InstanceId) -> AnnotationWriter<'_, 'a> {
        AnnotationWriter {
            edit: self,
            id: id.clone(),
        }
    }

    /// The writer of the inline atom `id`: change its metadata or remove
    /// it.
    pub fn atom(&mut self, id: &InstanceId) -> AtomWriter<'_, 'a> {
        AtomWriter {
            edit: self,
            id: id.clone(),
        }
    }

    /// The writer of the inline container `id`: unwrap, remove or repair
    /// it, or set its attributes.
    pub fn inline(&mut self, id: &InstanceId) -> InlineWriter<'_, 'a> {
        InlineWriter {
            edit: self,
            id: id.clone(),
        }
    }

    /// The writer of the side object `name`: make or remove it, and write
    /// the maps, lists, scalars and texts inside it. Paths inside it start
    /// below the object, so `&["caption"]` names its `caption` key.
    pub fn object(&mut self, name: &str) -> ObjectWriter<'_, 'a> {
        ObjectWriter {
            edit: self,
            name: name.to_owned(),
        }
    }

    /// The writer of the table `id`: its rows, columns, cells, column
    /// widths and cell attributes, or the whole table.
    pub fn table(&mut self, id: &TableId) -> TableWriter<'_, 'a> {
        TableWriter {
            edit: self,
            id: id.clone(),
        }
    }
}

/// The writer of one range annotation ([`Edit::annotation`]).
#[derive(Debug)]
pub struct AnnotationWriter<'e, 'a> {
    edit: &'e mut Edit<'a>,
    id: InstanceId,
}

impl AnnotationWriter<'_, '_> {
    /// Move the annotation onto `range`.
    ///
    /// # Errors
    ///
    /// Either end's [`PlaceError`]; [`model::ModelError::UnknownAnnotation`] when the
    /// annotation is gone, [`model::ModelError::InvalidRange`] for an empty range; and
    /// the store's error. Nothing is written before these checks pass.
    pub fn move_to(&mut self, range: &TextRange) -> Result<(), Error> {
        let r = self.edit.positions(range)?;
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.move_annotation(id, r))
    }

    /// Set one key of the annotation's payload.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownAnnotation`] when the annotation is gone, and the
    /// store's error.
    pub fn set_payload(&mut self, key: &str, value: impl Into<ObjectValue>) -> Result<(), Error> {
        let id = &self.id;
        self.edit
            .unmoved(|ed| ed.doc.set_annotation_payload(id, key, value))
    }

    /// Remove one key of the annotation's payload, and answer whether it
    /// was there.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownAnnotation`] when the annotation is gone, and the
    /// store's error.
    pub fn remove_payload(&mut self, key: &str) -> Result<bool, Error> {
        let id = &self.id;
        self.edit
            .unmoved(|ed| ed.doc.remove_annotation_payload(id, key))
    }

    /// Remove the annotation: its mark and its payload.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownAnnotation`] when the annotation is gone, and the
    /// store's error.
    pub fn remove(&mut self) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_annotation(id))
    }

    /// Put the annotation back under its id, over `range` or over no text.
    ///
    /// # Errors
    ///
    /// The range's [`PlaceError`]; an invalid range or annotation kind, an
    /// id the document already holds or one of another kind; and the
    /// store's error. Nothing is written before these checks pass.
    pub fn restore(
        &mut self,
        range: Option<&TextRange>,
        annotation: &Annotation,
    ) -> Result<(), Error> {
        let r = range.map(|r| self.edit.positions(r)).transpose()?;
        let id = &self.id;
        self.edit
            .unmoved(|ed| ed.doc.restore_annotation(id, r, annotation))
    }
}

/// The writer of one inline atom ([`Edit::atom`]).
#[derive(Debug)]
pub struct AtomWriter<'e, 'a> {
    edit: &'e mut Edit<'a>,
    id: InstanceId,
}

impl AtomWriter<'_, '_> {
    /// Set one key of the atom's metadata.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownAtom`] when the atom is gone, and the store's
    /// error.
    pub fn set_meta(&mut self, key: &str, value: impl Into<ObjectValue>) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.set_atom_meta(id, key, value))
    }

    /// Remove one key of the atom's metadata, and answer whether it was
    /// there.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownAtom`] when the atom is gone, and the store's
    /// error.
    pub fn remove_meta(&mut self, key: &str) -> Result<bool, Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_atom_meta(id, key))
    }

    /// Remove the atom.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownAtom`] when the atom is gone, and the store's
    /// error.
    pub fn remove(&mut self) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_atom(id))
    }
}

/// The writer of one inline container ([`Edit::inline`]).
#[derive(Debug)]
pub struct InlineWriter<'e, 'a> {
    edit: &'e mut Edit<'a>,
    id: InstanceId,
}

impl InlineWriter<'_, '_> {
    /// Unwrap the container, keeping its content where it stands.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownInline`] when the container is gone,
    /// [`model::ModelError::BadInlineEdit`] for a restore of a dangling one, and the store's error.
    pub fn unwrap(&mut self) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.unwrap_inline(id))
    }

    /// Remove the container and its content.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownInline`] when the container is gone,
    /// [`model::ModelError::BadInlineEdit`] for a restore of a dangling one, and the store's error.
    pub fn remove(&mut self) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_inline(id))
    }

    /// Repair the container's content as `how` says.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownInline`] when the container is gone,
    /// [`model::ModelError::BadInlineEdit`] for a restore of a dangling one, and the store's error.
    pub fn repair(&mut self, how: InlineRepair) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.repair_inline(id, how))
    }

    /// Replace the container's attributes.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownInline`] when the container is gone,
    /// [`model::ModelError::Schema`] for attributes its spec refuses, and the store's error.
    pub fn set_attrs(&mut self, attrs: &BTreeMap<String, AttrValue>) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.set_inline_attrs(id, attrs))
    }
}

/// The writer of one side object ([`Edit::object`]). A path names the keys
/// below the object.
#[derive(Debug)]
pub struct ObjectWriter<'e, 'a> {
    edit: &'e mut Edit<'a>,
    name: String,
}

fn object_path<'p>(name: &'p str, path: &[&'p str]) -> Vec<&'p str> {
    std::iter::once(name).chain(path.iter().copied()).collect()
}

impl ObjectWriter<'_, '_> {
    /// Make the object, empty.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the name is taken, and the store's
    /// error.
    pub fn create(&mut self) -> Result<(), Error> {
        let name = self.name.as_str();
        self.edit.unmoved(|ed| ed.doc.create_object(name))
    }

    /// Remove the object, and answer whether it was there.
    ///
    /// # Errors
    ///
    /// The store's error.
    pub fn remove(&mut self) -> Result<bool, Error> {
        let name = self.name.as_str();
        self.edit.unmoved(|ed| ed.doc.remove_object(name))
    }

    /// Put a scalar at `path`, replacing what was there.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a map, and
    /// the store's error.
    pub fn put(&mut self, path: &[&str], value: impl Into<AttrValue>) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.object_put(&path, value))
    }

    /// Put an empty map at `path`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a map, and
    /// the store's error.
    pub fn put_map(&mut self, path: &[&str]) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.object_put_map(&path))
    }

    /// Put an empty list at `path`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a map, and
    /// the store's error.
    pub fn put_list(&mut self, path: &[&str]) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.object_put_list(&path))
    }

    /// Put a text that merges character by character at `path`, holding
    /// `initial`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a map,
    /// [`model::ModelError::Unsupported`] on a store without merging texts, and the
    /// store's error.
    pub fn put_text(&mut self, path: &[&str], initial: &str) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit
            .unmoved(|ed| ed.doc.object_put_text(&path, initial))
    }

    /// Put a whole value, nested maps and lists included, at `path`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a map, and
    /// the store's error.
    pub fn set(&mut self, path: &[&str], value: &ObjectValue) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.object_set(&path, value))
    }

    /// Delete the key at `path`, and answer whether it was there.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a map, and
    /// the store's error.
    pub fn delete(&mut self, path: &[&str]) -> Result<bool, Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.object_delete(&path))
    }

    /// Insert a scalar at `index` of the list at `path`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a list, and
    /// the store's error.
    pub fn insert(
        &mut self,
        path: &[&str],
        index: usize,
        value: impl Into<AttrValue>,
    ) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit
            .unmoved(|ed| ed.doc.list_insert(&path, index, value))
    }

    /// Push a scalar onto the end of the list at `path`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a list, and
    /// the store's error.
    pub fn push(&mut self, path: &[&str], value: impl Into<AttrValue>) -> Result<(), Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.list_push(&path, value))
    }

    /// Remove the element at `index` of the list at `path`, and answer
    /// whether there was one.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::Invariant`] when the path does not lead to a list, and
    /// the store's error.
    pub fn remove_at(&mut self, path: &[&str], index: usize) -> Result<bool, Error> {
        let path = object_path(&self.name, path);
        self.edit.unmoved(|ed| ed.doc.list_delete(&path, index))
    }
}

/// The writer of one table ([`Edit::table`]).
#[derive(Debug)]
pub struct TableWriter<'e, 'a> {
    edit: &'e mut Edit<'a>,
    id: TableId,
}

impl TableWriter<'_, '_> {
    /// Remove the table: its cells' blocks and its side object.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone, and the store's error.
    pub fn remove(&mut self) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_table(id))
    }

    /// Insert a row at index `at`, and answer its id.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for an index past the end, and the store's error.
    pub fn insert_row(&mut self, at: usize) -> Result<AxisId, Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.insert_row(id, at))
    }

    /// Insert a column at index `at`, and answer its id.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for an index past the end, and the store's error.
    pub fn insert_column(&mut self, at: usize) -> Result<AxisId, Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.insert_column(id, at))
    }

    /// Remove the row `row`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a row the table does not hold,
    /// [`model::ModelError::BadTableEdit`] for the last row, and the store's error.
    pub fn remove_row(&mut self, row: &str) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_row(id, row))
    }

    /// Remove the column `col`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a column the table does not hold,
    /// [`model::ModelError::BadTableEdit`] for the last column, and the store's error.
    pub fn remove_column(&mut self, col: &str) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.remove_column(id, col))
    }

    /// Merge the cells from `anchor` to `head` into one, and answer it.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a cell the table does not hold,
    /// [`model::ModelError::BadTableEdit`] when a cell crosses the rectangle's edge or the
    /// rectangle is one cell, and the store's error.
    pub fn merge_cells(&mut self, anchor: &CellRef, head: &CellRef) -> Result<CellRef, Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.merge_cells(id, anchor, head))
    }

    /// Split a merged cell back into one cell per slot.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a cell the table does not hold,
    /// [`model::ModelError::BadTableEdit`] for a cell that spans nothing, and the store's error.
    pub fn split_cell(&mut self, cell: &CellRef) -> Result<(), Error> {
        let id = &self.id;
        self.edit.unmoved(|ed| ed.doc.split_cell(id, cell))
    }

    /// Divide a merged cell in two along `axis`, at `at`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a cell the table does not hold,
    /// [`model::ModelError::BadTableEdit`] for a line that does not cross the cell, and the store's
    /// error.
    pub fn divide_cell(&mut self, cell: &CellRef, axis: Axis, at: usize) -> Result<(), Error> {
        let id = &self.id;
        self.edit
            .unmoved(|ed| ed.doc.divide_cell(id, cell, axis, at))
    }

    /// Set or clear the stored width of the column `col`.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a column the table does not hold, and the store's
    /// error.
    pub fn set_column_width(&mut self, col: &str, width: Option<i64>) -> Result<(), Error> {
        let id = &self.id;
        self.edit
            .unmoved(|ed| ed.doc.set_column_width(id, col, width))
    }

    /// Set one attribute of a cell.
    ///
    /// # Errors
    ///
    /// [`model::ModelError::UnknownTable`] when the table is gone,
    /// [`model::ModelError::UnknownCell`] for a cell the table does not hold,
    /// [`model::ModelError::BadTableEdit`] for an attribute other than the three a cell has or a
    /// span that does not fit, and the store's error.
    pub fn set_cell_attr(
        &mut self,
        cell: &CellRef,
        key: &str,
        value: impl Into<AttrValue>,
    ) -> Result<(), Error> {
        let id = &self.id;
        self.edit
            .unmoved(|ed| ed.doc.set_cell_attr(id, cell, key, value))
    }
}

#[cfg(test)]
mod tests {
    use crate::document::testing::Chosen;
    use crate::document::{Document, EditOptions, Initial, Profile, Session, Where};
    use crate::engine::Command;
    use crate::model::Fragment;
    use crate::model::spans::{BLOCKS_VISITED_BY_ID, REVISIONS_ISSUED};

    fn visits(places: &[crate::model::Place], doc: &Document<Chosen>) -> usize {
        BLOCKS_VISITED_BY_ID.with(|n| n.set(0));
        doc.read(|r| {
            for place in places {
                r.place_position(place).unwrap();
            }
        })
        .unwrap();
        BLOCKS_VISITED_BY_ID.with(|n| n.get())
    }

    #[test]
    fn converting_a_place_to_a_flat_position_is_a_constant_look_up() {
        let profile = Profile::new(
            "notes",
            crate::model::Schema::builtin(),
            crate::SurfaceConfig::rich_text(),
        );
        let content = Fragment::build(|f| {
            for i in 0..300 {
                f.paragraph().text(&format!("line {i}"));
            }
        });
        let initial = Initial::new().content(content);
        let doc = Document::create(Chosen, profile, Session::new("p-17"), initial).unwrap();
        let places: Vec<_> = doc.read(|r| r.blocks().map(|b| b.end()).collect()).unwrap();
        assert_eq!(visits(&places, &doc), 0);
        doc.edit(EditOptions::maintenance("Open a line"), |w| {
            let first = w.read().first_block().id().clone();
            w.insert_blocks(
                Where::Before(first),
                &Fragment::build(|f| {
                    f.paragraph();
                }),
            )
        })
        .unwrap();
        visits(&places[..100], &doc);
        assert_eq!(visits(&places[100..], &doc), 0);
    }

    #[test]
    fn a_typed_key_issues_one_text_revision_for_its_own_block_alone() {
        let profile = Profile::new(
            "notes",
            crate::model::Schema::builtin(),
            crate::SurfaceConfig::rich_text(),
        );
        let doc = Document::create(Chosen, profile, Session::new("p-17"), Initial::new()).unwrap();
        doc.edit(EditOptions::maintenance("Fill"), |w| {
            let one = w.insert(&w.read().start(), "one")?;
            let two = w.split(one.end(), crate::model::BlockType::Paragraph)?;
            let start = w
                .read()
                .block(&two)
                .map(|b| b.start())
                .expect("the new block");
            w.insert(&start, "two")
        })
        .unwrap();
        let revisions =
            |doc: &Document<Chosen>| doc.read(|r| [r.cache.revision(0), r.cache.revision(1)]);
        let before = revisions(&doc).unwrap();
        REVISIONS_ISSUED.with(|n| n.set(0));
        let typed = doc.execute(Command::InsertText("x".into())).unwrap();
        assert!(typed.is_applied());
        assert_eq!(REVISIONS_ISSUED.with(|n| n.get()), 1);
        let after = revisions(&doc).unwrap();
        let typed_in = doc
            .read(|r| {
                (0..2)
                    .map(|i| r.block_text(i).unwrap().contains('x'))
                    .collect::<Vec<_>>()
            })
            .unwrap();
        let changed: Vec<bool> = before.iter().zip(&after).map(|(a, b)| a != b).collect();
        assert_eq!(changed, typed_in);
    }

    #[test]
    fn typing_moves_no_anchor_and_each_character_written_again_is_one_look_up() {
        let profile = Profile::new(
            "notes",
            crate::model::Schema::builtin(),
            crate::SurfaceConfig::rich_text(),
        );
        let content = Fragment::build(|f| {
            f.paragraph().text("the fuel line");
        });
        let initial = Initial::new().content(content);
        let doc = Document::create(Chosen, profile, Session::new("p-17"), initial).unwrap();
        let anchors: Vec<_> = doc
            .read(|r| {
                let block = r.first_block();
                (0..=block.len())
                    .map(|i| r.anchor(&block.at(i).unwrap()).unwrap())
                    .collect()
            })
            .unwrap();
        let counts = |doc: &Document<Chosen>| {
            doc.read(|r| (r.undo.anchors.looked_up.get(), r.undo.anchors.moved.get()))
                .unwrap()
        };
        for _ in 0..5 {
            let typed = doc.execute(Command::InsertText("x".into())).unwrap();
            assert!(typed.is_applied());
        }
        assert_eq!(counts(&doc), (0, 0));
        doc.edit(EditOptions::undoable("Cut"), |w| {
            let hit = w.read().find("fuel").unwrap();
            w.delete(&hit)
        })
        .unwrap();
        assert_eq!(counts(&doc), (0, 0));
        assert!(doc.execute(Command::Undo).unwrap().is_applied());
        assert_eq!(counts(&doc), (4, 4));
        drop(anchors);
    }
}
