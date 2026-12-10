//! Drawn text: characters the view lays out and paints at a place in the
//! document, which the document does not hold.
//!
//! An application draws text it computes rather than stores: a reference
//! written out in the reader's chosen style, a word a template fills in, a
//! preview of what a command would insert. Storing such text would make
//! every replica write it, and two replicas writing the same characters at
//! once would keep both. Drawing it writes nothing: each view draws what
//! the application answers for the document as it stands.
//!
//! # Who decides
//!
//! A [`DrawnText`] provider answers which runs are drawn where, each a
//! [`DrawnRun`]: a caret position, the characters, and how they look. It
//! is the application's state, given to the document by a feature
//! ([`crate::document::Feature::drawn`]) and never stored. The document
//! asks it about itself as it stands, once per change, and again after
//! [`crate::document::Edit::redraw`] when the answer
//! changed for a reason of the application's own (a style switched, a
//! library edited). The editor and the layout share that one answer
//! ([`Drawn`]), as they share what is hidden ([`crate::engine::hidden`]).
//!
//! # What a drawn run does
//!
//! - **Layout.** Its characters are shaped and wrapped as text of the
//!   block it stands in: a run breaks across rows at its own spaces, takes
//!   the block's font, and is drawn with its own marks and color. It sits
//!   in the caret gap at its position, between the characters on either
//!   side, inside whatever inline containers hold that gap.
//! - **The caret.** Each end of a text selection is a document position
//!   plus an offset into the run drawn there ([`TextEnd`]): 0 before the
//!   run, the run's length after it, anything between among its
//!   characters. The selection holds both
//!   ([`crate::engine::Selection::Text`]'s `anchor_inner` and
//!   `head_inner`), and its equality, [`is_collapsed`](crate::engine::Selection::is_collapsed),
//!   `is_backward` and undo bookmark count them. What a run is to the
//!   caret is its [`DrawnKind`]. A **text** run (the default) is walked as
//!   stored text is: a stop at each grapheme boundary, words read across
//!   drawn and stored letters alike, rows, Home and End, Up and Down by
//!   the goal x, a press, a drag and a double or triple click among its
//!   characters. A **chrome** run has a stop at each edge and none inside:
//!   a press crosses it, and a click inside it lands at its nearer edge. A
//!   **separator** is chrome that stands for an inline container's
//!   boundary (a bracket, a separator between members): its edges give way
//!   to the stops beside them across the containers' tokens, so it has one
//!   stop on each side (`crate::engine::stops`, "Separators").
//!   An offset is kept while
//!   its run is drawn: a run drawn shorter keeps an end at most its
//!   length, one no longer drawn leaves the end at its position.
//! - **Selection.** A selection holds the drawn characters between its
//!   ends, a run's whole or part of it, and is drawn over them.
//! - **Reading.** Assistive technology reads its characters, one
//!   accessibility character each, in the row's text runs
//!   ([`crate::extension::a11y::TextRunNode::drawn`]). A copy of a selection
//!   that holds a run whole writes its characters to the plain-text and
//!   HTML clipboards, where an inline container's codec reads them as
//!   part of the node's content
//!   ([`crate::engine::html::InstanceCodec::inline_text`] can replace
//!   them); the structured fragment a paste in Proseframe reads leaves
//!   them out, so the place they are pasted draws its own. A selection
//!   that holds part of a run copies that part.
//!   [`Drawn::reading`] says, for any range, which characters are drawn
//!   and which are stored, for anything that searches or checks text.
//! - **Editing** sees only the document. An edit that would reach a run
//!   asks the run's provider first ([`DrawnText::materialize_in`]; see
//!   "Materializing" below). A provider that leaves the run drawn, as one
//!   that does not implement the hook does, has the edit run on the
//!   document as it stands: text typed at either stop goes in at the run's
//!   position, and whether the run is drawn after that is the provider's
//!   next answer. Backspace and Delete that would take drawn characters
//!   (Backspace with drawn characters before the caret at its position,
//!   Delete with some after it, either over a selection of drawn
//!   characters alone) then remove nothing
//!   ([`crate::engine::Rejection::DrawnText`]): what they would remove is
//!   not stored.
//!
//! A run inside hidden text (both characters around its position hidden,
//! or its block hidden whole) is not drawn.
//!
//! # Shown letters
//!
//! A run can also stand **in place of** stored letters
//! ([`DrawnRun::in_place_of`], [`DrawnRun::replaces`]): a stored "so" shown
//! as "So", a stored "…" shown as ",". It is one thing, not hidden text
//! beside drawn text:
//!
//! - **Positions.** The shown letters take the stored letters' positions
//!   one for one, so a caret between "S" and "o" is the stored position
//!   between "s" and "o", and every end of a selection is a stored
//!   position. A shown text longer than its stored letters draws the rest
//!   after the last of them, as a run of [`Drawn::runs`]; a shorter one
//!   hides the stored letters it has none for, and no caret stands among
//!   them. A caret that only hidden text keeps from the start of the
//!   letters stands at their start, so an edge "before So" holds its first
//!   letter.
//! - **Look.** The shown letters are drawn in the look of the stored
//!   letters they stand on; the extra letters in the run's color and the
//!   last stored letter's marks.
//! - **Reading.** The view draws them and gives them to assistive
//!   technology, a copy writes them, and [`Drawn::reading`] reads them.
//! - **Editing.** Typing before or after them goes outside them and writes
//!   nothing else. An edit that reaches them (typing among them, Backspace
//!   or Delete of one, a selection holding one) asks the provider first, as
//!   for any run, and the default answer (`materialize_by_default`)
//!   stores the shown letters in place of the stored ones
//!   ([`DrawnRun::store`]), as part of the person's edit, in its one undo
//!   step. So typing "x" between "S" and "o" stores "Sxo".
//! - **Where they are kept.** The stored letters are plain text of one
//!   textblock, none of them hidden, held by no other run shown in place of
//!   letters (the first by position wins). A run drawn between two of them
//!   is not drawn.
//!
//! # A preview
//!
//! An application that shows what a command would put in at the caret
//! (the choice a list of completions has highlighted, say) draws a
//! **preview** there: [`crate::document::Edit::preview`]
//! with a [`DrawnPreview`]. It is laid out, wrapped and painted as text
//! where it stands, in its own marks and color, and the text after it
//! reflows. It is not text, stored or drawn: no caret stands among its
//! characters and no [`TextEnd`] offset counts them, so a caret at its
//! place is drawn before it and every other end keeps its offsets when it
//! comes or goes; it is not copied, not read by assistive technology (the
//! control that offers the choice reads it), not asked about by an edit,
//! not stored and not in the undo history. It may stand at any caret
//! position of a textblock's text, inside a drawn run too. There is one
//! per editor, and replacing it asks no provider and lays out again only
//! the blocks it left and entered, so a host replaces it on every
//! keystroke.
//!
//! # Materializing
//!
//! A run is often the text an application would store if a person
//! changed it: a reference written out until someone corrects its year.
//! Then the first edit that reaches the run first **materializes** it:
//! the provider writes the run's characters into the document, where the
//! edit can change them, and from then on they are ordinary text.
//!
//! Before an edit whose range or caret reaches a run, the editor asks the
//! run's provider ([`DrawnText::materialize_in`]), telling it what the edit
//! is ([`DrawnEdit`]). The edits that ask are those that put something in
//! at the selection or take it away: typing and every other text an input
//! method sends, its marked text when a composition opens, a deletion
//! around the caret it asks for, Backspace and Delete by any unit, a line
//! break or a new block, a paste (what a host's drop is too), an inline
//! atom, a rule or a table put in at the caret, Cut, and a case transform.
//! The provider answers ([`Materialized`]):
//!
//! - **Stored**: it wrote the run's characters, and says where the first
//!   one now stands. The edit runs on them: an end of the selection that
//!   stood `k` characters into the run stands `k` characters after that
//!   position, at either edge or anywhere between, so what is typed lands
//!   where the caret was. [`Materializing::store`] is that write for a
//!   run stored where it is drawn, in its marks.
//! - **Drawn**: the run stays drawn and the edit runs on the document as
//!   it stands (above). The default.
//! - **Refused**: the edit is refused with
//!   [`crate::engine::Rejection::DrawnText`], and nothing it or a provider
//!   wrote stays.
//!
//! What the provider writes and the edit are **one undo step**: Undo takes
//! both back, and the run is drawn again; Redo puts both back. A provider
//! may write more than the run's characters in that step (an attribute
//! saying a person edited the text, say). What the result means — whether
//! text typed back to what was drawn is drawn again, what an emptied
//! container does — is the application's to decide from the document and
//! the edits it sees.
//!
//! Every run the edit reaches is asked about, the last first, each with
//! the document as the answers after it left it: the runs its selection
//! holds whole or in part (a selection that holds a container whole holds
//! the run inside it too, which [`DrawnEdit::covers`] tells), the run at a
//! caret when the edit puts something in or deletes towards the run's
//! characters, and the run at the start of a selection something is put
//! in at. A selection that is not a text selection (a selected node, a
//! cell selection, everything) replaces whole nodes, and the runs inside
//! them go with them unasked.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;
use std::rc::Rc;

use crate::model::{AttrValue, Block, ChangeMark, Contents, InstanceId, Mark, Range};

use crate::engine::editor::Editor;
use crate::engine::hidden::Hidden;
use crate::engine::selection::Selection;
use crate::model::Result;

/// Characters drawn at a caret position, as a [`DrawnText`] answers them.
///
/// The view lays them out as text of the block the position is in. They
/// are not in the document: nothing an edit, a merge or an undo does
/// touches them, and the provider is asked again after each.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnRun {
    /// The caret position the run stands at, in the document as it
    /// stands: a position in a textblock's text, from its first
    /// character's position to the position after its last. A run
    /// anywhere else is not drawn.
    pub pos: usize,
    /// What is drawn. A line break in it is drawn as a space; an empty
    /// run is not drawn.
    pub text: String,
    /// The marks it is drawn with: bold, italic, a link's look, any mark
    /// the view styles. It takes none from the text around it; a provider
    /// that wants the marks at its position reads them from the document.
    pub marks: BTreeSet<Mark>,
    /// Its color, over the marks' and the theme's, as `0xRRGGBBAA` (the
    /// spelling `crate::view::theme::Color::rgba` reads; a host holding a
    /// view color passes `Color::to_rgba`). `None` draws it in the ink the
    /// marks give it.
    pub color: Option<u32>,
    /// What it is to the caret: text the caret walks through, or chrome it
    /// crosses whole ([`DrawnKind`]).
    pub kind: DrawnKind,
    /// Stretches of the run with marks of their own, in order from its
    /// start: a span's characters are drawn, copied and stored with its
    /// marks in place of [`Self::marks`]; the characters after the last
    /// span take [`Self::marks`]. Empty (the default): the whole run in
    /// [`Self::marks`]. A reference drawn with its title in italics is one
    /// run with a span for the title.
    pub spans: Vec<DrawnSpan>,
    /// How many stored characters from [`Self::pos`] the run is shown in
    /// place of ([module docs](self), "Shown letters"). 0, the default,
    /// draws it between characters.
    pub replaces: usize,
}

