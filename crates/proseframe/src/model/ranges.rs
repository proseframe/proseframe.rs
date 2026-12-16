//! Named ranges: a range saved inside the document under a name, with no
//! look and no marks on the text.
//!
//! An application that wants to find a passage again (a note's words, a
//! correction's words) saves it under a name of its own with
//! [`crate::document::Edit::save_range`] and reads it back with
//! [`crate::document::Read::saved_range`]. The range is kept as two cursors in the
//! side objects ([`crate::model::objects`]), one value per name, so it
//! travels with the document to every replica and survives a reload.
//!
//! Plain edits move it as they move any cursor. Undo, redo, a respelling,
//! a replace typed over a passage and a block move write some characters
//! again as new ones; the change that does so also rewrites every saved
//! range that named the old ones, so a teammate's replica, or this one
//! after a reload, finds the same characters this replica does. Typing
//! writes nothing again, and costs nothing here.
//!
//! A saved range is an ordinary value to the store: two replicas that
//! save or rewrite one range at once are settled as any two writes of one
//! value are. Saving and forgetting a range are edits, undone and redone
//! like any other.

use crate::store::{At, Cursor, Entry, ObjectId, Scalar};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::range::Range;

const PREFIX: &str = "range:";

pub(crate) fn is_saved_range_key(key: &str) -> bool {
    key.starts_with(PREFIX)
}

/// The key the range saved under `name` is stored at, in the side
/// objects' root map: for code that reads a store's own history (an
/// Automerge `get_at`), which the document does not answer.
pub fn saved_range_key(name: &str) -> String {
    format!("{PREFIX}{name}")
}

/// The start and end cursors a saved range's stored value holds, for the
/// same code as [`saved_range_key`]. `None` for anything else.
pub fn saved_range_cursors(value: &str) -> Option<(Cursor, Cursor)> {
    let (start, end) = value.split_once(' ')?;
    Some((start.parse().ok()?, end.parse().ok()?))
}

#[derive(Clone, Debug)]
pub(crate) struct StandsFor {
    value: String,
    start: Cursor,
    end: Cursor,
}

impl StandsFor {
    pub(crate) fn cursors(&self) -> [&Cursor; 2] {
        [&self.start, &self.end]
    }
}

fn value_of(start: &Cursor, end: &Cursor) -> String {
    format!("{start} {end}")
}

pub(crate) fn cursor_ids(value: &str) -> impl Iterator<Item = String> {
    saved_range_cursors(value)
        .into_iter()
        .flat_map(|(start, end)| {
            [start, end].into_iter().filter_map(|cursor| match cursor {
                Cursor::At(id, _) => Some(id.as_str().to_owned()),
                Cursor::Start | Cursor::End => None,
            })
        })
}

