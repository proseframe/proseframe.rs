use std::any::Any;
use std::ops::Range;

use crate::store::error::{Result, StoreError};
use crate::store::ids::{Cursor, ElementId, ObjectId, Side, Version};
use crate::store::patch::Patch;
use crate::store::value::{
    At, Element, Entry, Expand, Kind, Map, MarkSet, PathKey, Scalar, Segment, Value,
};

/// What kind of change a store commits: who started it and through which
/// door ([`crate::document::EditOptions`]). A store that keeps a record
/// with each change writes it there; the others ignore it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeKind {
    /// The change that made the document: its id, its first metadata and
    /// the root block.
    Create,
    /// A person's input: typing, a key, a toolbar command, a composition.
    Input,
    /// An Undo.
    Undo,
    /// A Redo.
    Redo,
    /// An edit the person made through code: with an Undo entry of its own
    /// ([`crate::document::EditOptions::undoable`]), or none
    /// ([`crate::document::EditOptions::outside_undo`]).
    Edit,
    /// An edit an application made from code that makes no Undo entry
    /// ([`crate::document::EditOptions::maintenance`]).
    Maintenance,
    /// A repair Proseframe made to keep the document's structure valid,
    /// such as when a document is opened.
    Repair,
}

impl ChangeKind {
    /// The kind's name as a change record writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Create => "create",
            ChangeKind::Input => "input",
            ChangeKind::Undo => "undo",
            ChangeKind::Redo => "redo",
            ChangeKind::Edit => "edit",
            ChangeKind::Maintenance => "maintenance",
            ChangeKind::Repair => "repair",
        }
    }

    /// The kind a change record names, if this build knows it.
    pub fn from_name(name: &str) -> Option<ChangeKind> {
        [
            ChangeKind::Create,
            ChangeKind::Input,
            ChangeKind::Undo,
            ChangeKind::Redo,
            ChangeKind::Edit,
            ChangeKind::Maintenance,
            ChangeKind::Repair,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// Who made the changes a store commits, what kind they are, why, and
/// when: what the document hands its store before each operation
/// ([`Store::set_commit_context`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeContext {
    /// The person the application says made the change: an id it chose.
    pub author: Option<String>,
    /// What kind of change it is.
    pub kind: Option<ChangeKind>,
    /// Why, in the application's words: an edit's reason, or the reason
    /// the profile gives typing.
    pub reason: Option<String>,
    /// When, in milliseconds since the Unix epoch, from the session's
    /// clock. A store converts it to its own unit.
    pub time_ms: Option<i64>,
}

/// How a store hands its changes to other replicas through a document's
/// outgoing queue ([`crate::document::Document::deliver`]): its
/// [`Capabilities::delivery`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Delivery {
    /// It does not: the store keeps no replicas (its [`Store::tier`] is
    /// below [`Tier::Replicated`]). What every store answers unless it says
    /// otherwise.
    #[default]
    None,
    /// Each batch holds the changes committed since the last one
    /// ([`PersistentStore::save_since`] the version the queue last recorded), and a
    /// version this store hands out still names the same changes after a
    /// save and a load, so a checkpoint can keep where the queue stands.
    Changes,
    /// Each batch is a whole replica ([`PersistentStore::save`]), taken when this
    /// replica wrote something since the last one.
    Snapshots,
}

/// What [`ReplicatedStore::receive`] took from a packet. The counts are in the
/// store's own units: changes for Automerge, one whole replica for Yrs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Receipt {
    /// How many of the packet's units changed this replica.
    pub applied: usize,
    /// How many it already held.
    pub already_held: usize,
    /// How many it keeps back until what they build on arrives.
    pub waiting: usize,
    /// Whether both sides wrote since they last agreed, measured on the
    /// replica before the packet and after it: `Some(false)` when the packet
    /// only built on this replica, held nothing new or brought only
    /// changes this replica's newest ones already built on; `None` from a
    /// store that cannot say.
    pub concurrent: Option<bool>,
    /// When `concurrent` is `Some(true)`, the two sides: this replica's
    /// newest changes before the packet, and the packet's newest ones that
    /// this replica did not build on, each as a [`Version`] of this store.
    pub sides: Option<(Version, Version)>,
    /// The changes the applied ones were built on that came from outside
    /// the packet, as a [`Version`] of this store, where the store can say.
    pub base: Option<Version>,
}