/// A stretch of a [`DrawnRun`] drawn with marks of its own
/// ([`DrawnRun::spans`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawnSpan {
    /// How many characters (`char`s) it covers.
    pub len: usize,
    /// The marks its characters are drawn with.
    pub marks: BTreeSet<Mark>,
}

impl DrawnSpan {
    /// `len` characters drawn with `marks`.
    pub fn new(len: usize, marks: impl IntoIterator<Item = Mark>) -> DrawnSpan {
        DrawnSpan {
            len,
            marks: marks.into_iter().collect(),
        }
    }
}

/// What a drawn run is to the caret ([module docs](self), "What a drawn run
/// does").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DrawnKind {
    /// Text a reader reads as text (a name, a year): the caret stops at
    /// each grapheme boundary inside it, as in stored text, and a word in
    /// it is a word. The default.
    #[default]
    Text,
    /// Punctuation around text: no stop inside it, so the caret crosses it
    /// in one press, and a stop at each edge.
    Chrome,
    /// Punctuation that stands for an inline container's boundary (a
    /// bracket around a group, a separator between its members): no stop
    /// inside it, and each edge gives way to a stop beside it. Where the
    /// places on one side of it, across inline containers' tokens and up to
    /// the next character, hold another stop, its edge on that side is
    /// none; where they hold none, its edge is the stop. So the separator
    /// has one stop on each side, outside and inside alike, and crossing it
    /// costs one press (`crate::engine::stops`, "Separators").
    Separator,
}

impl DrawnRun {
    /// `text` drawn at `pos`, in the block's own look, as text
    /// ([`DrawnKind::Text`]).
    pub fn new(pos: usize, text: impl Into<String>) -> DrawnRun {
        DrawnRun {
            pos,
            text: text.into(),
            marks: BTreeSet::new(),
            color: None,
            kind: DrawnKind::Text,
            spans: Vec::new(),
            replaces: 0,
        }
    }

    /// `text` shown in place of the stored letters of `range`
    /// ([module docs](self), "Shown letters"): a stored "so" shown as
    /// "So", a stored "…" shown as ",".
    pub fn in_place_of(range: impl Into<Range>, text: impl Into<String>) -> DrawnRun {
        let range = range.into();
        DrawnRun {
            replaces: range.len(),
            ..DrawnRun::new(range.start, text)
        }
    }

    /// The stored letters a run shown in place of them stands for: empty
    /// for a run drawn between characters.
    pub fn stored_range(&self) -> Range {
        Range::new(self.pos, self.pos + self.replaces)
    }

    /// This run as `kind` to the caret.
    #[must_use]
    pub fn with_kind(mut self, kind: DrawnKind) -> DrawnRun {
        self.kind = kind;
        self
    }

    /// This run drawn with `marks`.
    #[must_use]
    pub fn with_marks(mut self, marks: impl IntoIterator<Item = Mark>) -> DrawnRun {
        self.marks = marks.into_iter().collect();
        self
    }

    /// This run drawn in `rgba`, `0xRRGGBBAA`.
    #[must_use]
    pub fn with_color(mut self, rgba: u32) -> DrawnRun {
        self.color = Some(rgba);
        self
    }

    /// This run with `spans` drawn in marks of their own
    /// ([`Self::spans`]).
    #[must_use]
    pub fn with_spans(mut self, spans: impl IntoIterator<Item = DrawnSpan>) -> DrawnRun {
        self.spans = spans.into_iter().collect();
        self
    }

    /// The run's characters by the marks they are drawn with: char ranges
    /// in order, tiling the run, each with its marks ([`Self::spans`], and
    /// [`Self::marks`] after them). Empty ranges are left out.
    pub fn mark_pieces(&self) -> Vec<(std::ops::Range<usize>, &BTreeSet<Mark>)> {
        let len = self.len();
        let mut out = Vec::with_capacity(self.spans.len() + 1);
        let mut at = 0usize;
        for span in &self.spans {
            let end = (at + span.len).min(len);
            if end > at {
                out.push((at..end, &span.marks));
            }
            at = end;
        }
        if at < len {
            out.push((at..len, &self.marks));
        }
        out
    }

    /// The characters `from..to` of this run as a run of their own at the
    /// same position, its spans cut to them.
    #[must_use]
    pub fn cut(&self, from: usize, to: usize) -> DrawnRun {
        let len = self.len();
        let (from, to) = (from.min(len), to.min(len).max(from.min(len)));
        let text: String = self.text.chars().skip(from).take(to - from).collect();
        let mut spans = Vec::new();
        let mut at = 0usize;
        for span in &self.spans {
            let (a, b) = (at.max(from), (at + span.len).min(to));
            if b > a {
                spans.push(DrawnSpan {
                    len: b - a,
                    marks: span.marks.clone(),
                });
            }
            at += span.len;
            if at >= to {
                break;
            }
        }
        DrawnRun {
            text,
            spans,
            ..self.clone()
        }
    }

    /// Its length in the units a [`TextEnd`] offset counts: `char`s.
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// True for a run of nothing.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Store this run where it is drawn: its characters inserted at its
    /// position, carrying its marks and no others, and the answer a
    /// [`DrawnText::materialize_in`] that does only that gives. A mark the
    /// schema does not know, or that may not stand there (inside an inline
    /// container whose type refuses it), is left off. The color is not
    /// stored.
    ///
    /// A run shown in place of stored letters ([`Self::replaces`]) is
    /// stored in their place instead: the letters the two share are
    /// respelled, keeping every mark the stored ones had, and the shown
    /// letters past them are put in after with the last stored letter's
    /// formatting, or the stored letters past them taken out. Its own marks
    /// are how it is drawn, not what is stored.
    ///
    /// # Errors
    ///
    /// [`crate::model::ModelError`] for text that may not go in at the
    /// run's position, and the store's error.
    pub fn store(&self, doc: &mut Contents) -> Result<Materialized> {
        if self.replaces > 0 {
            return self.store_in_place(doc);
        }
        doc.insert(self.pos, &self.text)?;
        for (chars, marks) in self.mark_pieces() {
            let range = Range::new(self.pos + chars.start, self.pos + chars.end);
            let actual = doc.marks_at(range.start);
            for mark in actual.difference(marks) {
                doc.set_mark(range, mark, false)?;
            }
            for mark in marks.difference(&actual) {
                if doc.validate_mark(mark).is_ok() {
                    doc.set_mark(range, mark, true)?;
                }
            }
        }
        Ok(Materialized::Stored(self.pos))
    }

    fn store_in_place(&self, doc: &mut Contents) -> Result<Materialized> {
        let letters: Vec<char> = self.text.chars().collect();
        let stored = self.replaces;
        let common = stored.min(letters.len());
        if common > 0 {
            let shared: String = letters[..common].iter().collect();
            let range = Range::new(self.pos, self.pos + common);
            if doc.text_range(range) != shared {
                doc.respell(range, &shared)?;
            }
        }
        let end = self.pos + common;
        if letters.len() > stored {
            let marks = doc.marks_at(end - 1);
            let rest: String = letters[stored..].iter().collect();
            doc.insert(end, &rest)?;
            let added = Range::new(end, end + letters.len() - stored);
            let actual = doc.marks_at(end);
            for mark in actual.difference(&marks) {
                doc.set_mark(added, mark, false)?;
            }
            for mark in marks.difference(&actual) {
                doc.set_mark(added, mark, true)?;
            }
        } else if stored > letters.len() {
            doc.delete(Range::new(end, self.pos + stored))?;
        }
        Ok(Materialized::Stored(self.pos))
    }
}

/// Characters drawn at a caret position as a preview of what a command
/// would put there ([module docs](self), "A preview"): set with
/// [`crate::document::Edit::preview`].
///
/// Laid out and painted as text, its marks and color its own; never a
/// place for a caret, never copied, read, stored or undone.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnPreview {
    /// Where it stands: a caret position of a textblock's text, and an
    /// offset into the run drawn there (0 before the run, its length
    /// after it, any offset between to stand among its characters). A
    /// caret at this end is drawn before the preview. The editor follows
    /// the text with it: an edit or a merge before it moves it, and text
    /// put in at its position goes before it.
    pub at: TextEnd,
    /// What is drawn. A line break is drawn as a space; an empty preview
    /// is not drawn.
    pub text: String,
    /// The marks it is drawn with, as a [`DrawnRun`]'s.
    pub marks: BTreeSet<Mark>,
    /// Its color, `0xRRGGBBAA`, as a [`DrawnRun`]'s.
    pub color: Option<u32>,
}

impl DrawnPreview {
    /// `text` previewed at `at`, in the block's own look.
    pub fn new(at: TextEnd, text: impl Into<String>) -> DrawnPreview {
        DrawnPreview {
            at,
            text: text.into(),
            marks: BTreeSet::new(),
            color: None,
        }
    }

    /// This preview drawn with `marks`.
    #[must_use]
    pub fn with_marks(mut self, marks: impl IntoIterator<Item = Mark>) -> DrawnPreview {
        self.marks = marks.into_iter().collect();
        self
    }

    /// This preview drawn in `rgba`, `0xRRGGBBAA`.
    #[must_use]
    pub fn with_color(mut self, rgba: u32) -> DrawnPreview {
        self.color = Some(rgba);
        self
    }

    /// Its length in `char`s: what it lays out, which no offset counts.
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// True for a preview of nothing.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn as_run(&self) -> DrawnRun {
        DrawnRun {
            pos: self.at.pos,
            text: self.text.clone(),
            marks: self.marks.clone(),
            color: self.color,
            kind: DrawnKind::Chrome,
            spans: Vec::new(),
            replaces: 0,
        }
    }
}

/// What an edit that reaches a drawn run does, as
/// [`DrawnText::materialize_in`] is told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DrawnEditKind {
    /// Something goes in at the selection's start, in place of the
    /// selection: typed text, an input method's text or marked text, a
    /// line break or a new block, a paste, an inline atom, a rule, a
    /// table.
    Insert,
    /// Backspace: the selection, or the character, word or line before a
    /// caret, goes. Also a deletion an input method asks for before the
    /// caret.
    DeleteBackward,
    /// Delete: the selection, or what is after a caret, goes. Also a
    /// deletion an input method asks for after the caret.
    DeleteForward,
    /// Cut: the selection goes to the clipboard and out of the document.
    Cut,
    /// The selection's characters are written again, changed in place: a
    /// case transform.
    Transform,
}

