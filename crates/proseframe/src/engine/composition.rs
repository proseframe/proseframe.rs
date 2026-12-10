//! IME composition: marked text that lives in the document as ordinary
//! text and is tracked as a range so the view can underline it.
//!
//! `begin_composition` opens an undo group (replacing the selection if
//! there is one); every `update_composition` replaces the composed range;
//! `end_composition` closes the group, so the whole composition is one undo
//! transaction, however long it takes -- prosemirror-history's
//! `prevComposition` rule, that the transactions of one composition always
//! group together -- which joins the entry before it by the ordinary rule
//! (`crate::model::undo`); `cancel_composition` rolls the group back,
//! restoring the text and selection from before it. Any other command
//! committed the composition first.

use crate::model::{Cursor, Range, RecordedSelection, Result};

use crate::engine::command::{CommandStep, Outcome};
use crate::engine::config::Rejection;
use crate::engine::editor::{Composition, Editor};
use crate::engine::plugin::Request;
use crate::engine::selection::Selection;

#[derive(Clone, Debug)]
pub(crate) struct KeptSelection {
    record: RecordedSelection,
    cursors: Vec<Cursor>,
}

fn positions_of(record: &mut RecordedSelection) -> Vec<&mut usize> {
    match record {
        RecordedSelection::Text { anchor, head, .. } => vec![anchor, head],
        RecordedSelection::Node { pos, .. } | RecordedSelection::Gap { pos, .. } => vec![pos],
        RecordedSelection::Cells { .. } | RecordedSelection::All => Vec::new(),
    }
}

impl Editor {
    fn keep_selection(&self, selection: &Selection) -> Result<KeptSelection> {
        let mut record = selection.bookmark();
        let cursors = positions_of(&mut record)
            .into_iter()
            .map(|pos| self.doc.cursor_at(*pos))
            .collect::<Result<Vec<_>>>()?;
        Ok(KeptSelection { record, cursors })
    }

    pub(crate) fn restore_composition_selection(&mut self, restore: Option<KeptSelection>) {
        let Some(KeptSelection {
            mut record,
            cursors,
        }) = restore
        else {
            self.restore_recorded_selection();
            return;
        };
        let len = self.doc.len();
        for (pos, cursor) in positions_of(&mut record).into_iter().zip(&cursors) {
            if let Ok(at) = self.doc.position(cursor) {
                *pos = at.min(len);
            }
        }
        let selection = self.selection_from_record(record);
        self.move_selection(selection);
    }

