use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::{Rc, Weak};

use crate::model::changes::Touches;
use crate::model::{BlockId, ChangeMark, InstanceId};

/// What a document tells each observer after an operation that changed
/// something ([`crate::Document::observe`]). Each observer reads the
/// document's record of changes at its own place, so no reader takes
/// another's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Notice {
    /// The content changed: the text, a block, a mark or a side object.
    /// `what` names the blocks each operation changed, by id, however it
    /// was made: what an observer that follows changes block by block
    /// reads, a bench that counts the blocks an edit changed among them.
    /// A reader that looks when it likes rather than at each operation
    /// gets the same from [`crate::Document::watch`] and
    /// [`crate::Document::changed`].
    Content {
        /// The document's generation after the operation.
        generation: u64,
        /// What changed since this observer's last notice.
        what: What,
    },
    /// Only the selection or the composition moved.
    Selection {
        /// The document's generation after the operation.
        generation: u64,
    },
    /// The content changed, but the record of what changed since this
    /// observer's last notice is gone: read the document again.
    Reset {
        /// The document's generation after the operation.
        generation: u64,
    },
    /// A plugin's state changed ([`crate::Document::plugin_mut`]): the
    /// content did not, but what is drawn from the plugin may.
    Plugin {
        /// The document's generation after the operation.
        generation: u64,
    },
}

impl Notice {
    /// The document's generation after the operation: it counts every
    /// notice the document published, selection-only ones included, so a
    /// view that already shows a generation can skip it.
    pub fn generation(&self) -> u64 {
        match self {
            Notice::Content { generation, .. }
            | Notice::Selection { generation }
            | Notice::Reset { generation }
            | Notice::Plugin { generation } => *generation,
        }
    }

    /// True when the content changed (a [`Notice::Content`] or a
    /// [`Notice::Reset`]).
    pub fn changed_content(&self) -> bool {
        matches!(self, Notice::Content { .. } | Notice::Reset { .. })
    }
}

pub(crate) type Observer = Rc<RefCell<dyn FnMut(&Notice)>>;

struct Entry {
    id: u64,
    mark: Option<ChangeMark>,
    observer: Observer,
}

#[derive(Default)]
pub(crate) struct Observers {
    next: u64,
    entries: Vec<Entry>,
}

impl Observers {
    pub(crate) fn add(&mut self, mark: Option<ChangeMark>, observer: Observer) -> u64 {
        self.next += 1;
        self.entries.push(Entry {
            id: self.next,
            mark,
            observer,
        });
        self.next
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn notices(
        &mut self,
        start: ChangeMark,
        now: ChangeMark,
        mut notice_from: impl FnMut(ChangeMark) -> Notice,
    ) -> Vec<(Observer, Notice)> {
        let mut out = Vec::with_capacity(self.entries.len());
        for entry in &mut self.entries {
            let from = entry.mark.unwrap_or(start);
            entry.mark = Some(now);
            out.push((entry.observer.clone(), notice_from(from)));
        }
        out
    }
}

/// An observer's registration: dropping it stops the notices.
#[must_use = "dropping the subscription stops its notices"]
pub struct Subscription {
    observers: Weak<RefCell<Observers>>,
    id: u64,
}

impl Subscription {
    pub(crate) fn new(observers: &Rc<RefCell<Observers>>, id: u64) -> Subscription {
        Subscription {
            observers: Rc::downgrade(observers),
            id,
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(observers) = self.observers.upgrade()
            && let Ok(mut observers) = observers.try_borrow_mut()
        {
            observers.entries.retain(|e| e.id != self.id);
        }
    }
}

impl fmt::Debug for Subscription {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subscription")
            .field("id", &self.id)
            .finish()
    }
}

/// What changed in a document since a reader last looked, named by block
/// id ([`crate::Document::changed`], [`Notice::Content`]).
///
/// Every set names what to look at again, gathered over every change
/// since the reader's last look, however the change was made: typing,
/// code, Undo, a teammate's change taken in. A block named in
/// [`Self::added`] is not also named in [`Self::text`] or
/// [`Self::formatting`]: read it whole. A block added and removed again
/// since the last look is in neither.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct What {
    /// Blocks whose text changed: letters typed, deleted or brought in
    /// by a join or a split.
    pub text: BTreeSet<BlockId>,
    /// Blocks whose text is the same but whose formatting changed: a mark
    /// on their text, or their type or attributes.
    pub formatting: BTreeSet<BlockId>,
    /// Blocks that are new.
    pub added: BTreeSet<BlockId>,
    /// Blocks that are gone.
    pub removed: BTreeSet<BlockId>,
    /// Blocks moved to another place, from the id the reader knew to the
    /// id the block has now. The store keeps no moves: a moved block is
    /// written again where it lands, under a new id. A teammate's move
    /// arrives as the blocks it removed and the blocks it added.
    pub moved: BTreeMap<BlockId, BlockId>,
    /// True when blocks may stand in a new order: a block moved, or the
    /// document was read again whole and its order differs.
    pub order: bool,
    /// Annotations and inline atoms whose range or data changed, or that
    /// came or went.
    pub annotations: BTreeSet<InstanceId>,
    /// Named side objects ([`crate::model::objects`]) that changed, came
    /// or went.
    pub objects: BTreeSet<String>,
}