/// An edit about to reach a drawn run: what it does, and the range it
/// does it over, in the document a [`DrawnText::materialize_in`] is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct DrawnEdit {
    /// What the edit does.
    pub kind: DrawnEditKind,
    /// The start of the range it replaces or deletes, with its offset
    /// into the run drawn there; for a caret, the caret.
    pub from: TextEnd,
    /// The range's end; for a caret, the caret again.
    pub to: TextEnd,
}

impl DrawnEdit {
    /// An edit of `kind` over `from..to` (either order).
    pub fn new(kind: DrawnEditKind, from: TextEnd, to: TextEnd) -> DrawnEdit {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        DrawnEdit { kind, from, to }
    }

    /// The edit is at a caret: it has no range of its own.
    pub fn is_caret(&self) -> bool {
        self.from == self.to
    }

    /// The edit's range holds the document range `range` whole: a
    /// container whose tokens are both inside it, say, goes whole with
    /// the edit, and so does any run drawn inside it.
    pub fn covers(&self, range: Range) -> bool {
        !self.is_caret() && self.from.pos <= range.start && range.end <= self.to.pos
    }
}

/// A [`DrawnText`] provider's answer to an edit about to reach one of its
/// runs ([`DrawnText::materialize_in`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Materialized {
    /// The run's characters are stored now, the first at this position in
    /// the document as the provider left it and the rest after it, one
    /// stored character for each drawn one. The edit runs on them.
    Stored(usize),
    /// The run stays drawn, and the edit runs on the document as it
    /// stands: what is typed at either stop goes in at the run's
    /// position, and a deletion that would reach across the run is refused
    /// ([`crate::engine::Rejection::DrawnText`]). What a provider that does
    /// not implement the hook answers.
    Drawn,
    /// The edit is refused with [`crate::engine::Rejection::DrawnText`],
    /// and nothing it or any provider wrote for it stays.
    Refused,
}

/// The document as a [`DrawnText::materialize_in`] is handed it: every
/// read of [`Contents`], and the writes a provider makes while an edit
/// waits on it. Storing the run, and the block type or inline container
/// attributes that say what the application keeps about the change. What
/// is written here and the edit are one undo step.
pub struct Materializing<'a> {
    doc: &'a mut Contents,
}

impl<'a> Materializing<'a> {
    pub(crate) fn new(doc: &'a mut Contents) -> Materializing<'a> {
        Materializing { doc }
    }

    /// Store `run` where it is drawn ([`DrawnRun::store`]), and answer
    /// where its first character now stands.
    ///
    /// # Errors
    ///
    /// As [`DrawnRun::store`].
    pub fn store(&mut self, run: &DrawnRun) -> Result<Materialized> {
        run.store(self.doc)
    }

    /// Give block `block` the type `kind`, keeping its text.
    ///
    /// # Errors
    ///
    /// [`crate::model::ModelError::UnknownBlock`] for an index past the
    /// last block, [`crate::model::ModelError::Schema`] for a type the
    /// schema refuses, and the store's error.
    pub fn set_block_type(&mut self, block: usize, kind: impl Into<Block>) -> Result<()> {
        self.doc.set_block_type(block, kind)
    }

    /// Set the attributes of the inline container `id`, keeping those not
    /// named.
    ///
    /// # Errors
    ///
    /// [`crate::model::ModelError::UnknownInline`] for an id the document
    /// has no container of, [`crate::model::ModelError::Schema`] for
    /// attributes its spec refuses, and the store's error.
    pub fn set_inline_attrs(
        &mut self,
        id: &InstanceId,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<()> {
        self.doc.set_inline_attrs(id, attrs)
    }

    fn contents(&mut self) -> &mut Contents {
        self.doc
    }
}

impl Deref for Materializing<'_> {
    type Target = Contents;

    fn deref(&self) -> &Contents {
        self.doc
    }
}

impl std::fmt::Debug for Materializing<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Materializing").finish_non_exhaustive()
    }
}

/// Which text is drawn where: the application's answer, computed from
/// outside the document and not stored in it, as a
/// [`crate::engine::hidden::HiddenText`] is.
///
/// The document asks it about itself as it stands, once after every
/// change (an edit, a merge, an undo), and again after
/// [`crate::document::Edit::redraw`]; the answer is kept
/// until then. So a run placed by something that follows the text by
/// itself (an inline container, an annotation) needs nothing more.
///
/// The answer may be in any order. Where two runs stand at one position,
/// the first in the answer is drawn and the rest are not. An
/// implementation that reads state the application changes shares it
/// through an `Rc<RefCell<_>>` it only reads, and the application calls
/// `redraw` after changing it.
///
/// ```
/// use proseframe::engine::drawn::{DrawnRun, DrawnText};
/// use proseframe::model::Contents;
///
/// /// "(empty)" drawn in every empty paragraph.
/// struct EmptyHint;
///
/// impl DrawnText for EmptyHint {
///     fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
///         doc.blocks()
///             .filter(|block| block.range.len() == 1)
///             .map(|block| DrawnRun::new(block.range.start + 1, "(empty)"))
///             .collect()
///     }
/// }
/// ```
pub trait DrawnText {
    /// The runs drawn in `doc` as it stands.
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun>;

    /// `edit` is about to reach `run`, which this provider drew: store it
    /// in `doc` and say where, leave it drawn, or refuse the edit (the
    /// module docs' "Materializing"). The default stores a run shown in
    /// place of stored letters and leaves any other drawn.
    ///
    /// What is written to `doc` here and the edit are one undo step, and
    /// all of it is taken back when the edit is refused, by this answer or
    /// by anything after it. `run` and `edit` are positions of `doc` as it
    /// stands. A typical answer stores the run where it is drawn,
    /// [`Materializing::store`], and writes whatever else the application
    /// keeps about the change beside it.
    ///
    /// Asked on the editor's own document, and also on a scratch copy of
    /// it when [`crate::Document::can`] tries the edit,
    /// so it writes only to the `doc` it is given.
    ///
    /// ```
    /// use proseframe::engine::drawn::{DrawnEdit, DrawnRun, DrawnText, Materialized, Materializing};
    /// use proseframe::model::{Contents, Result};
    ///
    /// /// A salutation drawn in the first paragraph while it is empty,
    /// /// which a person's first edit there turns into text.
    /// struct Greeting;
    ///
    /// impl DrawnText for Greeting {
    ///     fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
    ///         if doc.block_text(0).as_deref() == Some("") {
    ///             vec![DrawnRun::new(1, "Dear reader,")]
    ///         } else {
    ///             Vec::new()
    ///         }
    ///     }
    ///
    ///     fn materialize_in(
    ///         &self,
    ///         doc: &mut Materializing<'_>,
    ///         run: &DrawnRun,
    ///         _edit: &DrawnEdit,
    ///     ) -> Result<Materialized> {
    ///         doc.store(run)
    ///     }
    /// }
    ///
    /// # use std::rc::Rc;
    /// # use proseframe::engine::{Command, Editor, SurfaceConfig};
    /// # use proseframe::model::Document;
    /// let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
    /// editor.set_drawn_text("greeting", Rc::new(Greeting));
    /// // The caret is on the run's near side: what is typed goes in before
    /// // the stored salutation, and one Undo takes both back.
    /// editor.execute(Command::InsertText("Oh, ".into()))?;
    /// assert_eq!(editor.document().block_text(0).as_deref(), Some("Oh, Dear reader,"));
    /// editor.execute(Command::Undo)?;
    /// assert_eq!(editor.document().block_text(0).as_deref(), Some(""));
    /// # Ok::<(), proseframe::model::ModelError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Whatever writing to `doc` answers; the edit then fails with it, and
    /// nothing it or a provider wrote stays.
    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        self.materialize(doc.contents(), run, edit)
    }

    /// The Proseframe 0.2 form of [`Self::materialize_in`], handed the
    /// contents themselves. [`Self::materialize_in`] asks it unless a
    /// provider implements that instead; implement that.
    ///
    /// # Errors
    ///
    /// As [`Self::materialize_in`].
    fn materialize(
        &self,
        doc: &mut Contents,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        materialize_by_default(doc, run, edit)
    }
}

pub(crate) fn materialize_by_default(
    doc: &mut Contents,
    run: &DrawnRun,
    edit: &DrawnEdit,
) -> Result<Materialized> {
    let _ = edit;
    if run.replaces > 0 {
        run.store(doc)
    } else {
        Ok(Materialized::Drawn)
    }
}

/// A shared provider draws what it draws: so a feature can take a clone
/// of the `Rc` an application keeps to call the provider's own methods
/// ([`DrawByBlock::forget`], say).
impl<T: DrawnText + ?Sized> DrawnText for Rc<T> {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        (**self).runs(doc)
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        (**self).materialize_in(doc, run, edit)
    }

    fn materialize(
        &self,
        doc: &mut Contents,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        (**self).materialize(doc, run, edit)
    }
}

impl std::fmt::Debug for dyn DrawnText + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn DrawnText").finish_non_exhaustive()
    }
}

/// A drawn-text provider that answers one block at a time
/// ([`DrawByBlock`]): asked about a block when a change names it, and
/// about the blocks such a change reaches, never about the whole document
/// on every change.
pub trait DrawnBlocks {
    /// The runs drawn in block `block` of `doc` as it stands, positions in
    /// `doc`. Runs outside the block's text are not drawn.
    fn runs(&self, doc: &Contents, block: usize) -> Vec<DrawnRun>;

    /// The blocks whose runs a change in block `block` can change, asked
    /// again with it, in `doc`'s numbering. The block alone by default.
    /// Asked only about blocks a change named, never about blocks
    /// [`DrawByBlock::forget`] named.
    fn reach(&self, doc: &Contents, block: usize) -> std::ops::Range<usize> {
        let _ = doc;
        block..block + 1
    }

    /// As [`DrawnText::materialize_in`].
    ///
    /// # Errors
    ///
    /// As [`DrawnText::materialize_in`].
    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        self.materialize(doc.contents(), run, edit)
    }

    /// As [`DrawnText::materialize`].
    ///
    /// # Errors
    ///
    /// As [`DrawnText::materialize_in`].
    fn materialize(
        &self,
        doc: &mut Contents,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        materialize_by_default(doc, run, edit)
    }
}