impl Receipt {
    /// A receipt with these counts and no facts about concurrency.
    pub fn counted(applied: usize, already_held: usize, waiting: usize) -> Receipt {
        Receipt {
            applied,
            already_held,
            waiting,
            ..Receipt::default()
        }
    }
}

/// What a store can do beyond the basics. A caller asks before relying
/// on a merge, a save or the `_at_version` reads; the trait methods
/// answer [`StoreError::Unsupported`](crate::store::StoreError::Unsupported)
/// otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Capabilities {
    /// The store is a [`ReplicatedStore`]: a replica that can take
    /// another replica's changes.
    pub merge: bool,
    /// The store is a [`PersistentStore`], and its backend has a matching
    /// load.
    pub persist: bool,
    /// [`Store::cursor_at_version`] and [`Store::position_at_version`]
    /// work: the store can read the sequence as it stood at an earlier
    /// version.
    pub history: bool,
    /// The **field text** methods work ([`Store::text_object_create`] and
    /// the four beside it), and [`Store::put_tree`] and [`Store::hydrate`]
    /// take and answer [`Value::Text`]: the store holds text objects of
    /// their own under maps other than the root, each merging character
    /// by character as the sequence does.
    pub field_texts: bool,
    /// How the store hands its changes on: [`Delivery::None`] unless it
    /// is a [`ReplicatedStore`].
    pub delivery: Delivery,
}

impl Capabilities {
    /// No capability: a store that edits and nothing more.
    pub const NONE: Capabilities = Capabilities {
        merge: false,
        persist: false,
        history: false,
        field_texts: false,
        delivery: Delivery::None,
    };

    /// These capabilities with `merge` set to `on`.
    #[must_use]
    pub const fn with_merge(mut self, on: bool) -> Capabilities {
        self.merge = on;
        self
    }

    /// These capabilities with `persist` set to `on`.
    #[must_use]
    pub const fn with_persist(mut self, on: bool) -> Capabilities {
        self.persist = on;
        self
    }

    /// These capabilities with `history` set to `on`.
    #[must_use]
    pub const fn with_history(mut self, on: bool) -> Capabilities {
        self.history = on;
        self
    }

    /// These capabilities with `field_texts` set to `on`.
    #[must_use]
    pub const fn with_field_texts(mut self, on: bool) -> Capabilities {
        self.field_texts = on;
        self
    }

    /// These capabilities handing changes on by `delivery`.
    #[must_use]
    pub const fn with_delivery(mut self, delivery: Delivery) -> Capabilities {
        self.delivery = delivery;
        self
    }
}

fn no_field_texts<T>() -> Result<T> {
    Err(StoreError::Unsupported(
        "field texts; this store has no field_texts capability",
    ))
}

/// A document store.
pub trait Store: Send + Any {
    /// Positions in the sequence: characters plus block markers.
    fn len(&self) -> usize;

