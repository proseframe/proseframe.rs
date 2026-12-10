//! Stable positions (cursors), anchors and recorded selections.
//!
//! A [`Cursor`] names an element of the text and survives edits;
//! resolving one back to a position is the store's scan of its element
//! identities (~0.2 ms on a 200k-character document), so cursors are for
//! persistence and undo, never for per-frame work.
//!
//! An [`Anchor`] is a place that follows its text: through typing, a
//! teammate's edits, Undo, Redo, a respelling and a block move. The
//! document keeps every anchor it handed out current. Undo, redo, a
//! respelling and a block move write some characters again as new
//! elements; the change that does so moves the live anchors on the old
//! ones to the new ones, one look-up per character written again. Typing
//! writes nothing again and moves no anchor. An anchor's string
//! ([`Anchor`]'s `Display`) is its cursor as it stands now, so it can be
//! stored and read back ([`crate::document::Read::anchor_from_str`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

pub use crate::store::Cursor;
use crate::store::{ElementId, ObjectId, Side, Version};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::place::{Place, PlaceError, TextRange};
use crate::model::range::Range;
use crate::model::tablemap::CellRef;
use crate::model::tables::TableId;

/// A place that follows its text. The document that handed it out keeps
/// it current through every change, so reading where it is now
/// ([`crate::document::Read::place_of`]) needs no call of the
/// application's. When its character is deleted it falls to the next
/// character that survived.
///
/// Clones share one anchor. Dropping the last clone lets the document
/// forget it. Its string (`to_string()`) is its cursor as it stands now:
/// the 0.2 cursor form, read back with
/// [`crate::document::Read::anchor_from_str`].
#[derive(Clone)]
pub struct Anchor {
    owner: u64,
    kept: Arc<Mutex<Kept>>,
}

/// A range that follows its text: two anchors, start first. A range
/// whose every character was deleted reads as empty
/// ([`crate::document::Read::range_of`]).
#[derive(Clone, Debug)]
pub struct AnchorRange {
    /// Where it starts.
    pub start: Anchor,
    /// Where it ends.
    pub end: Anchor,
}

#[derive(Debug)]
struct Kept {
    origin: Cursor,
    cursor: Cursor,
    keys: Vec<String>,
    found: Option<Found>,
}

#[derive(Clone, Debug)]
struct Found {
    place: Place,
    next: Option<Option<ObjectId>>,
    at_start: bool,
}

impl Anchor {
    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Display for Anchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cursor = self.kept().cursor.clone();
        fmt::Display::fmt(&cursor, f)
    }
}

impl fmt::Debug for Anchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Anchor").field(&self.to_string()).finish()
    }
}

static OWNERS: AtomicU64 = AtomicU64::new(1);

const SWEEP_MIN: usize = 64;

pub(crate) struct LiveAnchors {
    owner: u64,
    by_element: RefCell<HashMap<String, Vec<Weak<Mutex<Kept>>>>>,
    held: Cell<usize>,
    sweep_at: Cell<usize>,
    #[cfg(test)]
    pub(crate) looked_up: Cell<usize>,
    #[cfg(test)]
    pub(crate) moved: Cell<usize>,
}

impl Default for LiveAnchors {
    fn default() -> LiveAnchors {
        LiveAnchors {
            owner: OWNERS.fetch_add(1, Ordering::Relaxed),
            by_element: RefCell::default(),
            held: Cell::new(0),
            sweep_at: Cell::new(SWEEP_MIN),
            #[cfg(test)]
            looked_up: Cell::new(0),
            #[cfg(test)]
            moved: Cell::new(0),
        }
    }
}

impl Clone for LiveAnchors {
    fn clone(&self) -> LiveAnchors {
        LiveAnchors::default()
    }
}

impl fmt::Debug for LiveAnchors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveAnchors")
            .field("held", &self.held.get())
            .finish_non_exhaustive()
    }
}

impl LiveAnchors {
    pub(crate) fn is_empty(&self) -> bool {
        self.held.get() == 0
    }