/// A [`DrawnText`] over a provider that answers one block at a time: the
/// drawn twin of [`crate::engine::hidden::HideMarks`]. Each block's runs
/// are kept ([`crate::engine::block_cache::BlockCache`]) until a change
/// names the block or a block whose change reaches it, so a key typed in
/// one paragraph asks the provider about that paragraph.
///
/// [`crate::document::Edit::redraw`] asks again only about
/// the blocks [`Self::forget`] named; [`Self::forget_all`] and then a
/// redraw asks about every block.
///
/// ```
/// use std::rc::Rc;
/// use proseframe::engine::drawn::{DrawByBlock, DrawnBlocks, DrawnRun};
/// use proseframe::model::Contents;
///
/// /// "(empty)" drawn in every empty block.
/// struct EmptyHint;
///
/// impl DrawnBlocks for EmptyHint {
///     fn runs(&self, doc: &Contents, block: usize) -> Vec<DrawnRun> {
///         let Some(info) = doc.block(block) else { return Vec::new() };
///         if info.text_range().is_empty() {
///             vec![DrawnRun::new(info.text_range().start, "(empty)")]
///         } else {
///             Vec::new()
///         }
///     }
/// }
///
/// let provider = Rc::new(DrawByBlock::new(EmptyHint));
/// # let _ = provider;
/// ```
pub struct DrawByBlock<P> {
    provider: P,
    cache: RefCell<crate::engine::block_cache::BlockCache<Vec<DrawnRun>>>,
}

impl<P: DrawnBlocks> DrawByBlock<P> {
    /// Draw what `provider` answers, block by block.
    pub fn new(provider: P) -> DrawByBlock<P> {
        DrawByBlock {
            provider,
            cache: RefCell::new(crate::engine::block_cache::BlockCache::new().in_view_first()),
        }
    }

    /// The same provider, also asked about every block again when a change
    /// writes one of the side objects `names`, or when its side objects are
    /// not known
    /// ([`BlockCache::reading_objects`](crate::engine::block_cache::BlockCache::reading_objects)):
    /// for runs that read a side object, which no change to the text names
    /// a block for. After such a change the layout asks the blocks it
    /// draws first and the rest in the frames after
    /// ([`BlockCache::in_view_first`](crate::engine::block_cache::BlockCache::in_view_first));
    /// [`DrawnText::runs`] asked outside a layout asks every block.
    #[must_use]
    pub fn reading_objects<S: Into<String>>(
        self,
        names: impl IntoIterator<Item = S>,
    ) -> DrawByBlock<P> {
        DrawByBlock {
            provider: self.provider,
            cache: RefCell::new(self.cache.into_inner().reading_objects(names)),
        }
    }

    /// The provider.
    pub fn provider(&self) -> &P {
        &self.provider
    }

    /// Ask about `blocks` again at the next change or redraw, numbered as
    /// the document last stood when this was asked. Only these blocks are
    /// asked: a forget is not a change, so [`DrawnBlocks::reach`] is not
    /// asked about them.
    pub fn forget(&self, blocks: std::ops::Range<usize>) {
        self.cache.borrow_mut().forget(blocks);
    }

    /// Ask about every block again at the next change or redraw.
    pub fn forget_all(&self) {
        self.cache.borrow_mut().forget_all();
    }
}

impl<P> std::fmt::Debug for DrawByBlock<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DrawByBlock").finish_non_exhaustive()
    }
}

impl<P: DrawnBlocks> DrawnText for DrawByBlock<P> {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        let mut cache = self.cache.borrow_mut();
        cache.update_reaching(
            doc,
            |doc, block| self.provider.reach(doc, block),
            |doc, block| {
                let text = doc.cache.block_start(block) + 1;
                let end = text + doc.cache.block_parts(block).1;
                self.provider
                    .runs(doc, block)
                    .into_iter()
                    .filter(|run| text <= run.pos && run.pos <= end)
                    .map(|run| DrawnRun {
                        pos: run.pos - text,
                        ..run
                    })
                    .collect()
            },
        );
        let mut out = Vec::new();
        for (block, runs) in cache.iter() {
            if runs.is_empty() {
                continue;
            }
            let text = doc.cache.block_start(block) + 1;
            out.extend(runs.iter().map(|run| DrawnRun {
                pos: run.pos + text,
                ..run.clone()
            }));
        }
        out
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        self.provider.materialize_in(doc, run, edit)
    }

    fn materialize(
        &self,
        doc: &mut Contents,
        run: &DrawnRun,
        edit: &DrawnEdit,
    ) -> Result<Materialized> {
        self.provider.materialize(doc, run, edit)
    }
}

/// One end of a text selection: a document position, and an offset into
/// the run drawn there ([`DrawnRun`]), counted in `char`s.
///
/// Offset 0 is before the run (and where no run is drawn); the run's
/// length is after it. Ordered by position and then offset, which is the
/// order the ends stand in on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextEnd {
    /// The document position.
    pub pos: usize,
    /// The offset into the run drawn at `pos`.
    pub inner: usize,
}

impl TextEnd {
    /// An end at `pos`, `inner` characters into the run drawn there.
    pub const fn new(pos: usize, inner: usize) -> TextEnd {
        TextEnd { pos, inner }
    }

    /// An end at `pos`, before any run drawn there.
    pub const fn at(pos: usize) -> TextEnd {
        TextEnd { pos, inner: 0 }
    }
}

/// One stretch of a [`Reading`]: characters the document holds, or a run
/// drawn between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadingPiece {
    /// The document's text over these positions: a block boundary reads
    /// as `\n`, an inline atom or an inline container's token as its
    /// object character (U+FFFC).
    Stored(Range),
    /// The run drawn at this position.
    Drawn(usize),
    /// The stored letters of these positions, read as the letters shown in
    /// their place, one for one.
    Shown(Range),
}

/// What a range of the document reads as with its drawn runs in place
/// ([`Drawn::reading`]): the text, and which stretches of it are stored
/// and which are drawn. What a search over what the reader sees, or a
/// check that should pass over drawn text (spelling), reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// The text, stored and drawn together, block boundaries as `\n`.
    pub text: String,
    /// The stretches of `text`, in order: each with the byte range of
    /// `text` it is.
    pub pieces: Vec<(std::ops::Range<usize>, ReadingPiece)>,
}

/// The runs drawn in one state of a document: every provider's answer,
/// resolved against the document it was asked about.
///
/// Sorted by position, one run per position, every run non-empty and at a
/// position where a caret may stand in a textblock's text, outside hidden
/// text. Positions are that document's; the editor and the layout each
/// use it with the document state it was resolved for and resolve again
/// after a change. The preview, if one is drawn, is beside the runs
/// ([`Drawn::preview`]): it is none of them.
#[derive(Debug, Default)]
pub struct Drawn {
    answer: Rc<Answer>,
    preview: Option<DrawnPreview>,
    stamp: Option<(ChangeMark, u64, u64)>,
    left: Vec<usize>,
}

#[derive(Debug, Default)]
struct Answer {
    runs: Vec<DrawnRun>,
    sources: Vec<Option<Rc<dyn DrawnText>>>,
    shown: Vec<DrawnRun>,
    shown_sources: Vec<Option<Rc<dyn DrawnText>>>,
    hidden: Vec<Range>,
}

type Sourced = (DrawnRun, Option<Rc<dyn DrawnText>>);

impl Drawn {
    /// Resolve `runs` against `doc` with `hidden` hidden: sort them, keep
    /// the first run at each position, and leave out empty runs, runs at
    /// no caret position of a textblock's text, and runs inside hidden
    /// text. A run shown in place of stored letters is kept when they are
    /// plain text of one textblock, none of them hidden, and no earlier
    /// such run holds one of them. What
    /// [`Hiding::drawn`](crate::engine::hidden::Hiding::drawn) does with
    /// its providers' answers; public so a layout used without an editor
    /// can be given a set (`crate::extension::layout::DocumentLayout::set_drawn`).
    /// Stored letters a shorter shown text has none for are hidden only
    /// through a [`Hiding`](crate::engine::hidden::Hiding).
    pub fn resolve(doc: &Contents, runs: Vec<DrawnRun>, hidden: &Hidden) -> Drawn {
        Drawn::resolve_drawn_by(doc, runs.into_iter().map(|run| (run, None)), hidden)
    }

    fn resolve_drawn_by(
        doc: &Contents,
        runs: impl IntoIterator<Item = Sourced>,
        hidden: &Hidden,
    ) -> Drawn {
        let (shown, pure): (Vec<Sourced>, Vec<Sourced>) =
            runs.into_iter().partition(|(run, _)| run.replaces > 0);
        let shown = accept_shown(doc, hidden, shown);
        let tails = shown.iter().filter_map(|(run, _)| tail_of(doc, run));
        let mut runs: Vec<Sourced> = tails
            .map(|tail| (tail, None))
            .chain(
                pure.into_iter()
                    .filter(|(run, _)| !inside_shown(&shown, run.pos)),
            )
            .filter(|(run, _)| !run.text.is_empty() && drawable_at(doc, hidden, run.pos))
            .map(|(mut run, source)| {
                run.text = without_line_breaks(run.text);
                (run, source)
            })
            .collect();
        runs.sort_by_key(|(run, _)| run.pos);
        runs.dedup_by_key(|(run, _)| run.pos);
        let (runs, sources) = runs.into_iter().unzip();
        let (shown, shown_sources) = shown.into_iter().unzip();
        Drawn {
            answer: Rc::new(Answer {
                runs,
                sources,
                shown,
                shown_sources,
                hidden: hidden.spans().to_vec(),
            }),
            preview: None,
            stamp: None,
            left: Vec::new(),
        }
    }

    pub(crate) fn left(&self) -> &[usize] {
        &self.left
    }

    /// This set with `preview` drawn as well, resolved against `doc` (the
    /// document state the runs were resolved for) with `hidden` hidden:
    /// left out when it is empty or its position is no caret position of
    /// a textblock's text outside hidden text, and its offset at most the
    /// length of the run drawn there (0 where none is). For a layout used
    /// without a document; a document's preview is
    /// [`crate::document::Edit::preview`].
    #[must_use]
    pub fn with_preview(
        mut self,
        doc: &Contents,
        preview: Option<DrawnPreview>,
        hidden: &Hidden,
    ) -> Drawn {
        self.preview = preview.and_then(|preview| self.resolve_preview(doc, preview, hidden));
        self
    }

    fn resolve_preview(
        &self,
        doc: &Contents,
        mut preview: DrawnPreview,
        hidden: &Hidden,
    ) -> Option<DrawnPreview> {
        if preview.text.is_empty() || !drawable_at(doc, hidden, preview.at.pos) {
            return None;
        }
        preview.at = self.clamp(preview.at);
        preview.text = without_line_breaks(preview.text);
        Some(preview)
    }

    /// Nothing is drawn: no run, no shown letters and no preview.
    pub fn is_empty(&self) -> bool {
        self.answer.runs.is_empty() && self.answer.shown.is_empty() && self.preview.is_none()
    }

    /// Every run drawn between characters, by position. The preview is
    /// none of them, nor is a run shown in place of stored letters
    /// ([`Self::shown`]); the letters such a run shows past the stored ones
    /// are a run of this list at the end of them.
    pub fn runs(&self) -> &[DrawnRun] {
        &self.answer.runs
    }

