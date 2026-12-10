//! One answer per block, kept until a change names the block: what a
//! provider the engine asks during layout (a [`crate::engine::hidden::HiddenText`],
//! a [`crate::engine::drawn::DrawnText`]) keeps so a keystroke costs it one
//! paragraph, however long the document is.
//!
//! A provider is handed the document as it stands, from inside the
//! engine's own call, where the handle's change feed cannot be read. A
//! [`BlockCache`] reads the document's own record of what changed
//! instead: [`BlockCache::update`] asks again only about the blocks a
//! change since the last update named (an edit, a merge from another
//! replica, an Undo), the blocks the provider says such a change reaches,
//! and the blocks it was told to [`forget`](BlockCache::forget). The
//! provider keeps the cache beside its own state and does whatever it does
//! with the whole document over [`BlockCache::iter`].
//!
//! An answer should hold offsets into its block, not document positions:
//! a block keeps its answer while the text before it moves.
//!
//! ```
//! use std::cell::RefCell;
//! use proseframe::engine::block_cache::BlockCache;
//! use proseframe::engine::hidden::{HiddenRange, HiddenText};
//! use proseframe::model::{Contents, Range};
//!
//! /// Every block that starts with "//", hidden whole.
//! #[derive(Default)]
//! struct Remarks(RefCell<BlockCache<bool>>);
//!
//! impl HiddenText for Remarks {
//!     fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
//!         let mut cache = self.0.borrow_mut();
//!         cache.update(doc, |doc, block| {
//!             doc.block_text(block).is_some_and(|text| text.starts_with("//"))
//!         });
//!         cache
//!             .iter()
//!             .filter(|(_, remark)| **remark)
//!             .filter_map(|(block, _)| doc.block(block))
//!             .map(|block| HiddenRange::folded(block.range))
//!             .collect()
//!     }
//! }
//! ```

use crate::model::{ChangeMark, Contents};

const STATES_KEPT: usize = 2;

/// One answer per block of a document, each asked again only when a
/// change names its block ([module docs](self)).
///
/// It keeps the answers for the last two document states it was brought
/// up to, so a provider asked in turn about a document and a scratch copy
/// of it (as [`crate::Document::can`] makes) reads neither again
/// whole. [`Self::keeping`] keeps more.
pub struct BlockCache<T> {
    states: Vec<State<T>>,
    kept: usize,
    objects: Vec<String>,
    in_view_first: bool,
}

struct State<T> {
    mark: ChangeMark,
    blocks: Vec<Slot<T>>,
    command: Option<u64>,
}

enum Slot<T> {
    Answer(T),
    DuringCommand(T),
    Stale(T),
    Changed,
    Forgotten,
}

impl<T> Slot<T> {
    fn answer(&self) -> Option<&T> {
        match self {
            Slot::Answer(answer) | Slot::DuringCommand(answer) | Slot::Stale(answer) => {
                Some(answer)
            }
            Slot::Changed | Slot::Forgotten => None,
        }
    }

    fn make_stale(&mut self) {
        *self = match std::mem::replace(self, Slot::Changed) {
            Slot::Answer(answer) | Slot::DuringCommand(answer) | Slot::Stale(answer) => {
                Slot::Stale(answer)
            }
            other => other,
        };
    }
}

impl<T> State<T> {
    fn follow_command(&mut self, doc: &Contents) {
        let Some(command) = self.command else {
            return;
        };
        let written_beside = doc.written_beside_text_in(command, self.mark);
        let running = doc.running_command() == Some(command);
        for slot in &mut self.blocks {
            if !matches!(slot, Slot::DuringCommand(_)) {
                continue;
            }
            *slot = match std::mem::replace(slot, Slot::Changed) {
                Slot::DuringCommand(_) if written_beside => Slot::Changed,
                Slot::DuringCommand(answer) if !running => Slot::Answer(answer),
                kept => kept,
            };
        }
        if !running {
            self.command = None;
        }
    }
}

impl<T> Default for BlockCache<T> {
    fn default() -> BlockCache<T> {
        BlockCache::new()
    }
}

impl<T> std::fmt::Debug for BlockCache<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockCache")
            .field(
                "blocks",
                &self.states.first().map_or(0, |state| state.blocks.len()),
            )
            .field("objects", &self.objects)
            .field("in_view_first", &self.in_view_first)
            .finish_non_exhaustive()
    }
}

impl<T> BlockCache<T> {
    /// A cache with no answers: the first update asks about every block.
    pub fn new() -> BlockCache<T> {
        BlockCache {
            states: Vec::new(),
            kept: STATES_KEPT,
            objects: Vec::new(),
            in_view_first: false,
        }
    }

    /// The same cache, keeping the answers for the last `states` document
    /// states it was brought up to (at least one), not two: for a cache
    /// shared by more documents than a document and its scratch copy, as
    /// one kept per thread and asked about every open document is. Each
    /// state kept holds an answer per block.
    #[must_use]
    pub fn keeping(mut self, states: usize) -> BlockCache<T> {
        self.kept = states.max(1);
        self
    }

