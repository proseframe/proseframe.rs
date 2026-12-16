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
/// otherwise. `merge`, `persist` and `delivery` say what the store's
/// [`Store::tier`] says.
///
/// `Default` and [`Capabilities::NONE`] have every capability off; a
/// store turns on what it has with the `with_` methods. New capabilities
/// are added off, so a store written before one existed keeps answering
/// correctly.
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
    /// version. A store whose native form keeps its history has this for
    /// free; one that would have to keep every sequence edit to answer
    /// may leave it out.
    pub history: bool,
    /// The **field text** methods work ([`Store::text_object_create`] and
    /// the four beside it), and [`Store::put_tree`] and [`Store::hydrate`]
    /// take and answer [`Value::Text`]: the store holds text objects of
    /// their own under maps other than the root, each merging character
    /// by character as the sequence does. A model refuses a schema that
    /// declares a text attribute on a store without it; nothing falls back
    /// to a string that merges last-writer-wins.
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
///
/// The contract every method is written against: **a place in the
/// document is one number**, a code point index into one sequence in
/// which each block marker takes one position. Index 0 is the root
/// block's marker. Every read and write below takes and answers such
/// positions; nothing else about a store leaks through.
///
/// The trait is object safe (`Box<dyn Store>`) and grouped as the crate
/// README describes: sequence, marks, objects, field texts, cursors,
/// versions, transactions and the change feed, capabilities.
///
/// **A block marker is one position and one object** with one id
/// ([`Element::Block`], [`ObjectId::as_element`](crate::store::ObjectId::as_element)):
/// the sequence is flat, and a block's attributes live in a map that
/// sits in the sequence itself. A store whose native text holds only
/// characters and formatting has to embed a map in its text for each
/// marker (a Yjs-family store embeds a `Y.Map` in its `Y.Text`), which is
/// that family's least traveled path: test marks beside markers hard
/// (`store::testing::random_scripts`, behind the `testing` feature, does).
///
/// **Where the contract leaves room.** Marks at seams between calls and
/// beside deleted elements ([`Store::mark`]), where text typed at a
/// deleted element's place sits relative to it ([`Cursor`]), which ids
/// an `abandon` restores ([`Store::abandon`]), how many values a
/// concurrent put leaves ([`Store::get_all`]), what a version means
/// outside the store that made it ([`Store::version`]), when replicas see
/// an op ([`Store::commit`]) and how finely a merge is described
/// ([`Store::take_patches`]) are each the store's, within what those
/// methods say. A caller relies on nothing more.
///
/// Errors: positions and ranges are checked and refused
/// (`InvalidPosition`, `InvalidRange`, `InvalidIndex`); an unknown object
/// is `NoSuchObject`; a map call on a list (or the reverse) is
/// `WrongKind`. The infallible reads answer `None`, empty or `0` for a
/// position or object that is not there.
///
/// **Stability for adapter authors.** The trait is meant to be
/// implemented outside this crate, and it grows without breaking those
/// implementations:
///
/// - A method added in a later release comes with a default body. One
///   that needs something a store may lack sits behind a new
///   [`Capabilities`] flag, which is off by default, and its default body
///   answers [`StoreError::Unsupported`](crate::store::StoreError::Unsupported),
///   as the `_at_version` reads do today. One every store can answer is
///   given a default written with the methods already here. What only
///   some stores do at all (saving, merging) sits on a capability trait
///   beside this one ([`PersistentStore`], [`ReplicatedStore`],
///   [`BackgroundMergeStore`]), which a store reaches through
///   [`Store::tier`], so a store without it never sees those methods.
/// - A required method is never added, removed or changed in signature
///   outside a breaking release (a minor release before 1.0).
/// - The model reads [`Store::capabilities`] before calling a gated
///   method, so a store that leaves a default in place works as one
///   without that capability.
///
/// `store::testing` (behind the `testing` feature) holds the cases every
/// store must pass; an adapter runs them on itself.
///
/// A store is [`Any`], so an adapter's [`ReplicatedStore::merge`] reaches
/// the other store's concrete type with
/// `(other as &mut dyn Any).downcast_mut()`.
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
    ///
    /// The provided method asks [`Store::element_at`] at each position; a
    /// store that reads a run of ids faster answers here.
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
    /// under it, by key. The marker takes marks as text inserted at `pos`
    /// does, by the rule in [`Store::mark`] (inside a run it joins the
    /// run).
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
    /// marks are absent. A marker's marks are what [`Store::marks_at`]
    /// answers at its position: markers carry marks as characters do
    /// (a mark may cover a marker alone) and take part in expansion, so
    /// a reader that rebuilds the document from this read alone (a copy
    /// into another store) needs them. This is a whole-document read on
    /// the cache-rebuild path: answer the markers' marks in the same
    /// pass, not with a lookup per marker.
    fn spans(&self) -> Vec<Segment>;

    /// Set (`Some`) or clear (`None`) the mark `name` over `range`.
    /// Block markers in the range are marked like characters: a marker
    /// carries marks ([`Store::spans`] reports them) and is a neighbor
    /// like any element in the rule below.
    ///
    /// **Expansion belongs to the name.** `expand` says whether text
    /// inserted later at the edge of one of `name`'s runs joins it:
    /// `Before` at a run's start, `After` at its end, `Both` at either,
    /// `None` at neither. A caller passes one expansion per name, the
    /// same on every call, clearings included (the model passes its
    /// policy for the name every time). How a store keeps it (per call,
    /// per element, per name) is its own business; one expansion per
    /// name is the reading to have in mind, and the only one where a
    /// store's choice cannot show (case 3 below is where it can). A store
    /// with no expansion of its own (Yjs formats have none) keeps it
    /// itself, and must also keep a clearing apart from never having been
    /// marked, since the rule below tells them apart.
    ///
    /// **What inserted text gets** is decided per name from the two
    /// elements either side of the insert, `L` before it and `R` after
    /// (either may be a marker; at an end of the sequence one is
    /// missing). A clearing counts as a value of its own here, distinct
    /// from never having been marked, though no read reports it:
    ///
    /// - `L` and `R` hold the same value: the text gets it (inside a run
    ///   an insert joins the run);
    /// - otherwise, under `Before` or `Both`, `R`'s value if `R` has one;
    ///   failing that, under `After` or `Both`, `L`'s value if `L` has
    ///   one; failing that, nothing.
    ///
    /// So text typed at the edge of a cleared run joins the clearing (gets
    /// no mark) as it would join a value.
    ///
    /// **Store-defined: seams between calls.** A store may keep each call
    /// as its own op and decide by them (Automerge does: every call keeps
    /// its own expansion, two calls meeting at a seam stay two ops, and
    /// the newest op reaching a place wins). It then sees where one call
    /// ends and another begins, which the neighbors do not show, and may
    /// answer otherwise in exactly these cases, where a caller must not
    /// rely on either answer:
    ///
    /// 1. Two calls with the same value over abutting ranges, under
    ///    `None`, text typed at the seam: the rule joins; a store may keep
    ///    the seam and give nothing.
    /// 2. A later call with a different value or a clearing whose range
    ///    starts or ends inside or at the edge of an earlier call's run (a
    ///    value nested inside a run, a sub-range cleared or overwritten,
    ///    two values abutting), text typed at that edge. Under `None`, a
    ///    store may give the value of an earlier run spanning the place
    ///    where the rule gives nothing, even one neither neighbor shows
    ///    (two values nested side by side inside it). Under `Both`, when
    ///    `L` and `R` differ and `L`'s call is the newer, a store may give
    ///    `L`'s value where the rule gives `R`'s.
    /// 3. One name marked with different expansions over time (the policy
    ///    changed between calls, or a re-mark or clearing passed another
    ///    `expand`): an earlier call's expansion may still decide at its
    ///    edges, so the text may get a value the name held there before,
    ///    even one since cleared; and where the latest calls' expansions
    ///    differ on the two sides, which of them decides is the store's
    ///    (a store keeping expansion per name uses the latest passed, one
    ///    keeping it per element or per call uses each side's own).
    /// 4. Deleted elements between `L` and `R`. A store that keeps deleted
    ///    elements in its sequence (a CRDT does) may put the text among
    ///    them rather than straight after `L`, and the text then gets what
    ///    the calls reaching that place give, for any name and any
    ///    expansion: it may miss a value the rule gives (from `L` or from
    ///    `R`), or get the value of a run whose elements are all deleted
    ///    there. Automerge does: it puts the text past the last mark
    ///    boundary among the deleted elements that asks for text after it
    ///    (the start of a `Before` or `Both` run, the end of a `None` or
    ///    `Before` one), so text typed where a deletion joined an `After`
    ///    run to a `Before` run of another name gets only the second.
    ///
    /// Even then the text gets, per name, nothing or a value some call
    /// gave that name over a range holding or touching the place (deleted
    /// elements there included). Away from deleted elements, with one
    /// expansion per name that is `Before` or `After` nothing is
    /// store-defined: under `Before` the calls reaching the typed text
    /// are exactly those covering `R` (under `After`, `L`), so the newest
    /// of them is that neighbor's own value, which is what the rule
    /// gives. Nor is anything store-defined there for a name marked by one
    /// call and cleared whole, whatever its expansion. Cases 1 and 2 need
    /// `None` or `Both` on a name marked more than once; case 3 needs a
    /// second expansion; case 4 needs a deletion where the text is typed.
    /// The conformance cases pin the agreed answers around each seam and
    /// accept either answer at it. A store that follows the rule exactly,
    /// deleted elements or not (the in-memory store does), can hold itself
    /// to that in its own tests with
    /// `store::testing::random_scripts_by_the_rule` (behind the `testing`
    /// feature).
    ///
    /// An empty range does nothing.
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
    /// Empty for the root; `None` for an object that is not reachable
    /// from the root (deleted, replaced, or never issued).
    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>>;

    /// What `key` holds in map `obj`, or what index `key` of list `obj`
    /// holds: the winning value when replicas conflict. `None` when absent,
    /// past the end, or `obj` is not an object of the key's kind.
    fn get(&self, obj: &ObjectId, key: At<'_>) -> Option<Entry>;

    /// Every value `key` holds in map `obj` (or index `key` of list
    /// `obj`), the winner first: more than one only after a merge of
    /// concurrent puts. Empty when absent.
    ///
    /// Store-defined: whether concurrent puts leave more than one. A
    /// store may keep only the winner (Yjs maps are last-writer-wins), and
    /// then answers one value here and never logs a
    /// [`PatchAction::Conflict`](crate::store::PatchAction::Conflict); when two
    /// replicas each put a new object at one key, the losing object and
    /// everything under it is then unreachable. A caller that must not
    /// lose either side does not race to create one key (the model makes
    /// its roots in a document's first change for this reason).
    ///
    /// The provided method answers what [`Store::get`] answers: right for a
    /// store that keeps only the winner, or that never merges.
    fn get_all(&self, obj: &ObjectId, key: At<'_>) -> Vec<Entry> {
        self.get(obj, key).into_iter().collect()
    }

    /// Set `key` in map `obj` to a scalar.
    ///
    /// A put of the scalar `key` already holds (its only value, equal as
    /// a [`Scalar`]) is **no change**: no op, no patch, and the next
    /// [`Store::version`] is the one before it unless something else
    /// changed. A caller compares versions to ask whether an edit did
    /// anything (an undo entry is made only when it did), so a store that
    /// records such a put as a change makes a do-nothing write undoable.
    /// A different scalar that reads alike (`Uint(1)` over `Int(1)`) is a
    /// change. For `F64`, whether a `NaN` over a `NaN` or a zero over the
    /// zero of the other sign counts as the same is store-defined; after
    /// a merge left several values, a put of the winner is a change.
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
    /// A [`Value::Text`], at the top or as a map's value, is a new field
    /// text holding its string ([`Store::text_object_create`]), on a store
    /// with the [`Capabilities::field_texts`] capability; one as a list's
    /// element is `Unsupported` (field texts sit in maps), and so is any
    /// on a store without the capability.
    ///
    /// # Errors
    ///
    /// `NoSuchObject` for an object the store does not hold, `WrongKind` for one of the other kind.
    /// `NotAnObject` for a scalar `value`. `Unsupported` for a field text
    /// the store cannot make, as above, and for a tree nested deeper than
    /// a document may be.
    ///
    /// The provided method writes the tree one object at a time, top down
    /// and in order, with [`Store::put_object`], [`Store::put`],
    /// [`Store::list_insert`], [`Store::list_insert_object`] and the field
    /// text calls; a store with a write of its own for a whole tree answers
    /// here.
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
    ///
    /// The provided method reads the object one key and one element at a
    /// time with [`Store::keys`], [`Store::get`], [`Store::list_ids`] and
    /// [`Store::text_object_read`]; a store with a read of its own for a
    /// whole object answers here.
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
    /// put in right after it counts after it. Undo puts a deleted item
    /// back there.
    ///
    /// The provided method finds live elements only and answers
    /// `InvalidCursor` for a deleted one; Undo then puts a deleted item
    /// back before the item that followed it. A store that keeps its
    /// deleted list elements answers for them.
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
    /// by character as the sequence does. What a node's caption or a
    /// document's title is kept in. The only way to make a text object
    /// anywhere but the root; [`Store::put_object`] with `Kind::Text` keeps
    /// refusing a second sequence.
    ///
    /// The new text reads back through the ordinary object reads:
    /// [`Store::get`] answers `Entry::Object(id, Kind::Text)` at the key,
    /// [`Store::object_kind`] `Kind::Text`, [`Store::path_of`] its path, and
    /// [`Store::hydrate`] of the map holding it a [`Value::Text`]. A text
    /// at a key of the root is the sequence; under any other map, a field
    /// text: a store tells the two apart by where they sit, so a field text
    /// another writer of the store's own format made reads the same.
    ///
    /// Two replicas that each create a text at one key may keep only one
    /// (a store whose maps are last-writer-wins drops the other with what
    /// was typed in it), so a caller makes a field's text in the same change
    /// as the map holding it, never on its first edit.
    ///
    /// Default: `Unsupported`, without the [`Capabilities::field_texts`]
    /// capability.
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
    /// store issued). Logged, while logging is on, as a
    /// [`PatchAction::DeleteSeq`](crate::store::PatchAction::DeleteSeq) and
    /// a [`PatchAction::SpliceText`](crate::store::PatchAction::SpliceText)
    /// with no marks on the field text's object, in its own positions; an
    /// `abandon` takes it back as it takes back any op.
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
    /// A cursor naming an element of anything else (the sequence, another
    /// field text, a list) or of nothing is `InvalidCursor`: never a panic
    /// and never a place in another text. Ids a caller held from before a
    /// move, a paste or a merge reach here, so the check is the store's.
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
    /// The provided method reads the element with
    /// [`Store::element_at`].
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
    /// On a deleted element an `After` cursor answers the next survivor
    /// (or the length), and whether text typed at the deleted element's
    /// place since counts before it or after it is store-defined; a
    /// `Before` cursor's answer is store-defined. `InvalidCursor` for an
    /// element this store never issued.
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
    ///
    /// A version means something to the store that handed it out and to
    /// copies made from it ([`ReplicatedStore::fork`], [`Store::clone_with_new_actor`]):
    /// a copy's version is its original's until either commits (a caller
    /// that copies a document to try an edit compares them), and the
    /// `_at_version` reads take it back only there. Compared anywhere else
    /// (another replica, a store loaded from a save) it means nothing, and
    /// it is not promised to survive `save` and a load. So a store may
    /// hand out a small handle and keep what it names itself; Automerge's
    /// heads happen to mean more.
    fn version(&mut self) -> Version;

    /// This replica's actor: the string a fork or a clone gets a new one
    /// of, and the part of an id that tells replicas apart.
    fn actor(&self) -> String;

    /// Close the open transaction (the ops since the last commit or
    /// abandon) as one change. Nothing open is fine. Logging, if it is
    /// on, goes on.
    ///
    /// A transaction is this store's unit of history (a version, an undo
    /// entry above it), not a promise of isolation: a store may make ops
    /// visible to other replicas (through a sync provider, or a `merge`
    /// on the other side) before `commit`, one socket call at a time.
    /// Automerge sends a change per commit; a Yjs store, whose own
    /// transactions cannot span socket calls, sends each call as it
    /// happens unless it holds its updates back until `commit`.
    fn commit(&mut self);

    /// Undo every op since the last commit, drop everything logged since
    /// [`Store::begin_log`] (the patches of ops committed while logging
    /// too, so a reader that mirrored them reads the store again), and
    /// stop logging.
    ///
    /// Afterwards the store reads as the last commit left it: content,
    /// marks, maps and lists, and [`Store::version`]. Identity is less
    /// certain: an element or object the transaction deleted may come
    /// back as a copy under a new id (a store that cannot undelete puts
    /// it back by inserting it again), so its old id, and a cursor on it,
    /// then resolve as a deleted one's do, and ids the caller holds for
    /// what the transaction deleted must be read again. Ids of what the
    /// transaction did not delete are kept, and what it created is gone.
    /// On a store whose ops reach replicas before `commit` (see there),
    /// replicas see the abandoned ops and then their undoing.
    ///
    /// Answers what came back under a new id: for each element or object
    /// the transaction deleted and the store put back as a copy, the old
    /// id and the copy's ([`Replaced`](crate::store::Replaced)), so a
    /// caller holding the old ids can follow them. A store that keeps
    /// every id (the in-memory store, Automerge) answers nothing. One that
    /// copies reports every copy it made; that may include something the
    /// transaction itself made and then deleted, whose copy is gone again
    /// by the end.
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
    ///
    /// What a reader may rely on: each object's patches are in running
    /// coordinates (every index is valid in the state that object's
    /// earlier patches left); every patch names its `obj` and `path`; and
    /// the patches, applied in the order given, reproduce what the store
    /// now reads, but for one thing: an inserted marker's own marks (an
    /// [`PatchAction::Insert`](crate::store::PatchAction::Insert) carries
    /// none), which a reader that keeps them reads back with
    /// [`Store::marks_at`]. Not promised: one patch per op, op order
    /// across objects, or a patch for ops that cancel out (an insert and
    /// a delete of the same element within one log). A store may merge
    /// and regroup. The
    /// indices inside a patch's `path` are informational and may be taken
    /// at any point of the log (a marker's place when the patch was made
    /// or when the log was taken): route on the path's objects.
    ///
    /// **After a merge** a store that cannot say what changed may answer
    /// [`PatchAction::Reset`](crate::store::PatchAction::Reset) alone, and the
    /// reader re-reads everything. Only for a log that took a
    /// [`ReplicatedStore::merge`]: a log of this store's own ops is always
    /// described op by op, so a reader never pays a whole re-read for a
    /// keystroke.
    ///
    /// A log that took a merge also names each map key the merged changes
    /// wrote and then removed: a
    /// [`PatchAction::DeleteMap`](crate::store::PatchAction::DeleteMap) of
    /// a key the map did not hold before the merge either. The merge left
    /// that key as it was, but a reader that keeps track of what others
    /// wrote learns that someone wrote it, and removed it, since.
    fn take_patches(&mut self) -> Vec<Patch>;

    /// What this store supports beyond the basics.
    fn capabilities(&self) -> Capabilities;

    /// Give every change committed from now on `context`, until it is set
    /// again; `None` gives them nothing. A store that keeps a record with
    /// each change (Automerge's commit message and time) writes it there,
    /// on the changes it commits on its own (when it reads its version,
    /// saves or starts its patch log) as on those [`Store::commit`]
    /// closes. Ops still open when it is called are committed first, under
    /// the context they were made in.
    ///
    /// A store that keeps no record ignores it: the default does nothing.
    fn set_commit_context(&mut self, context: Option<&ChangeContext>) {
        let _ = context;
    }

    /// Record `author` as the author of every change this store makes
    /// from now on, in the store's own format, where it keeps one
    /// (Automerge's author); `None` records none. Ops still open are
    /// committed first. A store that records an author gives this replica
    /// a fresh actor, so no actor is shared between two authors.
    ///
    /// A store that records no author ignores it: the default does
    /// nothing.
    fn set_store_author(&mut self, author: Option<&[u8]>) {
        let _ = author;
    }

    /// An independent copy with a new actor and everything this store
    /// holds: the same content, a different [`Store::actor`], and edits
    /// on either leave the other alone. Every store can do this.
    ///
    /// Defined between transactions only: call it with nothing open (after
    /// a `commit`). What a copy made mid-transaction holds, and whether it
    /// can still `abandon` the ops before the copy, is store-defined.
    fn clone_with_new_actor(&self) -> Box<dyn Store>;

    /// Which capability trait this store implements beyond this one, as a
    /// [`Tier`]: how a document reaches its persistent form and its
    /// replicas. The default is [`Tier::Memory`]: nothing saved, no
    /// replicas. A store that implements [`PersistentStore`],
    /// [`ReplicatedStore`] or [`BackgroundMergeStore`] answers itself
    /// under the highest of them, and its [`Capabilities`] say the same.
    fn tier(&mut self) -> Tier<'_> {
        Tier::Memory
    }
}