impl Document {
    pub_for_internals_item! {
        /// Save `range` inside the document under `name`, replacing what was
        /// saved under it. It puts no mark on the text and changes nothing
        /// drawn. One change, undone and redone as any other; saving the
        /// range a name already holds changes nothing.
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidRange`] for a range outside the document,
        /// [`ModelError::Invariant`] for an empty name, and the store's error.
        fn save_range(&mut self, name: &str, range: impl Into<Range>) -> Result<()> {
            let range = range.into();
            self.check_range(&range)?;
            let (start, end) = (self.cursor_at(range.start)?, self.cursor_at(range.end)?);
            self.save_cursor_range(name, &start, &end)
        }
    }

    pub_for_internals_item! {
        /// Save the range between two cursors under `name`, as
        /// [`Self::save_range`] saves one between two positions. For a range
        /// kept as cursors already: moved from where an application kept it
        /// before, the same cursors on every replica, or a place whose
        /// characters were deleted ([`Self::cursor_at_version`]).
        ///
        /// # Errors
        ///
        /// [`ModelError::Invariant`] for an empty name, the store's error for
        /// a cursor it never issued, and the store's error.
        fn save_cursor_range(&mut self, name: &str, start: &Cursor, end: &Cursor) -> Result<()> {
            if name.is_empty() {
                return Err(ModelError::Invariant("a saved range needs a name".into()));
            }
            self.position(start)?;
            self.position(end)?;
            let value = value_of(start, end);
            let key = saved_range_key(name);
            if self.saved_value(&key).any(|(_, v)| v == value) {
                return Ok(());
            }
            self.record(|d| {
                let root = d.objects_root()?;
                d.p_put(&root, &key, Scalar::Str(value))
            })
        }
    }

    pub_for_internals_item! {
        /// Forget the range saved under `name`. One change, undone and redone
        /// as any other; nothing happens when no range is saved under it.
        ///
        /// # Errors
        ///
        /// The store's error.
        fn forget_range(&mut self, name: &str) -> Result<()> {
            let key = saved_range_key(name);
            let roots: Vec<ObjectId> = self.saved_value(&key).map(|(root, _)| root).collect();
            if roots.is_empty() {
                return Ok(());
            }
            self.record(|d| {
                for root in &roots {
                    d.p_delete_key(root, &key)?;
                }
                Ok(())
            })
        }
    }

    /// The range saved under `name`, where its characters are now. Empty
    /// at their place when every one of them was deleted. `None` when no
    /// range is saved under the name.
    pub fn saved_range(&self, name: &str) -> Option<Range> {
        let key = saved_range_key(name);
        let (_, value) = self.saved_value(&key).next()?;
        self.resolve_saved(&value)
    }

    /// Every saved range, by name, sorted by name.
    pub fn saved_ranges(&self) -> Vec<(String, Range)> {
        let mut out: Vec<(String, Range)> = Vec::new();
        for (_, key, value) in self.saved_values() {
            let name = key[PREFIX.len()..].to_owned();
            if out.iter().any(|(held, _)| *held == name) {
                continue;
            }
            if let Some(range) = self.resolve_saved(&value) {
                out.push((name, range));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn resolve_saved(&self, value: &str) -> Option<Range> {
        let (start, end) = saved_range_cursors(value)?;
        let start = self.stored_position(&start)?;
        let end = self.stored_position(&end)?;
        Some(Range::new(start, end.max(start)))
    }

    fn stored_position(&self, cursor: &Cursor) -> Option<usize> {
        let stored = self.store.position(cursor).ok()?;
        let owed = self.owes_leading_block() && !matches!(cursor, Cursor::Start);
        Some(stored + usize::from(owed))
    }

    fn saved_value<'a>(&'a self, key: &'a str) -> impl Iterator<Item = (ObjectId, String)> + 'a {
        self.object_roots().into_iter().filter_map(move |root| {
            match self.store.get(&root, At::Key(key))? {
                Entry::Scalar(Scalar::Str(value)) => Some((root, value)),
                _ => None,
            }
        })
    }

    fn saved_values(&self) -> impl Iterator<Item = (ObjectId, String, String)> + '_ {
        self.object_roots().into_iter().flat_map(move |root| {
            self.store
                .keys(&root)
                .into_iter()
                .filter(|key| is_saved_range_key(key))
                .filter_map(move |key| match self.store.get(&root, At::Key(&key))? {
                    Entry::Scalar(Scalar::Str(value)) => Some((root.clone(), key, value)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    }

    fn kept(&self, cursor: &Cursor) -> Cursor {
        self.landed(self.cursor_now(cursor))
    }

    pub(crate) fn current_saved_value(&self, value: &str) -> Option<String> {
        let (start, end) = saved_range_cursors(value)?;
        Some(value_of(&self.kept(&start), &self.kept(&end)))
    }

    fn stands_for(&self, key: &str, stored: &str) -> Option<(Cursor, Cursor)> {
        match self.undo.saved_ranges.get(key) {
            Some(was) if was.value == stored => Some((was.start.clone(), was.end.clone())),
            _ => saved_range_cursors(stored),
        }
    }

    pub(crate) fn kept_saved_value(&self, key: &str, stored: &str) -> Option<String> {
        let (start, end) = self.stands_for(key, stored)?;
        Some(value_of(&self.kept(&start), &self.kept(&end)))
    }

    pub(crate) fn put_saved_value(
        &mut self,
        root: &ObjectId,
        key: &str,
        (start, end): (Cursor, Cursor),
    ) -> Result<()> {
        let value = value_of(&self.kept(&start), &self.kept(&end));
        self.p_put(root, key, Scalar::Str(value.clone()))?;
        self.undo
            .saved_ranges
            .insert(key.to_owned(), StandsFor { value, start, end });
        Ok(())
    }

    pub(crate) fn put_restored_saved_value(
        &mut self,
        root: &ObjectId,
        key: &str,
        old: &str,
    ) -> Result<()> {
        match saved_range_cursors(old) {
            Some(cursors) => self.put_saved_value(root, key, cursors),
            None => self.p_put(root, key, Scalar::Str(old.to_owned())),
        }
    }

    pub(crate) fn keep_saved_ranges_current(&mut self) -> Result<()> {
        if !self.undo.wrote_characters_again() {
            return Ok(());
        }
        let steps = self.journal.len();
        let stale: Vec<(ObjectId, String, (Cursor, Cursor))> = self
            .saved_values()
            .filter_map(|(root, key, value)| {
                let cursors = self.stands_for(&key, &value)?;
                let now = value_of(&self.kept(&cursors.0), &self.kept(&cursors.1));
                (now != value).then_some((root, key, cursors))
            })
            .collect();
        for (root, key, cursors) in stale {
            self.put_saved_value(&root, &key, cursors)?;
        }
        self.journal.truncate(steps);
        Ok(())
    }
}