    /// Every run shown in place of stored letters ([module docs](self),
    /// "Shown letters"), by position, none holding another's letters.
    pub fn shown(&self) -> &[DrawnRun] {
        &self.answer.shown
    }

    /// The run shown in place of the stored letter at `pos`, if one is.
    pub fn shown_over(&self, pos: usize) -> Option<&DrawnRun> {
        let shown = &self.answer.shown;
        let i = shown.partition_point(|run| run.pos + run.replaces <= pos);
        shown.get(i).filter(|run| run.pos <= pos)
    }

    /// The shown letters of the block whose text starts at `text_start`
    /// and holds `chars` characters: each run shown in place of its stored
    /// letters, with its position as an offset into that text.
    pub fn block_shown(&self, text_start: usize, chars: usize) -> Vec<(usize, &DrawnRun)> {
        let shown = &self.answer.shown;
        let a = shown.partition_point(|run| run.pos < text_start);
        let b = shown.partition_point(|run| run.pos < text_start + chars);
        shown[a..b.max(a)]
            .iter()
            .map(|run| (run.pos - text_start, run))
            .collect()
    }

    /// The hidden text this was resolved with, merged: what
    /// [`Self::reading`] leaves out.
    pub fn hidden_spans(&self) -> &[Range] {
        &self.answer.hidden
    }

    /// The preview, where it is drawn ([module docs](self), "A preview").
    pub fn preview(&self) -> Option<&DrawnPreview> {
        self.preview.as_ref()
    }

    /// The preview in the block whose text starts at `text_start` and
    /// holds `chars` characters, with its position as an offset into that
    /// text, as [`Self::block_runs`] gives a run's.
    pub fn block_preview(&self, text_start: usize, chars: usize) -> Option<(usize, &DrawnPreview)> {
        self.preview
            .as_ref()
            .filter(|preview| (text_start..=text_start + chars).contains(&preview.at.pos))
            .map(|preview| (preview.at.pos - text_start, preview))
    }

    /// The run drawn at `pos`, if one is.
    pub fn at(&self, pos: usize) -> Option<&DrawnRun> {
        let runs = &self.answer.runs;
        runs.binary_search_by_key(&pos, |run| run.pos)
            .ok()
            .map(|i| &runs[i])
    }

    /// The runs at positions `range.start..=range.end`: every run drawn
    /// between two positions of the range, its two ends included.
    pub fn within(&self, range: Range) -> &[DrawnRun] {
        let a = self
            .answer
            .runs
            .partition_point(|run| run.pos < range.start);
        let b = self.answer.runs.partition_point(|run| run.pos <= range.end);
        &self.answer.runs[a..b.max(a)]
    }

    /// The runs that lie whole between `from` and `to` (either order):
    /// a run at a position strictly between the two, or at an end's
    /// position on the inside of that end (an end at offset 0 has the run
    /// after it, an end at the run's length before it).
    pub fn held(&self, from: TextEnd, to: TextEnd) -> impl Iterator<Item = &DrawnRun> {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        self.within(Range::new(from.pos, to.pos))
            .iter()
            .filter(move |run| {
                (run.pos > from.pos || from.inner == 0) && (run.pos < to.pos || to.inner > 0)
            })
    }

    /// What of the runs lies between `from` and `to` (either order): each
    /// run [`Self::held`] holds whole, and the part of a run an end stands
    /// among the characters of (from the first end's offset, to the last
    /// end's), each a run of its own position, look and kind with that
    /// part's text. What a copy of a selection holds of drawn text.
    pub fn held_parts(&self, from: TextEnd, to: TextEnd) -> Vec<DrawnRun> {
        let (from, to) = if from <= to { (from, to) } else { (to, from) };
        self.within(Range::new(from.pos, to.pos))
            .iter()
            .filter_map(|run| {
                let len = run.len();
                let start = if run.pos == from.pos {
                    from.inner.min(len)
                } else {
                    0
                };
                let end = if run.pos == to.pos {
                    to.inner.min(len)
                } else {
                    len
                };
                if start >= end {
                    return None;
                }
                Some(run.cut(start, end))
            })
            .collect()
    }

    pub(crate) fn reached(
        &self,
        kind: DrawnEditKind,
        from: TextEnd,
        to: TextEnd,
    ) -> Vec<(DrawnRun, Rc<dyn DrawnText>)> {
        let edit = DrawnEdit::new(kind, from, to);
        let runs = &self.answer.runs;
        let a = runs.partition_point(|run| run.pos < edit.from.pos);
        let b = runs.partition_point(|run| run.pos <= edit.to.pos);
        let pure = (a..b.max(a))
            .filter(|&i| reaches(&edit, &runs[i]))
            .filter_map(|i| Some((runs[i].clone(), self.answer.sources.get(i)?.clone()?)));
        let shown = &self.answer.shown;
        let a = shown.partition_point(|run| run.pos + run.replaces < edit.from.pos);
        let b = shown.partition_point(|run| run.pos <= edit.to.pos);
        let over = (a..b.max(a))
            .filter(|&i| reaches_shown(&edit, &shown[i]))
            .filter_map(|i| Some((shown[i].clone(), self.answer.shown_sources.get(i)?.clone()?)));
        pure.chain(over).collect()
    }

    /// The document state and generations this was resolved for: `None`
    /// for one made by [`Drawn::resolve`] outside a hiding.
    pub fn stamp(&self) -> Option<(ChangeMark, u64, u64)> {
        self.stamp
    }

    /// The runs of the block whose text starts at `text_start` and holds
    /// `chars` characters, each with its position as an offset into that
    /// text: the offset of the character after its gap (`chars` for one
    /// at the end).
    pub fn block_runs(&self, text_start: usize, chars: usize) -> Vec<(usize, &DrawnRun)> {
        self.within(Range::new(text_start, text_start + chars))
            .iter()
            .map(|run| (run.pos - text_start, run))
            .collect()
    }

    /// The length of the run drawn at `pos`: 0 where none is.
    pub fn len_at(&self, pos: usize) -> usize {
        self.at(pos).map_or(0, DrawnRun::len)
    }

    /// `end` with its offset at most the length of the run drawn at its
    /// position, and 0 where none is.
    pub fn clamp(&self, end: TextEnd) -> TextEnd {
        match self.at(end.pos) {
            Some(run) => TextEnd::new(end.pos, end.inner.min(run.len())),
            None => TextEnd::at(end.pos),
        }
    }

    /// The nearer edge of the run at `end.pos` for an offset into it: its
    /// start up to half way, its end past that. 0 where no run is drawn.
    pub fn nearer_edge(&self, end: TextEnd) -> TextEnd {
        match self.at(end.pos) {
            Some(run) if end.inner * 2 > run.len() => TextEnd::new(end.pos, run.len()),
            _ => TextEnd::at(end.pos),
        }
    }

    /// What `range` of `doc` reads as: the runs drawn in it in place, the
    /// letters shown in place of stored ones read as shown, and the stored
    /// letters of the hidden text this was resolved with left out. A run
    /// at the range's start or end position is in it. `doc` is the document
    /// state this was resolved for. The preview is not text and is not in
    /// it.
    pub fn reading(&self, doc: &Contents, range: Range) -> Reading {
        let range = Range::new(range.start.min(doc.len()), range.end.min(doc.len()));
        let mut out = Reading::default();
        let push = |out: &mut Reading, text: &str, piece: ReadingPiece| {
            if text.is_empty() {
                return;
            }
            let start = out.text.len();
            out.text.push_str(text);
            out.pieces.push((start..out.text.len(), piece));
        };
        let stored = |out: &mut Reading, from: usize, to: usize| {
            let mut at = from;
            for span in self.hidden_in(Range::new(from, to)) {
                push(
                    out,
                    &stored_text(doc, Range::new(at, span.start)),
                    ReadingPiece::Stored(Range::new(at, span.start)),
                );
                at = span.end;
            }
            if at < to {
                push(
                    out,
                    &stored_text(doc, Range::new(at, to)),
                    ReadingPiece::Stored(Range::new(at, to)),
                );
            }
        };
        let mut at = range.start;
        let runs = self.within(range);
        let shown = self.answer.shown.as_slice();
        let first = shown.partition_point(|run| run.pos + run.replaces <= range.start);
        let mut shown = shown[first..]
            .iter()
            .take_while(|run| run.pos < range.end)
            .peekable();
        let mut runs = runs.iter().peekable();
        loop {
            let next_run = runs.peek().map(|run| run.pos);
            let next_shown = shown.peek().map(|run| run.pos.max(at));
            let take_run = match (next_run, next_shown) {
                (Some(pos), Some(from)) => pos <= from,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            if take_run {
                let Some(run) = runs.next() else { break };
                stored(&mut out, at, run.pos.max(at));
                push(&mut out, &run.text, ReadingPiece::Drawn(run.pos));
                at = at.max(run.pos);
            } else {
                let Some(run) = shown.next() else { break };
                let from = run.pos.max(at);
                stored(&mut out, at, from);
                let common = run.replaces.min(run.len());
                let to = (run.pos + common).min(range.end);
                if to > from {
                    let letters: String = run
                        .text
                        .chars()
                        .skip(from - run.pos)
                        .take(to - from)
                        .collect();
                    push(
                        &mut out,
                        &letters,
                        ReadingPiece::Shown(Range::new(from, to)),
                    );
                }
                at = (run.pos + run.replaces).min(range.end).max(to);
            }
        }
        stored(&mut out, at, range.end);
        out
    }

    fn hidden_in(&self, range: Range) -> impl Iterator<Item = Range> + '_ {
        let spans = &self.answer.hidden;
        let first = spans.partition_point(|span| span.end <= range.start);
        spans[first..]
            .iter()
            .take_while(move |span| span.start < range.end)
            .map(move |span| Range::new(span.start.max(range.start), span.end.min(range.end)))
    }
}

fn shown_ends(run: &DrawnRun) -> (TextEnd, TextEnd) {
    let end = run.pos + run.replaces;
    (
        TextEnd::at(run.pos),
        TextEnd::new(end, run.len().saturating_sub(run.replaces)),
    )
}

fn reaches_shown(edit: &DrawnEdit, run: &DrawnRun) -> bool {
    let (start, end) = shown_ends(run);
    if !edit.is_caret() {
        return edit.from < end && start < edit.to;
    }
    let at = edit.from;
    match edit.kind {
        DrawnEditKind::Insert => start < at && at < end,
        DrawnEditKind::DeleteBackward => start < at && at <= end,
        DrawnEditKind::DeleteForward => start <= at && at < end,
        DrawnEditKind::Cut | DrawnEditKind::Transform => false,
    }
}