/// Which capability trait a store implements beyond [`Store`]
/// ([`Store::tier`]). Each tier is the store's side of the backend trait
/// of the same name ([`crate::adapter::store::Persistent`],
/// [`crate::document::Replicated`],
/// [`crate::adapter::store::BackgroundMerge`]): a backend with one makes
/// stores of that tier or a higher one.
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
    /// somewhere else too and passes on only what is new. Empty when
    /// nothing was committed since. `Unsupported` on a store that cannot
    /// say (the default): one whose [`Capabilities::delivery`] is not
    /// [`Delivery::Changes`].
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
    /// as [`ReplicatedStore::merge`] takes a replica's. A change already
    /// held changes nothing, and one whose dependencies have not arrived
    /// waits until they do. `Unsupported` on a store that cannot (the
    /// default): one whose [`Capabilities::delivery`] is not
    /// [`Delivery::Changes`].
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
    /// [`PersistentStore::save`]. The store reads the whole packet before
    /// it takes anything, and refuses one it cannot read in full: then
    /// nothing changes. A unit already held changes nothing, and one whose
    /// dependencies have not arrived waits until they do
    /// ([`ReplicatedStore::waiting`]). A patch log open across the call
    /// describes what changed, as for [`ReplicatedStore::merge`].
    ///
    /// # Errors
    ///
    /// `InvalidData` for bytes the store cannot read in full, `Mismatch`
    /// for another document's.
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt>;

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
    /// transaction first. For a host whose editor runs on a thread that
    /// must not wait, over a store whose merge is slow (Automerge applies
    /// changes in time that grows with the document): the copy is cheap to
    /// take, the merge runs elsewhere, and
    /// [`BackgroundMergeStore::attach`] puts the merged copy in this
    /// store's place.
    ///
    /// # Errors
    ///
    /// The store's own refusals.
    fn detach(&mut self) -> Result<Box<dyn Detached>>;

    /// Put back a copy [`BackgroundMergeStore::detach`] made, with the
    /// changes merged into it since: this store then holds what it would
    /// hold had it taken those changes with
    /// [`ReplicatedStore::merge_saved`], and a patch log open across the
    /// call describes them. The copy must be of this store, and this store
    /// must not have changed since it was made ([`Detached::base`] is
    /// still its version): `Mismatch` otherwise, and nothing changes.
    ///
    /// A change this store took in after the copy was made and still holds
    /// back, waiting for its dependencies, changes no version, so it does
    /// not stop the attach. The store must not drop it: it still waits
    /// after the attach, as it would have without the copy.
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