    /// The same cache, asking the blocks a view is about to draw first
    /// when a change asks every block again because it wrote a side object
    /// the cache [reads](Self::reading_objects). The layout asks for its
    /// answer with the blocks it lays out next; an update then asks those
    /// and keeps each other block's last answer, which [`Self::get`] and
    /// [`Self::iter`] go on giving, until a later update asks it. The
    /// layout asks the rest in the frames after, a few blocks a frame, and
    /// asks a block before it lays it out. Every update asked outside a
    /// layout (the editor's own reading, a search, a copy) asks every block
    /// still to be asked, as without this.
    ///
    /// A change that names a block, or a block [forgotten](Self::forget),
    /// is asked at the next update as before, wherever it is. For a cache
    /// whose answers a provider gives the layout; not for one whose
    /// [`Self::update`] answer is read as what changed, since an update
    /// asked from a layout answers only the blocks it asked.
    #[must_use]
    pub fn in_view_first(mut self) -> BlockCache<T> {
        self.in_view_first = true;
        self
    }

    /// The same cache, also asking about every block again when a change
    /// writes one of the side objects `names` ([`crate::model::objects`]),
    /// or when the change's side objects are not known
    /// ([`crate::model::Touched::Unknown`]). For a provider whose answers
    /// read a side object, as a setting that changes every block's answer
    /// does: no change to the text names a block for it. Text typed into or
    /// deleted from an annotation writes no side object, so it asks only
    /// the blocks it names.
    #[must_use]
    pub fn reading_objects<S: Into<String>>(
        mut self,
        names: impl IntoIterator<Item = S>,
    ) -> BlockCache<T> {
        self.objects.extend(names.into_iter().map(Into::into));
        self
    }

    /// Bring the answers up to `doc`: `read` is asked about each block a
    /// change since the last update named, each block
    /// [`forget`](Self::forget) named, and every block the first time, when
    /// the change cannot be followed, or when it wrote a side object the
    /// cache [reads](Self::reading_objects). Answers the blocks asked, in
    /// `doc`'s numbering, ascending.
    ///
    /// A change names exactly the blocks it wrote in: a merge that brings
    /// in writes to two blocks far apart names those two, not the blocks
    /// between them.
    ///
    /// An answer asked while a command runs (the plugins'
    /// [`after_edit`](crate::document::Plugin::after_edit) included) was
    /// given before the command finished. When the same command writes
    /// beside the text after it (a side object, an instance's mark), which
    /// names no block, the block is asked again at the next update.
    /// Otherwise the answer stands, and the block is asked once.
    pub fn update(
        &mut self,
        doc: &Contents,
        read: impl FnMut(&Contents, usize) -> T,
    ) -> Vec<usize> {
        self.update_reaching(doc, |_, block| block..block + 1, read)
    }

    /// As [`Self::update`], and each block that a changed block's change
    /// reaches (`reach(doc, block)`, in `doc`'s numbering) is asked too: a
    /// provider whose answer for one block reads its neighbours says which.
    /// `reach` is asked only about blocks a change named: a block
    /// [forgotten](Self::forget) is asked again alone.
    pub fn update_reaching(
        &mut self,
        doc: &Contents,
        reach: impl Fn(&Contents, usize) -> std::ops::Range<usize>,
        mut read: impl FnMut(&Contents, usize) -> T,
    ) -> Vec<usize> {
        let found = self
            .states
            .iter()
            .position(|state| doc.changes_since(state.mark).is_some());
        let mut state = match found {
            Some(i) => {
                let mut state = self.states.remove(i);
                state.follow_command(doc);
                let records = doc.changes_since(state.mark).unwrap_or_default();
                let named = doc.touches_since(state.mark).unwrap_or_default();
                if !records.iter().any(|change| self.reads_objects_of(change)) {
                    follow_changes(&mut state.blocks, records, named);
                } else if self.in_view_first {
                    follow_changes(&mut state.blocks, records, named);
                    state.blocks.iter_mut().for_each(Slot::make_stale);
                } else {
                    state.blocks.clear();
                }
                state
            }
            None => State {
                mark: doc.change_mark(),
                blocks: Vec::new(),
                command: None,
            },
        };
        let count = doc.block_count();
        if state.blocks.len() != count {
            state.blocks = (0..count).map(|_| Slot::Changed).collect();
        }
        state.mark = doc.change_mark();
        let changed: Vec<usize> = (0..count)
            .filter(|&b| matches!(state.blocks[b], Slot::Changed))
            .collect();
        let mut asked: Vec<usize> = (0..count)
            .filter(|&b| match &state.blocks[b] {
                Slot::Stale(_) => doc.wanted_first(b),
                slot => slot.answer().is_none(),
            })
            .collect();
        let later: Vec<usize> = (0..count)
            .filter(|&b| matches!(state.blocks[b], Slot::Stale(_)) && !doc.wanted_first(b))
            .collect();
        doc.leave_for_later(later);
        if asked.len() < count {
            for &block in &changed {
                let reached = reach(doc, block);
                asked.extend(reached.start.min(count)..reached.end.min(count));
            }
            asked.sort_unstable();
            asked.dedup();
        }
        let command = doc.running_command();
        for &block in &asked {
            let answer = read(doc, block);
            state.blocks[block] = match command {
                Some(_) => Slot::DuringCommand(answer),
                None => Slot::Answer(answer),
            };
        }
        if command.is_some() && !asked.is_empty() {
            state.command = command;
        }
        self.states.insert(0, state);
        self.states.truncate(self.kept);
        asked
    }