    fn hold(&self, key: String, kept: &Arc<Mutex<Kept>>) {
        self.by_element
            .borrow_mut()
            .entry(key)
            .or_default()
            .push(Arc::downgrade(kept));
        self.held.set(self.held.get() + 1);
        if self.held.get() >= self.sweep_at.get() {
            let mut by_element = self.by_element.borrow_mut();
            by_element.retain(|_, cells| {
                cells.retain(|cell| cell.strong_count() > 0);
                !cells.is_empty()
            });
            let held = by_element.values().map(Vec::len).sum::<usize>();
            self.held.set(held);
            self.sweep_at.set((2 * held).max(SWEEP_MIN));
        }
    }

    fn forget(&self, key: &str, kept: &Arc<Mutex<Kept>>) {
        let mut by_element = self.by_element.borrow_mut();
        let Some(cells) = by_element.get_mut(key) else {
            return;
        };
        let before = cells.len();
        cells.retain(|cell| !std::ptr::eq(cell.as_ptr(), Arc::as_ptr(kept)));
        self.held.set(self.held.get() - (before - cells.len()));
        if cells.is_empty() {
            by_element.remove(key);
        }
    }

    fn keys(&self) -> Vec<String> {
        self.by_element
            .borrow()
            .iter()
            .filter(|(_, cells)| cells.iter().any(|cell| cell.strong_count() > 0))
            .map(|(key, _)| key.clone())
            .collect()
    }

    fn take(&self, key: &str) -> Vec<Arc<Mutex<Kept>>> {
        #[cfg(test)]
        self.looked_up.set(self.looked_up.get() + 1);
        let Some(cells) = self.by_element.borrow_mut().remove(key) else {
            return Vec::new();
        };
        self.held.set(self.held.get() - cells.len());
        cells.iter().filter_map(Weak::upgrade).collect()
    }
}