    /// True while a composition is in progress.
    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }

    /// The composed text's range, for the view to underline and the
    /// input method to replace. After a merge it covers the composed
    /// characters only, wherever the merge moved them: text a peer wrote
    /// beside them stays outside it ([`Editor::merge`]).
    pub fn composition_range(&self) -> Option<Range> {
        self.composition.as_ref().map(|c| c.range)
    }

    /// Start composing at the selection (deleting it if non-empty).
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn begin_composition(&mut self) -> Result<Outcome> {
        self.open_composition(false)
    }

    /// Start composing again as part of the undo entry the half-finished
    /// edit [`Editor::commit_may_join`] describes left behind, so a
    /// composition a platform phrases as "clear, then commit" is one
    /// press of Undo and not two.
    ///
    /// Falls back to [`Editor::begin_composition`] when there is no such
    /// session, so a caller that asks wrongly gets the ordinary
    /// behavior rather than someone else's undo entry.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn resume_composition(&mut self) -> Result<Outcome> {
        let join = self.commit_may_join();
        self.open_composition(join)
    }

    /// Whether a commit arriving **now** is the second half of
    /// something the input method has already begun: a composition it
    /// closed by clearing the preedit, or a deletion of the text around
    /// the caret it asked for.
    ///
    /// True only while that edit recorded a change, the entry holding it
    /// is still the newest, and the caret has not moved since. Anything
    /// else — a command, a click, a keystroke — clears it, which is what
    /// "with nothing in between" means.
    pub fn commit_may_join(&self) -> bool {
        !self.is_composing()
            && self.commit_may_join == Some((self.doc.undo_depth(), self.selection.head()))
    }

    /// Say that the edit just made is half of what the user did, and the
    /// input method's next text belongs in its undo entry.
    ///
    /// The deletion an input method asks for before sending a
    /// correction is the case: `crate` cannot see that the two are one
    /// thing, and the caller can. Refuses when the edit recorded no
    /// entry there is nothing to join.
    pub fn let_next_commit_join(&mut self) {
        self.commit_may_join =
            (self.doc.undo_depth() > 0).then(|| (self.doc.undo_depth(), self.selection.head()));
    }

    fn open_composition(&mut self, join: bool) -> Result<Outcome> {
        if self.composition.is_some() {
            return Ok(Outcome::Rejected(Rejection::Composing));
        }
        if !self.access.is_writable() {
            return Ok(Outcome::Rejected(Rejection::ReadOnly));
        }
        let before = self.selection.clone();
        let moved =
            if matches!(self.selection, Selection::Text { .. }) && self.selection.is_collapsed() {
                self.plugin_composition_at()
                    .filter(|at| at.pos >= 1 && at.pos <= self.doc.len())
            } else {
                None
            };
        if let Some(at) = &moved {
            self.selection = Selection::caret(at.pos);
        }
        if let Some(refused) = self.plugin_before_composition() {
            self.selection = before;
            return Ok(Outcome::Rejected(refused));
        }
        if !matches!(self.selection, Selection::Gap { .. })
            && !self.selected_block_node()
            && self.cell_selection().is_none()
            && let Err(crate::model::ModelError::InlineContent { family, id }) =
                self.doc.check_text_edit(self.selected_range(), "x")
        {
            self.selection = before;
            return Ok(Outcome::Rejected(Rejection::InlineContent { family, id }));
        }
        self.before_edit(&Request::Composition);
        self.composition_since = Some(self.doc.change_mark());
        let stored = self.stored_marks.clone();
        let kept = match self.keep_selection(&before) {
            Ok(kept) => kept,
            Err(e) => {
                self.selection = before;
                return Err(e);
            }
        };
        self.commit_may_join = None;
        let resumed = join && self.doc.reopen_undo_group();
        self.composition_undo_start = (!resumed).then(|| self.doc.undo_depth());
        self.composition_restore = (!resumed).then_some(kept);
        if !resumed {
            self.doc.begin_undo_group();
        }
        if let Some(at) = moved.filter(|at| !at.lead.is_empty()) {
            if let Err(e) = self.doc.insert(at.pos, &at.lead) {
                self.composition_undo_start = None;
                self.selection = before;
                return Err(self.doc.roll_back_group(e));
            }
            self.selection = Selection::caret(at.pos + at.lead.chars().count());
        }
        let reached = self.drawn_reached(&[crate::engine::drawn::DrawnEditKind::Insert]);
        if !reached.is_empty() {
            match self.materialize_reached(reached) {
                Ok(None) => {}
                Ok(Some(rejection)) => {
                    self.doc.cancel_undo_group()?;
                    self.composition_undo_start = None;
                    self.selection = before;
                    self.stored_marks = stored;
                    return Ok(self.not_opened(rejection));
                }
                Err(e) => {
                    self.composition_undo_start = None;
                    self.selection = before;
                    self.stored_marks = stored;
                    return Err(self.doc.roll_back_group(e));
                }
            }
        }
        let marks = self.insertion_marks(self.selected_range());
        let range = if matches!(self.selection, Selection::Gap { .. }) {
            match self.open_block_at_gap() {
                Ok(Some(CommandStep::Rejected(_))) | Ok(None) => {
                    self.doc.cancel_undo_group()?;
                    return Ok(self.not_opened(Rejection::GapCursor));
                }
                Ok(_) => Range::new(self.selection.head(), self.selection.head()),
                Err(e) => return Err(self.doc.roll_back_group(e)),
            }
        } else if self.selected_block_node() {
            match self.replace_selected_block_node() {
                Ok(_) => Range::new(self.selection.head(), self.selection.head()),
                Err(e) => return Err(self.doc.roll_back_group(e)),
            }
        } else if let Some(cells) = self.cell_selection().cloned() {
            if let Err(e) = self.clear_selected_cells() {
                return Err(self.doc.roll_back_group(e));
            }
            self.caret_into_cell(&cells.table, &cells.head);
            Range::new(self.selection.head(), self.selection.head())
        } else if self.select_all_from_an_atom() {
            match self.delete_selection_replacing() {
                Ok(_) => Range::new(self.selection.head(), self.selection.head()),
                Err(e) => return Err(self.doc.roll_back_group(e)),
            }
        } else {
            self.selected_range()
        };
        let start = if range.is_empty() {
            range.start
        } else {
            match self.delete_range(range) {
                Ok(caret) => caret,
                Err(e) => return Err(self.doc.roll_back_group(e)),
            }
        };
        self.move_selection(Selection::caret(start));
        let empty = Range::new(start, start);
        match self.new_composition(empty, "", marks) {
            Ok(c) => self.composition = Some(c),
            Err(e) => {
                self.composition = None;
                return Err(self.doc.roll_back_group(e));
            }
        }
        self.sync_doc_selection();
        Ok(self.finish_composition_step(before, true))
    }

    /// Replace the composed text with `text` and put the caret `caret`
    /// code points into it.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn update_composition(&mut self, text: &str, caret: usize) -> Result<Outcome> {
        let Some(c) = &self.composition else {
            return Ok(Outcome::Rejected(Rejection::NotComposing));
        };
        let before = self.selection.clone();
        let range = c.range;
        let marks = c.marks.clone();
        let n = text.chars().count();
        if !(range.is_empty() && text.is_empty())
            && let Err(e) = self.doc.replace(range, text)
        {
            self.composition = None;
            return Err(self.doc.roll_back_group(e));
        }
        let new_range = Range::new(range.start, range.start + n);
        if let Err(e) = self.reconcile_marks(new_range, &marks) {
            self.composition = None;
            return Err(self.doc.roll_back_group(e));
        }
        match self.new_composition(new_range, text, marks) {
            Ok(c) => self.composition = Some(c),
            Err(e) => {
                self.composition = None;
                return Err(self.doc.roll_back_group(e));
            }
        }
        self.move_selection(Selection::caret(range.start + caret.min(n)));
        self.sync_doc_selection();
        Ok(self.finish_composition_step(before, true))
    }

    /// Commit the composition: the text stays, as one undo entry.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn end_composition(&mut self) -> Result<Outcome> {
        let Some(closed) = self.composition.take() else {
            return Ok(Outcome::Rejected(Rejection::NotComposing));
        };
        let before = self.selection.clone();
        let start = self.composition_undo_start.take();
        let restore = self.composition_restore.take();
        let closed_group = match self.close_composition_group(&closed) {
            Ok(closed_group) => closed_group,
            Err(e) => {
                self.commit_may_join = None;
                self.restore_composition_selection(restore);
                self.sync_doc_selection();
                self.plugin_after_composition(Some(Rejection::Canceled));
                return Err(e);
            }
        };
        if let Err(refused) = closed_group {
            self.commit_may_join = None;
            self.restore_composition_selection(restore);
            self.sync_doc_selection();
            self.nested_changes.clear();
            let _ = self.doc.take_changes();
            self.plugin_after_composition(Some(refused.clone()));
            return Ok(Outcome::Rejected(refused));
        }
        let recorded = closed_group.unwrap_or(false);
        self.sync_doc_selection();
        self.commit_may_join = match (closed.range.is_empty(), start) {
            (true, Some(_)) if recorded => Some((self.doc.undo_depth(), self.selection.head())),
            _ => None,
        };
        let step = self.finish_composition_step(before, false);
        self.plugin_after_composition(None);
        Ok(step)
    }

    pub(crate) fn close_composition_group(
        &mut self,
        closed: &Composition,
    ) -> Result<std::result::Result<bool, Rejection>> {
        let ran = self.commit_composed_letters(closed);
        let refused = match ran {
            Ok(None) => return Ok(Ok(self.doc.end_undo_group())),
            Ok(Some(refused)) => refused,
            Err(e) => {
                self.nested_changes.clear();
                return Err(self.doc.roll_back_group(e));
            }
        };
        self.nested_changes.clear();
        self.doc.cancel_undo_group()?;
        Ok(Err(refused))
    }

    /// Abandon the composition: the composed text goes, and the text and
    /// selection from before `begin_composition` come back.
    ///
    /// # Errors
    ///
    /// The engine's or the store's error ([`crate::model::ModelError`]).
    pub fn cancel_composition(&mut self) -> Result<Outcome> {
        if self.composition.take().is_none() {
            return Ok(Outcome::Rejected(Rejection::NotComposing));
        }
        let before = self.selection.clone();
        self.composition_undo_start = None;
        self.commit_may_join = None;
        let restore = self.composition_restore.take();
        self.doc.cancel_undo_group()?;
        self.restore_composition_selection(restore);
        self.sync_doc_selection();
        let step = self.finish_composition_step(before, true);
        self.plugin_after_composition(Some(Rejection::Canceled));
        Ok(step)
    }

    fn not_opened(&mut self, reason: Rejection) -> Outcome {
        self.composition_since = None;
        let outcome = Outcome::Rejected(reason);
        self.finished(&Request::Composition, &outcome);
        outcome
    }

    fn finish_composition_step(&mut self, before: Selection, scroll: bool) -> Outcome {
        let mut changes = std::mem::take(&mut self.nested_changes);
        changes.extend(self.doc.take_changes());
        Outcome::Applied(crate::engine::command::Applied {
            changes,
            selection_changed: self.selection != before,
            scroll_to: scroll.then_some(self.selection.head()),
            clipboard: None,
            instance: None,
            table: None,
            container: None,
            cells_collapsed: false,
            composition_rolled_back: None,
        })
    }
}