    fn reads_objects_of(&self, change: &crate::model::Change) -> bool {
        self.objects
            .iter()
            .any(|name| change.objects.includes(name.as_str()))
    }

    /// The answer for block `block` as the last update left it.
    pub fn get(&self, block: usize) -> Option<&T> {
        self.states.first()?.blocks.get(block)?.answer()
    }

    /// Every block's answer as the last update left it, in block order.
    pub fn iter(&self) -> impl Iterator<Item = (usize, &T)> {
        self.states
            .first()
            .into_iter()
            .flat_map(|state| state.blocks.iter().enumerate())
            .filter_map(|(block, answer)| Some((block, answer.answer()?)))
    }

    /// Ask about `blocks` again at the next update, and only them: a
    /// forget is not a change, so no other block's answer is asked for it.
    /// They are numbered as the document stood at the last update.
    pub fn forget(&mut self, blocks: std::ops::Range<usize>) {
        self.states.truncate(1);
        if let Some(state) = self.states.first_mut() {
            let end = blocks.end.min(state.blocks.len());
            let start = blocks.start.min(end);
            for slot in &mut state.blocks[start..end] {
                if slot.answer().is_some() {
                    *slot = Slot::Forgotten;
                }
            }
        }
    }

    /// Ask about every block again at the next update.
    pub fn forget_all(&mut self) {
        self.states.clear();
    }
}

/// One block's number in a document, followed through the document's own
/// record of changes from inside the engine's call: for a provider that
/// keeps something about one block, as the paragraph a person is typing
/// in, while blocks come and go around it.
#[derive(Clone, Copy, Debug)]
pub struct FollowedBlock {
    mark: ChangeMark,
    count: usize,
    block: usize,
}

impl FollowedBlock {
    /// Block `block` of `doc` as it stands.
    pub fn new(doc: &Contents, block: usize) -> FollowedBlock {
        FollowedBlock {
            mark: doc.change_mark(),
            count: doc.block_count(),
            block,
        }
    }

    /// The block's number in `doc` after every change since the last call:
    /// blocks added or removed before it move it. When a change replaced
    /// blocks around it (a split, a join), it is the first block the change
    /// left in their place, or the block before them when it left none, so
    /// it is past the end only of a document left with no block.
    ///
    /// `None` when the changes since can no longer be told: `doc` is
    /// another document (a scratch copy the engine asks a provider about),
    /// or the records since are gone. Nothing moves then: the next call
    /// follows on from where this one started.
    pub fn follow(&mut self, doc: &Contents) -> Option<usize> {
        let changes = doc.changes_since(self.mark)?;
        let mut at = self.block;
        let mut old = self.count;
        for change in changes {
            let new = change.block_count;
            if change.structure_changed {
                let start = change.blocks.start.min(old).min(new);
                let end = change.blocks.end.clamp(start, new);
                let old_end = old.saturating_sub(new - end).max(start);
                at = if at < start {
                    at
                } else if at >= old_end {
                    at - old_end + end
                } else if end > start {
                    start
                } else {
                    start.saturating_sub(1)
                };
            }
            old = new;
        }
        self.mark = doc.change_mark();
        self.count = doc.block_count();
        self.block = at;
        Some(at)
    }
}

fn follow_changes<T>(
    slots: &mut Vec<Slot<T>>,
    records: &[crate::model::Change],
    named: &[crate::model::changes::Touches],
) {
    for (i, change) in records.iter().enumerate() {
        let old = slots.len();
        if change.structure_changed {
            let new = change.block_count;
            let start = change.blocks.start.min(old).min(new);
            let end = change.blocks.end.clamp(start, new);
            let old_end = old.saturating_sub(new - end).max(start);
            slots.splice(start..old_end, (start..end).map(|_| Slot::Changed));
        } else if let Some(blocks) = named.get(i).and_then(|touches| touches.blocks.as_ref()) {
            for &block in blocks {
                if let Some(slot) = slots.get_mut(block) {
                    *slot = Slot::Changed;
                }
            }
        } else {
            let end = change.blocks.end.min(old);
            let start = change.blocks.start.min(end);
            slots[start..end]
                .iter_mut()
                .for_each(|slot| *slot = Slot::Changed);
        }
    }
}