fn key_of(cursor: &Cursor) -> Option<String> {
    match cursor {
        Cursor::At(id, _) => Some(id.as_str().to_owned()),
        Cursor::Start | Cursor::End => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SelectionBookmark {
    Text {
        anchor: Cursor,
        head: Cursor,
    },
    Node {
        pos: Cursor,
        level: Option<usize>,
    },
    Cells {
        table: TableId,
        anchor: CellRef,
        head: CellRef,
    },
    All,
    Gap {
        pos: Cursor,
        depth: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct KeptSelection {
    pub(crate) bookmark: Option<SelectionBookmark>,
    pub(crate) inner: (usize, usize),
}

/// A `SelectionBookmark` with its cursors resolved to positions: what
/// [`Contents::recorded_selection`](crate::model::Contents::recorded_selection) answers and
/// [`Document:: record_selection`] takes. Only the positions; whether a node is still at a node
/// selection's position, or a cell selection's cells still in their table, is the engine's
/// `resolve`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedSelection {
    /// A text selection from `anchor` to `head`.
    Text {
        /// Where the selection started.
        anchor: usize,
        /// Where it ends, the end that moves.
        head: usize,
        /// The anchor's offset into the text an editor draws at `anchor`
        /// (`crate::engine::drawn`): 0 before it and where none is drawn.
        /// The model keeps it as a plain number beside the anchor's cursor.
        anchor_inner: usize,
        /// The head's offset, as `anchor_inner`.
        head_inner: usize,
    },
    /// A node selection of the node at `pos`: an atom, or with a `level`
    /// the container at that level of the chain of the block whose
    /// marker is `pos`.
    Node {
        /// The position before the node.
        pos: usize,
        /// A container's level, `None` for an atom.
        level: Option<usize>,
    },
    /// A cell selection between two cells of one table.
    Cells {
        /// The table the cells are in.
        table: TableId,
        /// The cell the selection started in.
        anchor: CellRef,
        /// The cell it ends in.
        head: CellRef,
    },
    /// Everything.
    All,
    /// A gap cursor at the block boundary `pos`, at tree depth `depth`.
    Gap {
        /// The block boundary.
        pos: usize,
        /// The tree depth of the gap at that boundary.
        depth: usize,
    },
}

impl Document {
    /// A stable cursor for `pos` (`len()` gives the end cursor).
    ///
    /// # Errors
    ///
    /// [`ModelError::InvalidPosition`] for a position past the end.
    pub fn cursor_at(&self, pos: usize) -> Result<Cursor> {
        if pos > self.len() {
            return Err(ModelError::InvalidPosition(pos));
        }
        if !self.owes_leading_block() {
            return Ok(self.store.cursor_at(pos, Side::After)?);
        }
        match pos.checked_sub(1) {
            Some(stored) => Ok(self.store.cursor_at(stored, Side::After)?),
            None => Ok(Cursor::Start),
        }
    }

    /// A cursor for `pos` as the document stood at `version` (the length
    /// then gives the end cursor). A position past it is rejected, as
    /// [`Self::cursor_at`] rejects one past the current length. Requires
    /// the `history` capability ([`Self::capabilities`]): without it, and
    /// for a version the store does not keep, [`ModelError::Unsupported`].
    ///
    /// # Errors
    ///
    /// [`ModelError::InvalidPosition`] for a position past the length then, and
    /// [`ModelError::Unsupported`] as above.
    pub fn cursor_at_version(&self, pos: usize, version: &Version) -> Result<Cursor> {
        self.check_history()?;
        Ok(self.store.cursor_at_version(pos, Side::After, version)?)
    }

    /// The current position of a cursor. A cursor on a deleted element
    /// resolves to its next surviving neighbor. A cursor on a character
    /// that undo or redo put back, a respelling rewrote, a replace typed
    /// over first or a block move carried resolves to the character that
    /// stands for it now. An `After` cursor on
    /// a later character a replace typed over resolves to the character
    /// after the new text, on every store (`Self::replace`).
    ///
    /// # Errors
    ///
    /// The store's error for a cursor it never issued.
    pub fn position(&self, cursor: &Cursor) -> Result<usize> {
        let cursor = self.landed(self.cursor_now(cursor));
        let stored = self.store.position(&cursor)?;
        let owed = self.owes_leading_block() && !matches!(cursor, Cursor::Start);
        Ok(stored + usize::from(owed))
    }

    /// The cursor that stands for `cursor` now: the same cursor, unless
    /// its character was written again as a new one (undo or redo put it
    /// back, a respelling replaced it, a replace typed over it as the
    /// first character of its range, a block move carried it), and then
    /// a cursor on the new character, with the same [`Side`].
    ///
    /// [`Self::position`] already follows these, but only while this
    /// document is open. An [`Anchor`] is kept current by the document
    /// and needs no refreshing.
    #[cfg(feature = "internals")]
    pub fn current_cursor(&self, cursor: &Cursor) -> Cursor {
        self.cursor_now(cursor)
    }

    pub(crate) fn cursor_now(&self, cursor: &Cursor) -> Cursor {
        match cursor {
            Cursor::At(id, side) => Cursor::At(self.aliased(id), *side),
            Cursor::Start | Cursor::End => cursor.clone(),
        }
    }

    pub(crate) fn anchor_at_place(&self, place: &Place) -> std::result::Result<Anchor, PlaceError> {
        let index = self.place_index(place)?;
        let pos = self.place_position(place)?;
        let cursor = self.cursor_at(pos).map_err(|_| PlaceError::Gone {
            block: place.block().clone(),
        })?;
        let found = self.found_at(index, place.offset());
        Ok(self.hold_anchor(&cursor, Some(found)))
    }

    pub(crate) fn anchor_range_at(
        &self,
        range: &TextRange,
    ) -> std::result::Result<AnchorRange, PlaceError> {
        self.range_positions(range)?;
        Ok(AnchorRange {
            start: self.anchor_at_place(range.start())?,
            end: self.anchor_at_place(range.end())?,
        })
    }

    pub(crate) fn anchor_from_saved(&self, saved: &str) -> std::result::Result<Anchor, PlaceError> {
        let cursor: Cursor = saved.parse().map_err(|_| PlaceError::NotHere)?;
        self.position(&cursor).map_err(|_| PlaceError::NotHere)?;
        Ok(self.hold_anchor(&self.cursor_now(&cursor), None))
    }

    pub(crate) fn cursor_of_anchor(
        &self,
        anchor: &Anchor,
    ) -> std::result::Result<Cursor, PlaceError> {
        if anchor.owner != self.undo.anchors.owner {
            return Err(PlaceError::NotHere);
        }
        Ok(anchor.kept().cursor.clone())
    }

    pub(crate) fn place_of_anchor(
        &self,
        anchor: &Anchor,
    ) -> std::result::Result<Place, PlaceError> {
        if anchor.owner != self.undo.anchors.owner {
            return Err(PlaceError::NotHere);
        }
        let mut kept = anchor.kept();
        if let Some(found) = &kept.found
            && let Some(index) = self.still_found(found)
        {
            let place = self.place_in(index, found.place.offset());
            kept.found = Some(Found {
                place: place.clone(),
                next: found.next.clone(),
                at_start: found.at_start,
            });
            return Ok(place);
        }
        let pos = self
            .position(&kept.origin)
            .map_err(|_| PlaceError::NotHere)?;
        let place = self.place_at_position(pos);
        kept.found = match &kept.cursor {
            Cursor::At(..) => self.place_index(&place).ok().map(|index| Found {
                at_start: pos == 0,
                ..self.found_at(index, place.offset())
            }),
            Cursor::Start | Cursor::End => None,
        };
        Ok(place)
    }

    pub(crate) fn range_of_anchors(
        &self,
        anchors: &AnchorRange,
    ) -> std::result::Result<TextRange, PlaceError> {
        let start = self.place_position(&self.place_of_anchor(&anchors.start)?)?;
        let end = self.place_position(&self.place_of_anchor(&anchors.end)?)?;
        Ok(self.range_at_positions(Range::new(start, end.max(start))))
    }

    fn found_at(&self, index: usize, offset: usize) -> Found {
        let (_, len) = self.cache.block_parts(index);
        Found {
            place: self.place_in(index, offset),
            next: (offset == len).then(|| self.cache.block_id(index + 1).cloned()),
            at_start: false,
        }
    }

    fn still_found(&self, found: &Found) -> Option<usize> {
        let index = self.place_index(&found.place).ok()?;
        if found.at_start && index != 0 {
            return None;
        }
        match &found.next {
            Some(next) if self.cache.block_id(index + 1) != next.as_ref() => None,
            _ => Some(index),
        }
    }

    fn hold_anchor(&self, origin: &Cursor, found: Option<Found>) -> Anchor {
        let (cursor, keys) = self.followed_by(origin);
        let found = found.filter(|_| matches!(cursor, Cursor::At(..)));
        let kept = Arc::new(Mutex::new(Kept {
            origin: origin.clone(),
            cursor,
            keys: keys.clone(),
            found,
        }));
        for key in keys {
            self.undo.anchors.hold(key, &kept);
        }
        Anchor {
            owner: self.undo.anchors.owner,
            kept,
        }
    }

    pub(crate) fn ids_live_anchors_follow(&self) -> Vec<String> {
        self.undo.anchors.keys()
    }

    fn followed_by(&self, origin: &Cursor) -> (Cursor, Vec<String>) {
        let mut keys: Vec<String> = Vec::new();
        let mut keep = |cursor: &Cursor| {
            if let Some(key) = key_of(cursor)
                && !keys.contains(&key)
            {
                keys.push(key);
            }
        };
        keep(origin);
        let mut cursor = self.cursor_now(origin);
        keep(&cursor);
        for _ in 0..=self.landings_len() {
            let Some(next) = self.landing(&cursor) else {
                break;
            };
            keep(&next);
            cursor = self.cursor_now(&next);
            keep(&cursor);
        }
        (cursor, keys)
    }

    pub(crate) fn move_anchors_on<'k>(&self, written_again: impl IntoIterator<Item = &'k str>) {
        let anchors = &self.undo.anchors;
        if anchors.is_empty() {
            return;
        }
        for key in written_again {
            for cell in anchors.take(key) {
                let mut kept = cell.lock().unwrap_or_else(PoisonError::into_inner);
                kept.origin = self.cursor_now(&kept.origin);
                let (cursor, keys) = self.followed_by(&kept.origin);
                kept.cursor = cursor;
                kept.found = None;
                #[cfg(test)]
                anchors.moved.set(anchors.moved.get() + 1);
                for old in &kept.keys {
                    if old != key && !keys.contains(old) {
                        anchors.forget(old, &cell);
                    }
                }
                for now in &keys {
                    if now == key || !kept.keys.contains(now) {
                        anchors.hold(now.clone(), &cell);
                    }
                }
                kept.keys = keys;
            }
        }
    }

    /// The position of a cursor as the document stood at `version`: on
    /// the newest character that stood for it and was in the text then,
    /// else wherever the cursor itself resolved then (past the new text,
    /// for a later character a replace typed over, as [`Self::position`]).
    /// Requires the `history` capability ([`Self::capabilities`]): without
    /// it, and for a version the store does not keep,
    /// [`ModelError::Unsupported`].
    ///
    /// # Errors
    ///
    /// [`ModelError::Unsupported`] as above, and the store's error for a cursor it never issued.
    pub fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        self.check_history()?;
        let mut cursor = cursor.clone();
        for _ in 0..=self.landings_len() {
            let Cursor::At(id, side) = &cursor else {
                break;
            };
            let mut chain = vec![id.as_str().to_owned()];
            chain.extend(self.alias_chain(id.as_str()));
            for stand_in in chain.iter().rev() {
                let stand_in = ElementId::from(stand_in.clone());
                let at = Cursor::At(stand_in.clone(), *side);
                let Ok(pos) = self.store.position_at_version(&at, version) else {
                    continue;
                };
                let present = matches!(
                    self.store.cursor_at_version(pos, *side, version),
                    Ok(Cursor::At(there, _)) if there == stand_in
                );
                if present {
                    return Ok(pos);
                }
            }
            match self.landing(&self.cursor_now(&cursor)) {
                Some(next) => cursor = next,
                None => break,
            }
        }
        Ok(self.store.position_at_version(&cursor, version)?)
    }

    fn check_history(&self) -> Result<()> {
        if self.store.capabilities().history {
            Ok(())
        } else {
            Err(ModelError::Unsupported(
                "reading at a version; this document's store has no history capability",
            ))
        }
    }

    pub_for_internals_item! {
        /// Record a **text** selection so undo entries can restore it: an
        /// edit captures the selection recorded before it, which undo
        /// restores; redo restores the selection recorded when undo ran. Keep
        /// it current on every selection change. [`Self::record_selection`]
        /// takes the other kinds.
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidPosition`] or [`ModelError::InvalidRange`] for a range outside the
        /// document.
        fn set_selection(&mut self, range: impl Into<Range>) -> Result<()> {
            let range = range.into();
            self.record_selection(RecordedSelection::Text {
                anchor: range.start,
                head: range.end,
                anchor_inner: 0,
                head_inner: 0,
            })
        }
    }

    pub_for_internals_item! {
        /// Record the selection, whatever its kind, as a
        /// `SelectionBookmark`: positions become cursors, so the record
        /// survives edits, merges and undo, and comes back out through
        /// [`Self::recorded_selection`].
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidPosition`] for a position past the end, and the store's error.
        fn record_selection(&mut self, selection: RecordedSelection) -> Result<()> {
            let inner = match selection {
                RecordedSelection::Text {
                    anchor_inner,
                    head_inner,
                    ..
                } => (anchor_inner, head_inner),
                _ => (0, 0),
            };
            let bookmark = match selection {
                RecordedSelection::Text { anchor, head, .. } => SelectionBookmark::Text {
                    anchor: self.cursor_at(anchor)?,
                    head: self.cursor_at(head)?,
                },
                RecordedSelection::Node { pos, level } => SelectionBookmark::Node {
                    pos: self.cursor_at(pos)?,
                    level,
                },
                RecordedSelection::Cells {
                    table,
                    anchor,
                    head,
                } => SelectionBookmark::Cells {
                    table,
                    anchor,
                    head,
                },
                RecordedSelection::All => SelectionBookmark::All,
                RecordedSelection::Gap { pos, depth } => SelectionBookmark::Gap {
                    pos: self.cursor_at(pos)?,
                    depth,
                },
            };
            self.selection = KeptSelection {
                bookmark: Some(bookmark),
                inner,
            };
            Ok(())
        }
    }

    /// The recorded selection's main range, resolved against the current
    /// document: a text selection's anchor to head (in that order), a
    /// node selection's one position (a container's whole run), the whole
    /// legal range for a
    /// selection of everything, a gap cursor's one boundary position
    /// (empty); `None` for a cell selection, which is not a range. An end that sat on an element which undo or redo has
    /// since re-created follows it to the re-created element.
    pub fn selection(&self) -> Option<Range> {
        Some(match self.recorded_selection()? {
            RecordedSelection::Text { anchor, head, .. } => Range::new(anchor, head),
            RecordedSelection::Node { pos, level: None } => self
                .inline_token_at(pos)
                .filter(|token| token.paired && token.role == crate::model::TokenRole::Open)
                .and_then(|token| self.inline(&token.id))
                .map_or(Range::new(pos, pos + 1), |node| node.range()),
            RecordedSelection::Node {
                pos,
                level: Some(level),
            } => self
                .container_at(pos, level)
                .map_or(Range::new(pos, pos + 1), |c| c.range),
            RecordedSelection::All => Range::new(1, self.len()),
            RecordedSelection::Gap { pos, .. } => Range::new(pos, pos),
            RecordedSelection::Cells { .. } => return None,
        })
    }

    /// The recorded selection with its cursors resolved against the
    /// current document (the bookmark's `resolve`, less the part that
    /// needs the schema: whether the node at a node selection's position
    /// is still one, which the engine settles). `None` when nothing was
    /// recorded or a cursor no longer resolves.
    pub fn recorded_selection(&self) -> Option<RecordedSelection> {
        Some(match self.selection.bookmark.as_ref()? {
            SelectionBookmark::Text { anchor, head } => RecordedSelection::Text {
                anchor: self.position(anchor).ok()?,
                head: self.position(head).ok()?,
                anchor_inner: self.selection.inner.0,
                head_inner: self.selection.inner.1,
            },
            SelectionBookmark::Node { pos, level } => RecordedSelection::Node {
                pos: self.position(pos).ok()?,
                level: *level,
            },
            SelectionBookmark::Cells {
                table,
                anchor,
                head,
            } => RecordedSelection::Cells {
                table: table.clone(),
                anchor: anchor.clone(),
                head: head.clone(),
            },
            SelectionBookmark::All => RecordedSelection::All,
            SelectionBookmark::Gap { pos, depth } => RecordedSelection::Gap {
                pos: self.position(pos).ok()?,
                depth: *depth,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_is_refused_past_the_end_at_any_version() {
        if !crate::model::testing::skip_unless_history() {
            return;
        }
        let mut d = crate::model::testing::fresh();
        d.insert(1, "one").unwrap();
        let version = d.version();
        let len = d.len();
        d.insert(len, " and two").unwrap();

        assert!(d.cursor_at_version(len, &version).is_ok());
        assert!(matches!(
            d.cursor_at_version(len + 1, &version),
            Err(ModelError::InvalidPosition(p)) if p == len + 1
        ));
        assert!(d.cursor_at(d.len()).is_ok());
        assert!(matches!(
            d.cursor_at(d.len() + 1),
            Err(ModelError::InvalidPosition(_))
        ));
    }
}