    /// True when the sequence is empty (no root marker yet).
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The element at `pos` and its identity; `None` at or past the end.
    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)>;

    /// The identities of the elements at `range`, in order. A range past
    /// the end is cut at the end.
    fn element_ids(&self, range: Range<usize>) -> Vec<ElementId> {
        (range.start..range.end.min(self.len()))
            .filter_map(|pos| self.element_at(pos).map(|(_, id)| id))
            .collect()
    }

    /// Insert `text` at `pos` (`pos == len()` appends). Answers the new
    /// elements' identities, one per code point. The marks the new text
    /// carries follow the rule over its neighbors in [`Store::mark`],
    /// store-defined only at the seams listed there.
    ///
    /// # Errors
    ///
    /// `InvalidPosition` or `InvalidRange` for positions past the end, and the store's own refusals
    /// ([`StoreError`](crate::store::StoreError)).
    fn insert_text(&mut self, pos: usize, text: &str) -> Result<Vec<ElementId>>;

    /// Remove `len` positions from `pos`, characters and markers alike.
    ///
    /// # Errors
    ///
    /// `InvalidPosition` or `InvalidRange` for positions past the end, and the store's own refusals
    /// ([`StoreError`](crate::store::StoreError)).
    fn delete(&mut self, pos: usize, len: usize) -> Result<()>;

    /// Insert a block marker at `pos` holding `map`: scalar values are
    /// put on the marker directly, maps and lists are created under it
    /// whole. Answers the marker's id and the ids of the objects created
    /// under it, by key.
    ///
    /// # Errors
    ///
    /// `InvalidPosition` or `InvalidRange` for positions past the end, and the store's own refusals
    /// ([`StoreError`](crate::store::StoreError)).
    fn insert_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)>;

    /// The whole sequence as spans: each marker with its map and its own
    /// marks, each run of text with the marks all of it shares. Cleared
    /// marks are absent.
    fn spans(&self) -> Vec<Segment>;

    /// Set (`Some`) or clear (`None`) the mark `name` over `range`.
    /// Block markers in the range are marked like characters: a marker
    /// carries marks ([`Store::spans`] reports them) and is a neighbor
    /// like any element in the rule below.
    ///
    /// # Errors
    ///
    /// `InvalidPosition` or `InvalidRange` for positions past the end, and the store's own refusals
    /// ([`StoreError`](crate::store::StoreError)).
    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()>;

    /// The marks on the element at `pos`, cleared ones absent; empty at
    /// or past the end.
    fn marks_at(&self, pos: usize) -> MarkSet;

    /// The object at a named key of the root, if it is one:
    /// `root("content")`, `root("meta")`.
    fn root(&self, name: &str) -> Option<ObjectId> {
        match self.get(&ObjectId::root(), At::Key(name))? {
            Entry::Object(id, _) => Some(id),
            Entry::Scalar(_) => None,
        }
    }

    /// What kind of object `obj` is; `None` for an id this store never
    /// issued.
    fn object_kind(&self, obj: &ObjectId) -> Option<Kind>;

    /// The chain from the root down to `obj`, exclusive, as
    /// [`Patch::path`](crate::store::Patch::path) gives it: each ancestor with
    /// the key or index taken from it; the nearest parent is last. A
    /// block marker's own entry is `Index(position)` under the content.
    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>>;

    /// What `key` holds in map `obj`, or what index `key` of list `obj`
    /// holds: the winning value when replicas conflict. `None` when absent,
    /// past the end, or `obj` is not an object of the key's kind.
    fn get(&self, obj: &ObjectId, key: At<'_>) -> Option<Entry>;

    /// Every value `key` holds in map `obj` (or index `key` of list
    /// `obj`), the winner first: more than one only after a merge of
    /// concurrent puts. Empty when absent.
    fn get_all(&self, obj: &ObjectId, key: At<'_>) -> Vec<Entry> {
        self.get(obj, key).into_iter().collect()
    }

    /// Set `key` in map `obj` to a scalar.
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind` for one of the other kind.
    fn put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()>;

    /// Set `key` in map `obj` to a new, empty object of `kind`. A `Text`
    /// object is the document's one sequence, at a key of the root;
    /// creating one under any other map, or a second, is `Unsupported`.
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind` for one of the other kind.
    /// `Unsupported` for a `Text` anywhere but the root, or a second one.
    fn put_object(&mut self, obj: &ObjectId, key: &str, kind: Kind) -> Result<ObjectId>;

    /// Set `key` in map `obj` to a whole tree: a new map or list with
    /// everything under it created in one go. A scalar `value` is
    /// `NotAnObject`; use [`Store::put`].
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind` for one of the other kind.
    /// `NotAnObject` for a scalar `value`. `Unsupported` for a field text
    /// the store cannot make, as above, and for a tree nested deeper than
    /// a document may be.
    fn put_tree(&mut self, obj: &ObjectId, key: &str, value: &Value) -> Result<ObjectId> {
        crate::store::common::put_tree(self, obj, key, value)
    }

    /// Remove `key` from map `obj`, where an absent key is not an error;
    /// or remove the element at index `key` of list `obj`, the elements
    /// after it moving up one.
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind`
    /// for one of the other kind than the key's. `InvalidIndex` for an
    /// index past the end.
    fn delete_key(&mut self, obj: &ObjectId, key: At<'_>) -> Result<()>;

    /// The keys of map `obj`, sorted. Empty when it is not a map.
    fn keys(&self, obj: &ObjectId) -> Vec<String>;

    /// The object read whole. Hydrating the `Text` sequence is
    /// `Unsupported`: read it with [`Store::spans`]. A field text, the
    /// object itself or one under it, reads as [`Value::Text`].
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold. `Unsupported`
    /// for the `Text` sequence.
    fn hydrate(&self, obj: &ObjectId) -> Result<Value> {
        crate::store::read::hydrate(self, obj)
    }

    /// Insert a scalar at `index` of list `obj` (an index one past the
    /// last element appends). Answers the new element's identity. Read an
    /// element with [`Store::get`] at its index, and remove it with
    /// [`Store::delete_key`].
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind` for one of the other kind.
    /// `InvalidIndex` for an index past one after the last element.
    fn list_insert(&mut self, obj: &ObjectId, index: usize, value: Scalar) -> Result<ElementId>;

    /// Insert a new, empty map or list at `index` of list `obj`, as
    /// [`Store::list_insert`] inserts a scalar. Answers the new object's id
    /// ([`Store::get`] at `index` reads it as an [`Entry::Object`]). What
    /// [`Store::put_tree`] builds a list of objects with.
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind` for one of the other kind.
    /// `InvalidIndex` for an index past one after the last element.
    /// `Unsupported` for a `Text` (field texts sit in maps), and for an
    /// object nested deeper than a document may be.
    fn list_insert_object(&mut self, obj: &ObjectId, index: usize, kind: Kind) -> Result<ObjectId>;

    /// The identities of every element of list `obj`, in order: as many as
    /// it has elements. Empty when it is not a list.
    fn list_ids(&self, obj: &ObjectId) -> Vec<ElementId>;

    /// Where `cursor` is now in list `obj`, by the rules of
    /// [`Store::text_object_position`]: on a deleted element an `After`
    /// cursor answers the index the element would have now, so an item
    /// another replica put in right before it counts before it and one
    /// put in right after it counts after it.
    ///
    /// # Errors
    ///
    /// `InvalidCursor` for an element of anything else or of nothing, and
    /// for a deleted element where the store does not keep them.
    fn list_position(&self, obj: &ObjectId, cursor: &Cursor) -> Result<usize> {
        match cursor {
            Cursor::Start => Ok(0),
            Cursor::End => Ok(self.list_ids(obj).len()),
            Cursor::At(id, _) => self
                .list_ids(obj)
                .iter()
                .position(|element| element == id)
                .ok_or_else(|| StoreError::InvalidCursor(cursor.to_string())),
        }
    }

    /// A new, empty **field text** at `key` of map `obj`, which is not the
    /// root: a text object of its own beside the sequence, holding
    /// characters only (no markers, no marks yet), which merges character
    /// by character as the sequence does.
    ///
    /// # Errors
    ///
    /// `NoSuchObject`, `WrongKind` as for any map write; `Unsupported` for
    /// the root and without the capability.
    fn text_object_create(&mut self, obj: &ObjectId, key: &str) -> Result<ObjectId> {
        let _ = (obj, key);
        no_field_texts()
    }

    /// The field text's characters.
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind`
    /// for one that is not a field text (the sequence included),
    /// `Unsupported` without the capability.
    fn text_object_read(&self, text: &ObjectId) -> Result<String> {
        let _ = text;
        no_field_texts()
    }

    /// Replace `delete` code points of the field text at `at` with
    /// `insert`. Answers the inserted characters' ids, one per code point
    /// (an element id of the field text, distinct from every other the
    /// store issued).
    ///
    /// # Errors
    ///
    /// `InvalidRange` for `at + delete` past the end, and as
    /// [`Store::text_object_read`].
    fn text_object_splice(
        &mut self,
        text: &ObjectId,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<Vec<ElementId>> {
        let _ = (text, at, delete, insert);
        no_field_texts()
    }

    /// The ids of the field text's characters at `range`, in order; a
    /// range past the end is cut at the end. Empty for anything that is
    /// not a field text.
    fn text_object_ids(&self, text: &ObjectId, range: Range<usize>) -> Vec<ElementId> {
        let _ = (text, range);
        Vec::new()
    }

    /// Where `cursor` is now in the field text, by the rules of
    /// [`Store::position`]: `Start` is 0 and `End` its length; on a
    /// deleted character an `After` cursor answers the next survivor (or
    /// the length), a `Before` cursor a store-defined place.
    ///
    /// # Errors
    ///
    /// `InvalidCursor` as above, and as [`Store::text_object_read`].
    fn text_object_position(&self, text: &ObjectId, cursor: &Cursor) -> Result<usize> {
        let _ = (text, cursor);
        no_field_texts()
    }

    /// A cursor for `pos` in the sequence: `End` for `pos == len()`,
    /// otherwise the element there with `side`. Past the end is
    /// `InvalidPosition`.
    ///
    /// # Errors
    ///
    /// `InvalidPosition` for a position past the end.
    fn cursor_at(&self, pos: usize, side: Side) -> Result<Cursor> {
        match self.element_at(pos) {
            Some((_, id)) => Ok(Cursor::At(id, side)),
            None if pos == self.len() => Ok(Cursor::End),
            None => Err(StoreError::InvalidPosition(pos)),
        }
    }

    /// [`Store::cursor_at`] as the document stood at `version`; the
    /// length then decides what is past the end. `Unsupported` without
    /// the [`Capabilities::history`] capability (at any version, the
    /// current one included), and for a version the store does not keep.
    ///
    /// # Errors
    ///
    /// `InvalidPosition` for a position past the length then, `Unsupported` as above.
    fn cursor_at_version(&self, pos: usize, side: Side, version: &Version) -> Result<Cursor> {
        let _ = (pos, side, version);
        Err(StoreError::Unsupported(
            "reading at a version; this store has no history capability",
        ))
    }

    /// Where `cursor` is now (see [`Cursor`] for the resolution rule).
    ///
    /// # Errors
    ///
    /// `InvalidCursor` for an element this store never issued.
    fn position(&self, cursor: &Cursor) -> Result<usize>;

    /// Where `cursor` was at `version`. `Unsupported` without the
    /// [`Capabilities::history`] capability (at any version, the current
    /// one included), and for a version the store does not keep.
    ///
    /// # Errors
    ///
    /// `InvalidCursor` for an element this store never issued, `Unsupported` as above.
    fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        let _ = (cursor, version);
        Err(StoreError::Unsupported(
            "reading at a version; this store has no history capability",
        ))
    }

    /// The current version, committing any open transaction first. Two
    /// versions are equal when nothing was committed between them.
    fn version(&mut self) -> Version;

    /// This replica's actor: the string a fork or a clone gets a new one
    /// of, and the part of an id that tells replicas apart.
    fn actor(&self) -> String;

    /// Close the open transaction (the ops since the last commit or
    /// abandon) as one change. Nothing open is fine. Logging, if it is
    /// on, goes on.
    fn commit(&mut self);

    /// Undo every op since the last commit, drop everything logged since
    /// [`Store::begin_log`] (the patches of ops committed while logging
    /// too, so a reader that mirrored them reads the store again), and
    /// stop logging.
    fn abandon(&mut self) -> Vec<crate::store::Replaced>;

    /// Start logging patches: what [`Store::take_patches`] answers begins
    /// here. Logging leaves the transaction alone: ops before this point
    /// stay in the open transaction, and an [`Store::abandon`] takes them
    /// back with the rest. Calling it while logging is a no-op.
    fn begin_log(&mut self);

    /// Answer the patches logged since [`Store::begin_log`]. The log is
    /// emptied and logging stops; the transaction stays open (a caller
    /// reads what it did so far and goes on, and an `abandon` still takes
    /// all of it back). Empty when nothing was logged.
    fn take_patches(&mut self) -> Vec<Patch>;

    /// What this store supports beyond the basics.
    fn capabilities(&self) -> Capabilities;

    /// Give every change committed from now on `context`, until it is set
    /// again; `None` gives them nothing.
    fn set_commit_context(&mut self, context: Option<&ChangeContext>) {
        let _ = context;
    }

    /// Record `author` as the author of every change this store makes
    /// from now on, in the store's own format, where it keeps one
    /// (Automerge's author); `None` records none. Ops still open are
    /// committed first.
    fn set_store_author(&mut self, author: Option<&[u8]>) {
        let _ = author;
    }

    /// An independent copy with a new actor and everything this store
    /// holds: the same content, a different [`Store::actor`], and edits
    /// on either leave the other alone. Every store can do this.
    fn clone_with_new_actor(&self) -> Box<dyn Store>;

    /// Which capability trait this store implements beyond this one, as a
    /// [`Tier`]: how a document reaches its persistent form and its
    /// replicas. The default is [`Tier::Memory`]: nothing saved, no
    /// replicas.
    fn tier(&mut self) -> Tier<'_> {
        Tier::Memory
    }
}

/// Which capability trait a store implements beyond [`Store`]
/// ([`Store::tier`]).
#[non_exhaustive]
pub enum Tier<'a> {
    /// The store keeps its document in memory only: nothing to save, no
    /// replicas.
    Memory,
    /// The store has a persistent form.
    Persistent(&'a mut dyn PersistentStore),
    /// The store's replicas take each other's changes.
    Replicated(&'a mut dyn ReplicatedStore),
    /// The store also merges on a copy, away from the document.
    BackgroundMerge(&'a mut dyn BackgroundMergeStore),
}

impl std::fmt::Debug for Tier<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Tier::Memory => "Memory",
            Tier::Persistent(_) => "Persistent",
            Tier::Replicated(_) => "Replicated",
            Tier::BackgroundMerge(_) => "BackgroundMerge",
        })
    }
}

impl<'a> Tier<'a> {
    /// The store as a [`PersistentStore`], at this tier or above.
    pub fn persistent(self) -> Option<&'a mut dyn PersistentStore> {
        match self {
            Tier::Memory => None,
            Tier::Persistent(store) => Some(store),
            Tier::Replicated(store) => Some(store),
            Tier::BackgroundMerge(store) => Some(store),
        }
    }

    /// The store as a [`ReplicatedStore`], at this tier or above.
    pub fn replicated(self) -> Option<&'a mut dyn ReplicatedStore> {
        match self {
            Tier::Memory | Tier::Persistent(_) => None,
            Tier::Replicated(store) => Some(store),
            Tier::BackgroundMerge(store) => Some(store),
        }
    }

    /// The store as a [`BackgroundMergeStore`].
    pub fn background_merge(self) -> Option<&'a mut dyn BackgroundMergeStore> {
        match self {
            Tier::BackgroundMerge(store) => Some(store),
            _ => None,
        }
    }
}

/// A store with a persistent form: what a
/// [`crate::adapter::store::Persistent`] backend makes, and loads again
/// from the bytes [`PersistentStore::save`] answers.
pub trait PersistentStore: Store {
    /// The document in the store's own persistent form, committing any
    /// open transaction first.
    ///
    /// # Errors
    ///
    /// The store's own refusals.
    fn save(&mut self) -> Result<Vec<u8>>;

    /// The changes committed since `version`, one this store handed out
    /// ([`Store::version`]), in the store's own persistent form, committing
    /// any open transaction first: what a replica that holds `version`
    /// lacks of this one, for a host that keeps the document's changes
    /// somewhere else too and passes on only what is new.
    ///
    /// # Errors
    ///
    /// `Unsupported` as above; `InvalidData` for a version this store
    /// cannot read.
    fn save_since(&mut self, version: &Version) -> Result<Vec<u8>> {
        let _ = version;
        Err(StoreError::Unsupported(
            "saving the changes since a version; this store cannot say what they are",
        ))
    }
}

/// A store whose replicas take each other's changes: what a
/// [`crate::document::Replicated`] backend makes.
pub trait ReplicatedStore: PersistentStore {
    /// Take every change `other` has that this replica lacks, committing
    /// the open transactions of both first (an `abandon` after a merge
    /// takes nothing back). `other` must be the same kind of store holding
    /// the same document.
    ///
    /// # Errors
    ///
    /// `Mismatch` for another kind of store or another document.
    fn merge(&mut self, other: &mut dyn Store) -> Result<()>;

    /// A new replica of this document with its own actor, committing any
    /// open transaction first.
    ///
    /// # Errors
    ///
    /// The store's own refusals.
    fn fork(&mut self) -> Result<Box<dyn Store>>;

    /// Take in changes another replica of this document saved
    /// ([`PersistentStore::save_since`], or a whole
    /// [`PersistentStore::save`]), committing the open transaction first,
    /// as [`ReplicatedStore::merge`] takes a replica's.
    ///
    /// # Errors
    ///
    /// `Unsupported` as above; `InvalidData` for bytes the store refuses
    /// (a store may instead keep what it could read of them: the
    /// Automerge store keeps the chunks before the first it cannot read).
    fn merge_saved(&mut self, bytes: &[u8]) -> Result<()> {
        let _ = bytes;
        Err(StoreError::Unsupported(
            "merging saved changes; this store cannot",
        ))
    }

    /// Take in a packet another replica of this document made, committing
    /// the open transaction first: the bytes of a batch
    /// ([`Delivery::Changes`] or [`Delivery::Snapshots`]) or a whole
    /// [`PersistentStore::save`].
    ///
    /// # Errors
    ///
    /// `InvalidData` for bytes the store cannot read in full, `Mismatch`
    /// for another document's.
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt>;

    /// Put back the marks the last merge cut short, and say whether that
    /// wrote anything. The document calls this after each merge, and what it
    /// writes goes to the other replicas as an edit of this one's.
    ///
    /// Only a store whose marks end at a marker every open mark of that name
    /// stops at needs this: there, two replicas marking overlapping ranges
    /// at once lose the part past the first end. A store that keeps each
    /// range whole has nothing to put back, which is what this answers
    /// unless overridden.
    ///
    /// # Errors
    ///
    /// The store's own refusals.
    fn settle_marks(&mut self) -> Result<bool> {
        Ok(false)
    }

    /// The names of the marks the changes last taken in cleared somewhere,
    /// once each, whether or not anything they cleared is left: a letter
    /// put in, marked and cleared within them shows in no patch as one that
    /// was marked. Asked after [`Store::take_patches`] has answered for the
    /// merge, and forgotten once told.
    ///
    /// Undo asks this to keep an annotation another replica has moved.
    /// A store that cannot say answers nothing, as this does unless
    /// overridden, and undo then goes by the patches alone.
    fn marks_cleared(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// True while the store holds back something it took in until what it
    /// builds on arrives.
    fn waiting(&mut self) -> bool;
}

/// A store that takes another replica's changes on a copy of its
/// document, away from the document, and puts the copy back: what a
/// [`crate::adapter::store::BackgroundMerge`] backend makes.
pub trait BackgroundMergeStore: ReplicatedStore {
    /// A copy of this document, taken out to merge saved changes into on
    /// another thread ([`Detached::merge_saved`]), committing the open
    /// transaction first.
    ///
    /// # Errors
    ///
    /// The store's own refusals.
    fn detach(&mut self) -> Result<Box<dyn Detached>>;

    /// Put back a copy [`BackgroundMergeStore::detach`] made, with the
    /// changes merged into it since: this store then holds what it would
    /// hold had it taken those changes with
    /// [`ReplicatedStore::merge_saved`], and a patch log open across the
    /// call describes them.
    ///
    /// # Errors
    ///
    /// `Mismatch` as above.
    fn attach(&mut self, detached: Box<dyn Detached>) -> Result<()>;
}

impl dyn Store {
    pub(crate) fn persistent(&mut self) -> Result<&mut dyn PersistentStore> {
        self.tier().persistent().ok_or(StoreError::Unsupported(
            "save; this store has no persist capability",
        ))
    }

    pub(crate) fn replicated(&mut self) -> Result<&mut dyn ReplicatedStore> {
        self.tier().replicated().ok_or(StoreError::Unsupported(
            "merge; this store has no merge capability",
        ))
    }

    pub(crate) fn background_merge(&mut self) -> Result<&mut dyn BackgroundMergeStore> {
        self.tier()
            .background_merge()
            .ok_or(StoreError::Unsupported(
                "detaching a copy to merge into elsewhere; this store cannot",
            ))
    }

    pub(crate) fn waiting(&mut self) -> bool {
        self.tier()
            .replicated()
            .is_some_and(|store| store.waiting())
    }
}

/// A copy of a store's document taken out to merge saved changes into on
/// another thread ([`BackgroundMergeStore::detach`]), then put back
/// ([`BackgroundMergeStore::attach`]).
/// It is [`Send`]: hand it to whatever thread does the merge.
pub trait Detached: Send + Any {
    /// The version of the store when the copy was made:
    /// [`BackgroundMergeStore::attach`]
    /// takes the copy back only while the store is still there.
    fn base(&self) -> Version;

    /// Take in changes another replica saved, as
    /// [`ReplicatedStore::merge_saved`]
    /// does, on whatever thread holds the copy.
    ///
    /// # Errors
    ///
    /// As [`ReplicatedStore::merge_saved`].
    fn merge_saved(&mut self, bytes: &[u8]) -> Result<()>;

    /// Take in a packet, as [`ReplicatedStore::receive`] does, on whatever thread
    /// holds the copy. Default: `Unsupported`.
    ///
    /// # Errors
    ///
    /// As [`ReplicatedStore::receive`].
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt> {
        let _ = bytes;
        Err(StoreError::Unsupported(
            "receiving a packet on a copy; this store cannot",
        ))
    }
}