impl What {
    /// True when nothing is named.
    pub fn is_empty(&self) -> bool {
        *self == What::default()
    }

    pub(crate) fn of(records: &[Touches]) -> What {
        let mut what = What::default();
        for record in records {
            what.add(record);
        }
        counted::read(records.len());
        what
    }

    fn add(&mut self, record: &Touches) {
        let id = |object: &crate::store::ObjectId| BlockId::from_object(object.clone());
        for added in &record.added {
            self.added.insert(id(added));
        }
        for changed in &record.text {
            let changed = id(changed);
            if !self.added.contains(&changed) {
                self.text.insert(changed);
            }
        }
        for changed in &record.formatting {
            let changed = id(changed);
            if !self.added.contains(&changed) {
                self.formatting.insert(changed);
            }
        }
        for (from, to) in &record.moved {
            self.moved_to(id(from), id(to));
        }
        for removed in &record.removed {
            self.remove(id(removed));
        }
        self.order |= record.order;
        self.annotations.extend(record.annotations.iter().cloned());
        self.objects.extend(record.objects.iter().cloned());
    }

    fn moved_to(&mut self, from: BlockId, to: BlockId) {
        self.added.remove(&to);
        self.order = true;
        if self.added.remove(&from) {
            self.added.insert(to);
            return;
        }
        if self.text.remove(&from) {
            self.text.insert(to.clone());
        }
        if self.formatting.remove(&from) {
            self.formatting.insert(to.clone());
        }
        let known = self.origin_of(&from).unwrap_or(from);
        self.moved.insert(known, to);
    }

    fn remove(&mut self, gone: BlockId) {
        self.text.remove(&gone);
        self.formatting.remove(&gone);
        if self.added.remove(&gone) {
            return;
        }
        match self.origin_of(&gone) {
            Some(known) => {
                self.moved.remove(&known);
                self.removed.insert(known);
            }
            None => {
                self.removed.insert(gone);
            }
        }
    }

    fn origin_of(&self, now: &BlockId) -> Option<BlockId> {
        self.moved
            .iter()
            .find(|(_, to)| *to == now)
            .map(|(from, _)| from.clone())
    }
}

/// The answer of [`crate::Document::changed`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use = "a reader that fell behind must read the document again"]
pub enum Changed {
    /// What changed since the watch last looked; empty when nothing did.
    Since(What),
    /// The record of what changed since the watch last looked is gone: it
    /// looked too long ago, or the watch was made on another document.
    /// Read the document again.
    TooLongAgo,
}

/// A reader's place in a document's record of changes
/// ([`crate::Document::watch`]). Each watch moves on its own, so no
/// reader takes another's changes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Watch {
    pub(crate) mark: ChangeMark,
}

impl fmt::Debug for Watch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Watch").finish_non_exhaustive()
    }
}

pub(crate) fn changed_since(doc: &crate::model::document::Document, mark: ChangeMark) -> Changed {
    match doc.touches_since(mark) {
        Some(records) => Changed::Since(What::of(records)),
        None => Changed::TooLongAgo,
    }
}

#[cfg(test)]
pub(crate) mod counted {
    use std::cell::Cell;

    thread_local! {
        pub(crate) static RECORDS_READ: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn read(n: usize) {
        RECORDS_READ.with(|count| count.set(count.get() + n));
    }
}

#[cfg(not(test))]
mod counted {
    pub(crate) fn read(_: usize) {}
}

#[cfg(test)]
mod tests {
    use super::counted::RECORDS_READ;
    use super::{Changed, What};
    use crate::document::testing::Chosen;
    use crate::document::{Document, Initial, Profile, Session};
    use crate::engine::Command;

    fn read_by(doc: &Document<Chosen>, watch: &mut super::Watch) -> (What, usize) {
        RECORDS_READ.with(|n| n.set(0));
        let Changed::Since(what) = doc.changed(watch).unwrap() else {
            panic!("the records since the watch are gone");
        };
        (what, RECORDS_READ.with(|n| n.get()))
    }

    #[test]
    fn one_changed_call_reads_only_the_records_since_the_watch() {
        let profile = Profile::new(
            "notes",
            crate::model::Schema::builtin(),
            crate::SurfaceConfig::rich_text(),
        );
        let doc = Document::create(Chosen, profile, Session::new("p-17"), Initial::new()).unwrap();
        let mut rarely = doc.watch().unwrap();
        for _ in 0..300 {
            doc.execute(Command::InsertText("a".into())).unwrap();
        }
        let mut every_frame = doc.watch().unwrap();
        let mut frames = Vec::new();
        for _ in 0..40 {
            doc.execute(Command::InsertText("b".into())).unwrap();
            let (what, read) = read_by(&doc, &mut every_frame);
            assert_eq!(what.text.len(), 1);
            frames.push(read);
        }
        let per_key = frames[0];
        assert!(per_key >= 1);
        assert!(frames.iter().all(|read| *read == per_key));
        let (what, read) = read_by(&doc, &mut rarely);
        assert_eq!(what.text.len(), 1);
        assert_eq!(read, 340 * per_key);
        assert_eq!(read_by(&doc, &mut rarely).1, 0);
    }
}