fn offset_in(run: &DrawnRun, end: TextEnd) -> Option<usize> {
    let len = run.len();
    if run.replaces == 0 {
        return (end.pos == run.pos).then(|| end.inner.min(len));
    }
    let (start, stop) = (run.pos, run.pos + run.replaces);
    let common = run.replaces.min(len);
    if end.pos == stop && end.inner > 0 && len > run.replaces {
        return Some(run.replaces + end.inner.min(len - run.replaces));
    }
    if end.inner > 0 || end.pos < start || end.pos > stop {
        return None;
    }
    Some(if end.pos <= start + common {
        end.pos - start
    } else {
        len
    })
}

fn reaches(edit: &DrawnEdit, run: &DrawnRun) -> bool {
    let start = TextEnd::at(run.pos);
    let end = TextEnd::new(run.pos, run.len());
    let holds = !edit.is_caret() && start < edit.to && edit.from < end;
    let at = edit.from.pos == run.pos;
    match edit.kind {
        DrawnEditKind::Insert => holds || at,
        DrawnEditKind::DeleteBackward => holds || (edit.is_caret() && at && edit.from.inner > 0),
        DrawnEditKind::DeleteForward => {
            holds || (edit.is_caret() && at && edit.from.inner < run.len())
        }
        DrawnEditKind::Cut | DrawnEditKind::Transform => holds,
    }
}

pub(crate) fn reach_of(cmd: &crate::engine::Command) -> Option<DrawnEditKind> {
    use crate::engine::Command::*;
    Some(match cmd {
        InsertText(_)
        | InsertLineBreak
        | SplitBlock
        | InsertHorizontalRule
        | InsertAtom { .. }
        | Paste(_)
        | InsertTable { .. } => DrawnEditKind::Insert,
        DeleteBackward(_) => DrawnEditKind::DeleteBackward,
        DeleteForward(_) => DrawnEditKind::DeleteForward,
        Cut => DrawnEditKind::Cut,
        TransformCase(_) => DrawnEditKind::Transform,
        _ => return None,
    })
}

enum Place {
    Run(usize, usize, TextEnd),
    At(crate::model::Cursor),
}

fn stored_text(doc: &Contents, range: Range) -> String {
    let mut out = String::new();
    for piece in doc.cache.slice(range) {
        match piece {
            crate::model::spans::Piece::Block(_) => out.push('\n'),
            crate::model::spans::Piece::Text(run) => out.push_str(&run.text),
        }
    }
    out
}

fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{2028}' | '\u{2029}' | '\u{0B}' | '\u{0C}' | '\u{85}'
    )
}

fn without_line_breaks(text: String) -> String {
    if text.chars().any(is_line_break) {
        text.chars()
            .map(|c| if is_line_break(c) { ' ' } else { c })
            .collect()
    } else {
        text
    }
}

fn drawable_at(doc: &Contents, hidden: &Hidden, pos: usize) -> bool {
    if pos == 0 || pos > doc.len() {
        return false;
    }
    let index = doc.cache.block_index_at(pos - 1);
    if doc.cache.is_atom(index, doc.schema()) {
        return false;
    }
    let start = doc.cache.block_start(index) + 1;
    let end = start + doc.cache.block_parts(index).1;
    (start..=end).contains(&pos) && hidden.caret_allowed(doc, pos)
}

fn accept_shown(doc: &Contents, hidden: &Hidden, mut shown: Vec<Sourced>) -> Vec<Sourced> {
    shown.sort_by_key(|(run, _)| run.pos);
    let mut out: Vec<Sourced> = Vec::with_capacity(shown.len());
    for (mut run, source) in shown {
        run.text = without_line_breaks(run.text);
        let fits = match hidden.shown_spans() {
            Some(spans) => spans
                .binary_search_by_key(&run.pos, |span| span.start)
                .is_ok_and(|i| spans[i].end == run.pos + run.replaces),
            None => shown_fits(doc, hidden.spans(), &run),
        };
        let clear = out
            .last()
            .is_none_or(|(before, _)| before.pos + before.replaces <= run.pos);
        if fits && clear {
            out.push((run, source));
        }
    }
    out
}

pub(crate) fn shown_fits(doc: &Contents, hidden: &[Range], run: &DrawnRun) -> bool {
    let range = run.stored_range();
    if run.replaces == 0 || run.text.is_empty() || range.start == 0 || range.end > doc.len() {
        return false;
    }
    let index = doc.cache.block_index_at(range.start - 1);
    if doc.cache.is_atom(index, doc.schema()) {
        return false;
    }
    let start = doc.cache.block_start(index) + 1;
    let end = start + doc.cache.block_parts(index).1;
    if range.start < start || range.end > end {
        return false;
    }
    let i = hidden.partition_point(|span| span.end <= range.start);
    if hidden.get(i).is_some_and(|span| span.start < range.end) {
        return false;
    }
    !doc.cache
        .claims_within(index, range.start - start..range.end - start)
}

fn inside_shown(shown: &[Sourced], pos: usize) -> bool {
    let i = shown.partition_point(|(over, _)| over.pos < pos);
    i > 0 && pos < shown[i - 1].0.pos + shown[i - 1].0.replaces
}

fn tail_of(doc: &Contents, run: &DrawnRun) -> Option<DrawnRun> {
    let letters = run.len();
    if letters <= run.replaces {
        return None;
    }
    let end = run.pos + run.replaces;
    let text: String = run.text.chars().skip(run.replaces).collect();
    Some(DrawnRun {
        marks: doc.marks_at(end - 1),
        color: run.color,
        ..DrawnRun::new(end, text)
    })
}

type Stamp = (ChangeMark, u64, u64);

pub(crate) struct Asked {
    pub(crate) runs: Vec<Sourced>,
    pub(crate) shows: bool,
    pub(crate) left: Vec<usize>,
}

type AskedAt = ((ChangeMark, u64), Rc<Asked>);

type AnswerAt = (Stamp, Rc<Answer>, Vec<usize>);

#[derive(Debug)]
pub(crate) struct Drawing {
    providers: RefCell<Vec<(String, Rc<dyn DrawnText>)>>,
    generation: Cell<u64>,
    asked: Cell<u64>,
    raw: RefCell<Option<AskedAt>>,
    answer: RefCell<Option<AnswerAt>>,
    preview: RefCell<Option<(crate::model::Cursor, DrawnPreview)>>,
    cache: RefCell<Option<Rc<Drawn>>>,
    empty: Rc<Drawn>,
}

impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked")
            .field("runs", &self.runs.len())
            .finish_non_exhaustive()
    }
}

impl Default for Drawing {
    fn default() -> Drawing {
        Drawing {
            providers: RefCell::new(Vec::new()),
            generation: Cell::new(0),
            asked: Cell::new(0),
            raw: RefCell::new(None),
            answer: RefCell::new(None),
            preview: RefCell::new(None),
            cache: RefCell::new(None),
            empty: Rc::new(Drawn::default()),
        }
    }
}

impl Drawing {
    pub(crate) fn asked_for(
        &self,
        doc: &Contents,
        first: Option<&[std::ops::Range<usize>]>,
    ) -> Option<Rc<Asked>> {
        if self.providers.borrow().is_empty() {
            return None;
        }
        let at = (doc.change_mark(), self.asked.get());
        if let Some((stamp, asked)) = self.raw.borrow().as_ref()
            && *stamp == at
            && crate::engine::hidden::covers(&asked.left, first)
        {
            return Some(asked.clone());
        }
        let mut runs: Vec<Sourced> = Vec::new();
        let mut left = Vec::new();
        for (_, provider) in self.providers.borrow().iter() {
            let (answer, later) = doc.asking_first(first, || provider.runs(doc));
            runs.extend(answer.into_iter().map(|run| (run, Some(provider.clone()))));
            left.extend(later);
        }
        left.sort_unstable();
        left.dedup();
        let shows = runs.iter().any(|(run, _)| run.replaces > 0);
        let asked = Rc::new(Asked { runs, shows, left });
        *self.raw.borrow_mut() = Some((at, asked.clone()));
        Some(asked)
    }

    pub(crate) fn asked_count(&self) -> u64 {
        self.asked.get()
    }

    pub(crate) fn resolve_for(
        &self,
        doc: &Contents,
        hidden: &Hidden,
        hiding_generation: u64,
        first: Option<&[std::ops::Range<usize>]>,
    ) -> Rc<Drawn> {
        if !self.is_active() && hidden.is_empty() {
            return self.empty.clone();
        }
        let stamp = (doc.change_mark(), hiding_generation, self.generation.get());
        if let Some(drawn) = self.cache.borrow().as_ref()
            && drawn.stamp == Some(stamp)
            && crate::engine::hidden::covers(&drawn.left, first)
        {
            return drawn.clone();
        }
        let asked = (doc.change_mark(), hiding_generation, self.asked.get());
        let kept = self
            .answer
            .borrow()
            .as_ref()
            .filter(|(at, _, left)| *at == asked && crate::engine::hidden::covers(left, first))
            .map(|(_, answer, left)| (answer.clone(), left.clone()));
        let (answer, mut left) = match kept {
            Some(kept) => kept,
            None => {
                let (runs, left) = self
                    .asked_for(doc, first)
                    .map(|asked| (asked.runs.clone(), asked.left.clone()))
                    .unwrap_or_default();
                let answer = Drawn::resolve_drawn_by(doc, runs, hidden).answer;
                *self.answer.borrow_mut() = Some((asked, answer.clone(), left.clone()));
                (answer, left)
            }
        };
        left.extend_from_slice(hidden.left());
        left.sort_unstable();
        left.dedup();
        let mut drawn = Drawn {
            answer,
            preview: None,
            stamp: Some(stamp),
            left,
        };
        let preview = self
            .preview
            .borrow()
            .as_ref()
            .and_then(|(cursor, preview)| {
                let pos = doc.position(cursor).ok()?;
                Some(DrawnPreview {
                    at: TextEnd::new(pos, preview.at.inner),
                    ..preview.clone()
                })
            });
        drawn.preview = preview.and_then(|preview| drawn.resolve_preview(doc, preview, hidden));
        let drawn = Rc::new(drawn);
        *self.cache.borrow_mut() = Some(drawn.clone());
        drawn
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub(crate) fn is_active(&self) -> bool {
        !self.providers.borrow().is_empty() || self.preview.borrow().is_some()
    }

    pub(crate) fn set_preview(&self, doc: &Contents, preview: Option<DrawnPreview>) {
        let preview = preview.and_then(|preview| {
            let cursor = doc.cursor_at(preview.at.pos).ok()?;
            Some((cursor, preview))
        });
        let mut slot = self.preview.borrow_mut();
        let same = match (slot.as_ref(), preview.as_ref()) {
            (None, None) => true,
            (Some((_, a)), Some((_, b))) => a == b,
            _ => false,
        };
        if same {
            return;
        }
        *slot = preview;
        drop(slot);
        self.generation.set(self.generation.get() + 1);
        *self.cache.borrow_mut() = None;
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.providers
            .borrow()
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub(crate) fn set(
        &self,
        name: String,
        provider: Rc<dyn DrawnText>,
    ) -> Option<Rc<dyn DrawnText>> {
        let mut providers = self.providers.borrow_mut();
        let previous = match providers.iter_mut().find(|(n, _)| *n == name) {
            Some((_, slot)) => Some(std::mem::replace(slot, provider)),
            None => {
                providers.push((name, provider));
                None
            }
        };
        drop(providers);
        self.changed();
        previous
    }

    pub(crate) fn remove(&self, name: &str) -> Option<Rc<dyn DrawnText>> {
        let mut providers = self.providers.borrow_mut();
        let at = providers.iter().position(|(n, _)| n == name)?;
        let (_, previous) = providers.remove(at);
        drop(providers);
        self.changed();
        Some(previous)
    }

    pub(crate) fn changed(&self) {
        self.generation.set(self.generation.get() + 1);
        self.asked.set(self.asked.get() + 1);
        *self.cache.borrow_mut() = None;
        *self.answer.borrow_mut() = None;
        *self.raw.borrow_mut() = None;
    }

    pub(crate) fn detached(&self) -> Drawing {
        Drawing {
            providers: RefCell::new(self.providers.borrow().clone()),
            generation: Cell::new(self.generation.get()),
            asked: Cell::new(self.asked.get()),
            raw: RefCell::new(None),
            answer: RefCell::new(None),
            preview: RefCell::new(self.preview.borrow().clone()),
            cache: RefCell::new(None),
            empty: self.empty.clone(),
        }
    }
}

/// The editor and drawn runs: what an edit at the selection reaches, and
/// the gate that asks their providers first.
impl Editor {
    pub(crate) fn drawn_reached(
        &self,
        kinds: &[DrawnEditKind],
    ) -> Vec<(DrawnRun, Rc<dyn DrawnText>, DrawnEditKind)> {
        if !self.hiding.draws() || !matches!(self.selection, Selection::Text { .. }) {
            return Vec::new();
        }
        let drawn = self.drawn_spanned(&self.selection);
        if drawn.runs().is_empty() && drawn.shown().is_empty() {
            return Vec::new();
        }
        let (anchor, head) = self.edit_ends();
        let mut out: Vec<(DrawnRun, Rc<dyn DrawnText>, DrawnEditKind)> = Vec::new();
        for &kind in kinds {
            for (run, source) in drawn.reached(kind, anchor, head) {
                if !out
                    .iter()
                    .any(|(seen, _, _)| seen.pos == run.pos && seen.replaces == run.replaces)
                {
                    out.push((run, source, kind));
                }
            }
        }
        out.sort_by_key(|(run, _, _)| (run.pos, run.replaces));
        out
    }

    fn edit_ends(&self) -> (TextEnd, TextEnd) {
        let (anchor, head) = (self.selection.anchor_end(), self.selection.head_end());
        if anchor.inner == 0 && head.inner == 0 {
            return (anchor, head);
        }
        let drawn = self.drawn();
        (drawn.clamp(anchor), drawn.clamp(head))
    }

    pub(crate) fn select_ends(&mut self, anchor: TextEnd, head: TextEnd) {
        self.move_selection(Selection::ends(anchor, head));
        self.sync_doc_selection();
    }

    pub(crate) fn materializing<T>(
        &mut self,
        reached: Vec<(DrawnRun, Rc<dyn DrawnText>, DrawnEditKind)>,
        edit: impl FnOnce(&mut Editor) -> Result<T>,
        kept: impl FnOnce(&T) -> bool,
        refused: impl FnOnce(crate::engine::Rejection) -> T,
    ) -> Result<T> {
        if reached.is_empty() {
            return edit(self);
        }
        let selection = self.selection.clone();
        let stored = self.stored_marks.clone();
        let ran = Cell::new(false);
        let held = Cell::new(false);
        let answer = self.grouped_if(
            |ed| match ed.materialize_reached(reached)? {
                Some(rejection) => Ok(refused(rejection)),
                None => {
                    ran.set(true);
                    edit(ed)
                }
            },
            |answer| {
                held.set(ran.get() && kept(answer));
                held.get()
            },
        );
        if !held.get() {
            self.selection = selection;
            self.stored_marks = stored;
        }
        answer
    }

    pub(crate) fn materialize_reached(
        &mut self,
        reached: Vec<(DrawnRun, Rc<dyn DrawnText>, DrawnEditKind)>,
    ) -> Result<Option<crate::engine::Rejection>> {
        let (anchor, head) = self.edit_ends();
        let place = |ed: &Editor, end: TextEnd| -> Result<Place> {
            Ok(
                match reached
                    .iter()
                    .enumerate()
                    .find_map(|(i, (run, _, _))| Some((i, offset_in(run, end)?)))
                {
                    Some((i, offset)) => Place::Run(i, offset, end),
                    None => Place::At(ed.doc.cursor_at(end.pos)?),
                },
            )
        };
        let places = (place(self, anchor)?, place(self, head)?);
        let gaps = reached
            .iter()
            .map(|(run, _, _)| self.doc.cursor_at(run.pos))
            .collect::<Result<Vec<_>>>()?;
        let mut stored: Vec<Option<crate::model::Cursor>> = vec![None; reached.len()];
        let untouched = self.doc.change_mark();
        let mut ends = (anchor, head);
        let mut ends_at = untouched;
        for i in (0..reached.len()).rev() {
            let (run, provider, kind) = &reached[i];
            let mut run = run.clone();
            if self.doc.change_mark() != ends_at {
                run.pos = self.doc.position(&gaps[i])?;
                ends = (
                    self.end_at(&places.0, &reached, &gaps, &stored)?,
                    self.end_at(&places.1, &reached, &gaps, &stored)?,
                );
                ends_at = self.doc.change_mark();
            }
            let edit = DrawnEdit::new(*kind, ends.0, ends.1);
            match provider.materialize_in(&mut Materializing::new(&mut self.doc), &run, &edit)? {
                Materialized::Stored(at) => stored[i] = Some(self.doc.cursor_at(at)?),
                Materialized::Drawn => {}
                Materialized::Refused => return Ok(Some(crate::engine::Rejection::DrawnText)),
            }
        }
        if self.doc.change_mark() == untouched {
            return Ok(None);
        }
        self.drawn_stored = true;
        let anchor = self.end_at(&places.0, &reached, &gaps, &stored)?;
        let head = self.end_at(&places.1, &reached, &gaps, &stored)?;
        let marks = self.stored_marks.take();
        self.move_selection(Selection::ends(anchor, head));
        self.stored_marks = marks;
        Ok(None)
    }

    fn end_at(
        &self,
        place: &Place,
        reached: &[(DrawnRun, Rc<dyn DrawnText>, DrawnEditKind)],
        gaps: &[crate::model::Cursor],
        stored: &[Option<crate::model::Cursor>],
    ) -> Result<TextEnd> {
        Ok(match place {
            Place::At(cursor) => TextEnd::at(self.doc.position(cursor)?),
            Place::Run(i, offset, was) => {
                let run = &reached[*i].0;
                match &stored[*i] {
                    Some(first) => {
                        TextEnd::at(self.doc.position(first)? + (*offset).min(run.len()))
                    }
                    None if run.replaces == 0 => {
                        TextEnd::new(self.doc.position(&gaps[*i])?, was.inner)
                    }
                    None => TextEnd::new(
                        self.doc.position(&gaps[*i])? + (was.pos - run.pos),
                        was.inner,
                    ),
                }
            }
        })
    }

    pub(crate) fn reaches_across_drawn(&self, forward: bool) -> bool {
        if !self.hiding.draws() {
            return false;
        }
        let Selection::Text { .. } = self.selection else {
            return false;
        };
        let (anchor, head) = (self.selection.anchor_end(), self.selection.head_end());
        if anchor.pos != head.pos {
            return false;
        }
        let len = self.drawn_around(head.pos, head.pos).len_at(head.pos);
        if anchor != head {
            return len > 0;
        }
        len > 0
            && if forward {
                head.inner < len
            } else {
                head.inner > 0
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BlockType;

    fn three() -> Contents {
        let mut doc = crate::model::testing::fresh();
        doc.insert(1, "ab").unwrap();
        doc.split_block(3, BlockType::Paragraph).unwrap();
        doc.split_block(4, BlockType::Paragraph).unwrap();
        doc.insert(5, "cd").unwrap();
        doc
    }

    fn resolve(doc: &Contents, runs: Vec<DrawnRun>) -> Drawn {
        Drawn::resolve(doc, runs, &Hidden::default())
    }

    struct EveryWordTidied;

    impl DrawnBlocks for EveryWordTidied {
        fn runs(&self, doc: &Contents, block: usize) -> Vec<DrawnRun> {
            let start = doc.cache.block_start(block) + 1;
            let text = doc.block_text(block).unwrap_or_default();
            let mut runs = Vec::new();
            let mut at = start;
            for (i, word) in text.split(' ').enumerate() {
                let letters = word.chars().count();
                let shown = if i % 2 == 0 {
                    word.to_uppercase()
                } else {
                    format!("{word},")
                };
                runs.push(DrawnRun::in_place_of(Range::new(at, at + letters), shown));
                runs.push(DrawnRun::new(at + letters, "·"));
                at += letters + 1;
            }
            runs
        }
    }

    fn runs_walked_by_a_key(words: usize) -> (usize, usize) {
        let mut doc = crate::model::testing::fresh();
        doc.insert(1, &vec!["word"; words].join(" ")).unwrap();
        for i in (1..words).step_by(2) {
            let at = 1 + i * 5;
            doc.set_mark(
                at..at + 4,
                &crate::model::Mark::flag(crate::model::builtin::BOLD),
                true,
            )
            .unwrap();
        }
        let mut ed =
            crate::engine::Editor::with_document(doc, crate::engine::SurfaceConfig::rich_text());
        ed.set_drawn_text("tidied", Rc::new(DrawByBlock::new(EveryWordTidied)));
        let end = ed.document().len();
        ed.set_selection(crate::engine::Selection::caret(end))
            .unwrap();
        ed.execute(crate::engine::Command::InsertText(" w".into()))
            .unwrap();
        let _ = (ed.hidden(), ed.drawn());
        crate::model::spans::RUNS_WALKED.with(|n| n.set(0));
        ed.execute(crate::engine::Command::InsertText("o".into()))
            .unwrap();
        assert!(!ed.drawn().shown().is_empty());
        let _ = ed.hidden();
        let walked = crate::model::spans::RUNS_WALKED.with(|n| n.get());
        (walked, ed.document().block_runs(0).unwrap().len())
    }

    #[test]
    fn a_key_in_a_paragraph_of_shown_words_walks_its_runs_no_more_often_in_a_longer_one() {
        let (short_walked, short_runs) = runs_walked_by_a_key(50);
        let (long_walked, long_runs) = runs_walked_by_a_key(400);
        assert!(
            long_walked * short_runs <= short_walked * long_runs,
            "{short_walked} runs walked in a paragraph of {short_runs}, {long_walked} in one of {long_runs}"
        );
    }

    #[test]
    fn runs_are_kept_only_at_caret_positions_of_a_textblock() {
        let doc = three();
        let drawn = resolve(
            &doc,
            vec![
                DrawnRun::new(0, "marker"),
                DrawnRun::new(1, "start"),
                DrawnRun::new(3, "end of ab"),
                DrawnRun::new(4, "empty"),
                DrawnRun::new(7, "end"),
                DrawnRun::new(8, "past"),
                DrawnRun::new(2, ""),
            ],
        );
        let at: Vec<usize> = drawn.runs().iter().map(|run| run.pos).collect();
        assert_eq!(at, vec![1, 3, 4, 7]);
        assert_eq!(drawn.at(3).map(|run| run.text.as_str()), Some("end of ab"));
    }

    #[test]
    fn the_first_run_at_a_position_wins_and_line_breaks_draw_as_spaces() {
        let doc = three();
        let drawn = resolve(
            &doc,
            vec![
                DrawnRun::new(2, "first\nline"),
                DrawnRun::new(1, "x"),
                DrawnRun::new(2, "second"),
            ],
        );
        assert_eq!(drawn.runs().len(), 2);
        assert_eq!(drawn.at(2).unwrap().text, "first line");
    }

    #[test]
    fn a_run_inside_hidden_text_is_not_drawn() {
        let doc = three();
        let hidden = Hidden::resolve(
            &doc,
            vec![crate::engine::hidden::HiddenRange::omitted(Range::new(
                5, 7,
            ))],
        );
        let drawn = Drawn::resolve(
            &doc,
            vec![DrawnRun::new(6, "x"), DrawnRun::new(2, "y")],
            &hidden,
        );
        let at: Vec<usize> = drawn.runs().iter().map(|run| run.pos).collect();
        assert_eq!(at, vec![2]);
    }

    #[test]
    fn a_run_is_held_whole_or_not_at_all() {
        let doc = three();
        let drawn = resolve(&doc, vec![DrawnRun::new(2, "xyz")]);
        let held = |a: TextEnd, b: TextEnd| drawn.held(a, b).count();
        assert_eq!(held(TextEnd::at(1), TextEnd::at(3)), 1, "around it");
        assert_eq!(
            held(TextEnd::at(2), TextEnd::at(3)),
            1,
            "from its start stop"
        );
        assert_eq!(
            held(TextEnd::new(2, 3), TextEnd::at(3)),
            0,
            "from its end stop"
        );
        assert_eq!(held(TextEnd::at(1), TextEnd::at(2)), 0, "to its start stop");
        assert_eq!(
            held(TextEnd::at(1), TextEnd::new(2, 3)),
            1,
            "to its end stop"
        );
        assert_eq!(held(TextEnd::at(2), TextEnd::new(2, 3)), 1, "stop to stop");
        assert_eq!(held(TextEnd::new(2, 3), TextEnd::at(2)), 1, "either order");
        assert_eq!(held(TextEnd::at(2), TextEnd::at(2)), 0, "a caret");
    }

    #[test]
    fn an_offset_is_clamped_to_its_run_and_snaps_to_the_nearer_edge() {
        let doc = three();
        let drawn = resolve(&doc, vec![DrawnRun::new(2, "abcd")]);
        assert_eq!(drawn.clamp(TextEnd::new(2, 1)), TextEnd::new(2, 1));
        assert_eq!(drawn.clamp(TextEnd::new(2, 9)), TextEnd::new(2, 4));
        assert_eq!(drawn.clamp(TextEnd::new(1, 3)), TextEnd::at(1));
        assert_eq!(drawn.len_at(2), 4);
        assert_eq!(drawn.len_at(1), 0);
        assert_eq!(drawn.nearer_edge(TextEnd::new(2, 2)), TextEnd::at(2));
        assert_eq!(drawn.nearer_edge(TextEnd::new(2, 3)), TextEnd::new(2, 4));
    }

    struct Between;

    impl DrawnText for Between {
        fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
            if doc.text_range(Range::new(1, 3)) == "ab" {
                vec![DrawnRun::new(2, "XYZW")]
            } else {
                Vec::new()
            }
        }

        fn materialize(
            &self,
            doc: &mut Contents,
            run: &DrawnRun,
            _: &DrawnEdit,
        ) -> Result<Materialized> {
            run.store(doc)
        }
    }

    fn editor_between(anchor: TextEnd, head: TextEnd) -> Editor {
        let mut editor = Editor::with_document(
            crate::model::testing::without_history(&mut three()),
            crate::engine::SurfaceConfig::rich_text(),
        );
        editor.set_drawn_text("between", Rc::new(Between));
        editor.selection = Selection::ends(anchor, head);
        editor
    }

    #[test]
    fn an_end_inside_a_run_lands_inside_the_stored_run() {
        let mut editor = editor_between(TextEnd::new(2, 2), TextEnd::new(2, 2));
        let outcome = editor
            .execute(crate::engine::Command::InsertText("!".into()))
            .unwrap();
        assert!(outcome.is_applied(), "{outcome:?}");
        assert_eq!(editor.doc.text_range(Range::new(1, 8)), "aXY!ZWb");
        assert_eq!(editor.selection, Selection::caret(5));

        let mut editor = editor_between(TextEnd::new(2, 1), TextEnd::new(2, 3));
        editor
            .execute(crate::engine::Command::DeleteBackward(
                crate::engine::Granularity::Grapheme,
            ))
            .unwrap();
        assert_eq!(editor.doc.text_range(Range::new(1, 5)), "aXWb");

        let mut editor = editor_between(TextEnd::new(2, 9), TextEnd::new(2, 9));
        editor
            .execute(crate::engine::Command::InsertText("!".into()))
            .unwrap();
        assert_eq!(editor.doc.text_range(Range::new(1, 8)), "aXYZW!b");
    }

    struct Starred;

    impl DrawnText for Starred {
        fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
            if doc.text_range(Range::new(1, 3)) == "ab" && doc.text_range(Range::new(3, 4)) != " " {
                vec![DrawnRun::new(3, " *XY")]
            } else {
                Vec::new()
            }
        }

        fn materialize(
            &self,
            doc: &mut Contents,
            run: &DrawnRun,
            _: &DrawnEdit,
        ) -> Result<Materialized> {
            run.store(doc)
        }
    }

    #[test]
    fn the_keystroke_that_stores_a_run_runs_no_input_rule() {
        let mut editor = Editor::with_document(
            crate::model::testing::without_history(&mut three()),
            crate::engine::SurfaceConfig::rich_text(),
        );
        assert!(editor.config.input_rules);
        editor.set_drawn_text("starred", Rc::new(Starred));
        editor.selection = Selection::caret_at(TextEnd::new(3, 4));
        editor
            .execute(crate::engine::Command::InsertText("*".into()))
            .unwrap();
        assert_eq!(editor.doc.text_range(Range::new(1, 8)), "ab *XY*");
        assert!(editor.doc.marks_at(5).is_empty());
        editor
            .execute(crate::engine::Command::DeleteBackward(
                crate::engine::Granularity::Grapheme,
            ))
            .unwrap();
        editor
            .execute(crate::engine::Command::InsertText("*".into()))
            .unwrap();
        assert_eq!(editor.doc.text_range(Range::new(1, 6)), "ab XY");
        assert!(
            editor
                .doc
                .marks_at(4)
                .contains(&Mark::flag(crate::model::builtin::ITALIC))
        );
    }

    #[test]
    fn an_edit_reaches_the_runs_it_holds_or_stands_at() {
        let doc = three();
        let drawn = resolve(&doc, vec![DrawnRun::new(2, "xyz")]);
        let reached = |kind, from: TextEnd, to: TextEnd| {
            reaches(&DrawnEdit::new(kind, from, to), &drawn.runs()[0])
        };
        use DrawnEditKind::*;
        let (start, end) = (TextEnd::at(2), TextEnd::new(2, 3));
        for kind in [Insert, DeleteBackward, DeleteForward, Cut, Transform] {
            assert!(reached(kind, start, end), "{kind:?} over the run");
            assert!(
                reached(kind, TextEnd::at(1), TextEnd::at(3)),
                "{kind:?} around it"
            );
            assert!(!reached(kind, TextEnd::at(1), start), "{kind:?} up to it");
        }
        assert!(reached(Insert, start, start), "typing at its start stop");
        assert!(reached(Insert, end, end), "and at its end stop");
        assert!(
            reached(Insert, end, TextEnd::at(3)),
            "replacing from its end stop"
        );
        assert!(!reached(DeleteBackward, end, TextEnd::at(3)));
        assert!(reached(DeleteBackward, end, end));
        assert!(!reached(DeleteBackward, start, start));
        assert!(reached(DeleteForward, start, start));
        assert!(!reached(DeleteForward, end, end));
        assert!(!reached(Cut, end, end));
        let edit = DrawnEdit::new(Cut, TextEnd::at(3), TextEnd::at(1));
        assert_eq!(edit.from, TextEnd::at(1), "ordered");
        assert!(edit.covers(Range::new(1, 3)));
        assert!(!edit.covers(Range::new(1, 4)));
        assert!(!DrawnEdit::new(Insert, start, start).covers(Range::new(2, 2)));
    }

    #[test]
    fn a_stored_run_carries_its_marks_and_no_others() {
        let mut doc = three();
        doc.set_mark(
            Range::new(1, 3),
            &Mark::flag(crate::model::builtin::ITALIC),
            true,
        )
        .unwrap();
        let run = DrawnRun::new(2, "XY").with_marks([Mark::flag(crate::model::builtin::BOLD)]);
        assert_eq!(run.store(&mut doc).unwrap(), Materialized::Stored(2));
        assert_eq!(doc.text_range(Range::new(1, 5)), "aXYb");
        assert_eq!(
            doc.marks_at(3),
            BTreeSet::from([Mark::flag(crate::model::builtin::BOLD)])
        );
    }

    #[test]
    fn a_reading_tells_drawn_from_stored_text() {
        let doc = three();
        let drawn = resolve(&doc, vec![DrawnRun::new(2, "XY"), DrawnRun::new(5, "Z")]);
        let reading = drawn.reading(&doc, Range::new(1, 7));
        assert_eq!(reading.text, "aXYb\n\nZcd");
        let drawn_text: Vec<&str> = reading
            .pieces
            .iter()
            .filter(|(_, piece)| matches!(piece, ReadingPiece::Drawn(_)))
            .map(|(bytes, _)| &reading.text[bytes.clone()])
            .collect();
        assert_eq!(drawn_text, vec!["XY", "Z"]);
    }
}
