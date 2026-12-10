//! A document store on Yrs, the Rust port of Yjs: [`YrsStore`], behind
//! the `yrs` feature (off by default).
//!
//! **The Yrs store is experimental.** We built it to prove Proseframe
//! really works with a document store it was not shaped around, as the
//! store socket ([`crate::store::Store`]) promises, but the core team
//! doesn't actively develop it. Contributors are welcome to take it on.
//! It passes the store conformance kit (`store::testing`) and
//! the model, engine and view test suites run on it
//! (`PROSEFRAME_STORE=yrs`).
//!
//! It keeps Proseframe's own document layout in Yrs (below); it does not
//! read or write the `XmlFragment` documents y-prosemirror makes. What it
//! costs next to Automerge: a save is several times larger (deleted
//! content is kept for the history reads, and each mark is a format item
//! holding a map); a merge that meets concurrent edits or marks walks
//! the whole text once (Yrs's delta); typing costs a Yrs position lookup
//! that walks the text from its start; and `abandon` puts back what the
//! transaction deleted as copies under new ids (see Transactions). Yrs
//! 0.28's text removal drops the marks of a block marker when text
//! before it is deleted with a format in force, so the store deletes
//! text by its items' ids instead.
//!
//! The rest of this header says how the store is built.
//!
//! # Layout in Yrs
//!
//! The socket's root map is a Yrs root map named `root`. Maps and lists
//! under it are nested `Y.Map` / `Y.Array` types; the one sequence is a
//! nested `Y.Text` (at `content` in a model's layout). A block marker is
//! a `Y.Map` embedded in the text (one position, as in Yjs). Scalars are
//! Yjs `Any` values, with the ones Yjs cannot carry faithfully (big
//! `Int`, `Uint`, `Counter`, `Timestamp`) tagged (`convert`).
//!
//! # Ids
//!
//! A Yjs item id is `(client, clock)`, one clock per UTF-16 unit of text
//! (and per format item). A character's id is the id of its first UTF-16
//! unit, written `clock@client`; a marker's and every object's id is the
//! id of the item that holds its type. The actor is the client id. Yrs
//! keeps its items private, so ids are read the only public way that
//! gives them per item: `diff_range` against an empty snapshot, which
//! reports every visible item as "added" with its id.
//!
//! # Positions
//!
//! Yrs counts text in UTF-16 units (`OffsetKind::Utf16`; it has no code
//! point mode). The adapter keeps a cache of the sequence (element id,
//! character or marker, marks, UTF-16 widths; `seq`) and converts
//! every position through it. The adapter's own writes update the cache
//! in place: an insert learns its item's id from the transaction (the
//! client's clock before it, or one Yrs position lookup when Yrs also
//! wrote format items) and splices; a delete removes a range; a format
//! sets one mark name over a range. A merge splices the cache from
//! Yrs's events (`merge`); a load and an abandon that had something to
//! put back read the whole cache again (one with nothing written since
//! the last commit reads nothing).
//! In test builds (`cfg(test)` or the `testing` feature),
//! `set_cache_check` (or `YRS_CHECK_CACHE=1`) compares the cache with a
//! full read after every write.
//!
//! List element ids are kept the same way, per list, built on first read
//! and updated by the adapter's list writes.
//!
//! # Marks
//!
//! A mark is a Yjs format attribute whose value carries the mark's value
//! (or a clearing) *and* the expansion of the call that set it. Yjs
//! formatting has neither expansion nor a clearing distinct from absence,
//! so text inserted is given its marks explicitly
//! (`insert_with_attributes`) by the socket's neighbor rule, computed
//! here from the cache, as the in-memory store computes it.
//!
//! # Transactions
//!
//! A Yrs `TransactionMut` borrows the document, so every socket call is
//! its own Yrs transaction; the socket's transaction is the adapter's:
//! a journal of inverse edits for `abandon` and a dirty flag for the
//! version. Yjs cannot roll back: `abandon` applies the inverse edits as
//! new Yjs ops, so restored content has **new ids**, and `abandon`
//! answers each old id with its copy's ([`crate::store::Replaced`]); a
//! replica sees the abandoned ops and then their undoing. A version is a
//! 16-byte handle made at each commit that did something
//! (`versions`), so an abandoned transaction does not move it even
//! though Yjs saw ops; the snapshot it names (state vector plus the
//! deletes made up to it) stays inside the store.
//!
//! # Field texts
//!
//! A field text ([`Store::text_object_create`]) is a `Y.Text` nested in a
//! side object's `Y.Map`, as another Yjs client would keep a caption. Its
//! characters' ids are read as the sequence's are, from `diff_range`
//! against an empty snapshot (one walk of the field, which is short); its
//! positions are code points, converted against its string, and a cursor
//! resolves through Yjs's relative positions, refused unless it lands in
//! the field's own branch. A merge describes each text object that
//! changed on its own: the sequence as above, a field text from a diff of
//! the field between the snapshots before and after the update.
//!
//! # History
//!
//! The document is made with `skip_gc`, so deleted items keep their
//! content and a version (a snapshot) can be read back: the `history`
//! capability is claimed.

#![forbid(unsafe_code)]

mod convert;
mod diff;
mod merge;
mod sealed;
mod seq;
mod update;
mod versions;

use std::any::Any as StdAny;
use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::store::socket::{PersistentStore, ReplicatedStore, Tier};
use crate::store::{
    At, Capabilities, Cursor, Delivery, Element, ElementId, Entry, Expand, Kind, Map, MarkSet,
    ObjectId, Patch, PatchAction, PathKey, Receipt, Replaced, Result, Scalar, Segment, Side, Store,
    StoreError, Value, Version,
};
use yrs::block::{EmbedPrelim, ItemContent, Prelim};
use yrs::branch::{Branch, BranchPtr};
use yrs::encoding::write::Write as _;
use yrs::types::Attrs;
use yrs::types::text::YChange;
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::{Encode, Encoder, EncoderV1};
use yrs::{
    Any, Array, ArrayPrelim, ArrayRef, Assoc, BranchID, ClientID, Doc, GetString, ID, IdSet,
    IndexScope, IndexedSequence, Map as _, MapPrelim, MapRef, OffsetKind, Options, Out, ReadTxn,
    Snapshot, StateVector, StickyIndex, Text, TextPrelim, TextRef, Transact, TransactionMut,
    Update,
};

use crate::store::common::{self, ElemKind, StoredMark};
use convert::{MarkVal, Marks, any_to_mark, any_to_scalar, id_str, mark_to_any, parse_id};
use seq::{Elem, Seq};
use versions::Versions;

const ROOT_NAME: &str = "root";
const OBJECT_REPLACEMENT: char = '\u{fffc}';
const CONTENT: &str = "content";

#[cfg(any(test, feature = "testing"))]
static CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn on (or off) the check that compares the incremental caches (the
/// sequence and the list ids) with a full read after every write, and
/// panics on the first difference. Slow: O(document) per write. Setting
/// `YRS_CHECK_CACHE` in the environment turns it on too. Test builds
/// only (`cfg(test)` or the `testing` feature).
#[cfg(any(test, feature = "testing"))]
pub fn set_cache_check(on: bool) {
    CHECK.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(any(test, feature = "testing"))]
fn check_on() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    CHECK.load(std::sync::atomic::Ordering::Relaxed)
        || *ENV.get_or_init(|| std::env::var_os("YRS_CHECK_CACHE").is_some())
}

fn neighbors(seq: &Seq, pos: usize) -> (Option<Arc<Marks>>, Option<Arc<Marks>>) {
    let left = pos
        .checked_sub(1)
        .and_then(|p| seq.get(p))
        .map(|e| Arc::clone(&e.marks));
    let right = seq.get(pos).map(|e| Arc::clone(&e.marks));
    (left, right)
}

fn inherited_at(seq: &Seq, pos: usize) -> Marks {
    let (left, right) = neighbors(seq, pos);
    common::inherited(left.as_deref(), right.as_deref())
}

impl StoredMark for MarkVal {
    fn same_value(&self, other: &Self) -> bool {
        self.value == other.value
    }

    fn expand(&self) -> Expand {
        self.expand
    }
}

fn attrs_exact(seq: &Seq, pos: usize, marks: &Marks) -> Attrs {
    let mut attrs = Attrs::new();
    let (left, right) = neighbors(seq, pos);
    for m in [left, right].into_iter().flatten() {
        for name in m.keys() {
            attrs.insert(Arc::from(name.as_str()), Any::Null);
        }
    }
    for (name, m) in marks {
        attrs.insert(Arc::from(name.as_str()), mark_to_any(m));
    }
    attrs
}

#[derive(Clone, Debug)]
enum Saved {
    Scalar(Scalar),
    Map(ObjectId, Vec<(String, Saved)>),
    List(ObjectId, Vec<(Option<ID>, Saved)>),
    Text,
    Field(ObjectId, Vec<(char, ID)>),
}

#[derive(Clone, Debug)]
enum SavedElem {
    Char(char, Arc<Marks>, ID),
    Block(ObjectId, Vec<(String, Saved)>, Arc<Marks>),
}

#[derive(Default)]
struct Restored {
    objects: HashMap<ObjectId, ObjectId>,
    replaced: Vec<Replaced>,
}

impl Restored {
    fn object(&mut self, old: &ObjectId, new: &ObjectId) {
        self.objects.insert(old.clone(), new.clone());
        self.replaced.push(Replaced::Object {
            old: old.clone(),
            new: new.clone(),
        });
    }

    fn element(&mut self, old: ID, new: &ElementId) {
        self.replaced.push(Replaced::Element {
            old: ElementId::from(id_str(&old)),
            new: new.clone(),
        });
    }

    fn follow(&self, id: &ObjectId) -> ObjectId {
        let mut cur = id.clone();
        while let Some(next) = self.objects.get(&cur) {
            cur = next.clone();
        }
        cur
    }
}

#[derive(Clone, Debug)]
enum Inverse {
    Remove {
        pos: usize,
        len: usize,
    },
    Reinsert {
        pos: usize,
        elems: Vec<SavedElem>,
    },
    Reformat {
        pos: usize,
        name: String,
        prev: Vec<Option<MarkVal>>,
    },
    RestoreKey {
        obj: ObjectId,
        key: String,
        prev: Option<Saved>,
    },
    ListRemove {
        obj: ObjectId,
        index: usize,
    },
    ListReinsert {
        obj: ObjectId,
        index: usize,
        item: Saved,
        old: Option<ID>,
    },
    FieldSplice {
        text: ObjectId,
        at: usize,
        inserted: usize,
        removed: Vec<(char, ID)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum Parent {
    Map(ObjectId, String),
    List(ObjectId),
    Content,
}

struct MarkerPrelim;

impl Prelim for MarkerPrelim {
    type Return = MapRef;

    fn into_content(self, txn: &mut TransactionMut) -> (ItemContent, Option<Self>) {
        let (content, rest) = MapPrelim::default().into_content(txn);
        (content, rest.map(|_| MarkerPrelim))
    }

    fn integrate(self, txn: &mut TransactionMut, inner_ref: BranchPtr) {
        MapPrelim::default().integrate(txn, inner_ref)
    }
}

impl From<MarkerPrelim> for EmbedPrelim<MarkerPrelim> {
    fn from(m: MarkerPrelim) -> Self {
        EmbedPrelim::Shared(m)
    }
}

fn fresh_client() -> u64 {
    (common::fresh_seed() & 0xffff_ffff).max(1)
}

fn make_doc(client: u64) -> Doc {
    Doc::with_options(Options {
        client_id: ClientID::new(client),
        offset_kind: OffsetKind::Utf16,
        skip_gc: true,
        cleanup_formatting: false,
        ..Options::default()
    })
}

fn obj_id_of(branch: &Branch) -> ObjectId {
    match branch.id() {
        BranchID::Nested(id) => ObjectId::from(id_str(&id)),
        BranchID::Root(_) => ObjectId::root(),
    }
}

fn entry_of(out: &Out) -> Entry {
    match out {
        Out::Any(a) => Entry::Scalar(any_to_scalar(a)),
        Out::YMap(m) => Entry::Object(obj_id_of(m.as_ref()), Kind::Map),
        Out::YArray(a) => Entry::Object(obj_id_of(a.as_ref()), Kind::List),
        Out::YText(t) => Entry::Object(obj_id_of(t.as_ref()), Kind::Text),
        other => Entry::Scalar(Scalar::Str(format!("{other:?}"))),
    }
}

fn list_write_index(arr: &ArrayRef, len: usize, index: usize) -> Result<usize> {
    if index <= len {
        Ok(index)
    } else if arr.as_ref().is_deleted() {
        Ok(len)
    } else {
        Err(StoreError::InvalidIndex(index))
    }
}

fn utf16_at(s: &str, at: usize) -> u32 {
    s.chars().take(at).map(|c| c.len_utf16() as u32).sum()
}

fn code_points_at(s: &str, units: u32) -> usize {
    let mut seen = 0u32;
    for (k, c) in s.chars().enumerate() {
        if seen >= units {
            return k;
        }
        seen += c.len_utf16() as u32;
    }
    s.chars().count()
}

fn yerr(e: impl std::fmt::Display) -> StoreError {
    StoreError::Invariant(format!("yrs refused: {e}"))
}

/// A [`Store`] over a Yrs document. See the crate docs.
#[derive(Debug)]
pub struct YrsStore {
    doc: Doc,
    root: MapRef,
    seq: Option<TextRef>,
    cache: RefCell<Option<Seq>>,
    lists: RefCell<HashMap<ObjectId, Vec<ID>>>,
    parents: HashMap<ObjectId, Parent>,
    versions: Versions,
    dirty: bool,
    journal: Vec<Inverse>,
    replaying: bool,
    logging: bool,
    reset: bool,
    patches: Vec<Patch>,
    #[cfg(test)]
    last_merge: &'static str,
}

impl YrsStore {
    fn list_delete(&mut self, obj: &ObjectId, index: usize) -> Result<()> {
        let arr = self.array_ref(obj)?;
        let out = {
            let txn = self.doc.transact();
            arr.get(&txn, index as u32)
        };
        let Some(out) = out else {
            if arr.as_ref().is_deleted() {
                return Ok(());
            }
            return Err(StoreError::InvalidIndex(index));
        };
        let item = self.save_out(&out);
        let old = if self.replaying {
            None
        } else {
            self.with_list_ids(obj, &arr, |ids| ids.get(index).copied())
        };
        let len = arr.len(&self.doc.transact()) as usize;
        self.write(|txn| arr.remove(txn, index as u32));
        self.list_deleted(obj, &arr, len, index);
        self.touch(Inverse::ListReinsert {
            obj: obj.clone(),
            index,
            item,
            old,
        });
        self.emit(obj, PatchAction::DeleteSeq { index, len: 1 });
        Ok(())
    }
}

impl Default for YrsStore {
    fn default() -> Self {
        YrsStore::new()
    }
}

fn fresh_nonce() -> u64 {
    (fresh_client() << 32) ^ fresh_client()
}

impl YrsStore {
    /// The store's short name, `yrs`.
    pub const NAME: &'static str = "yrs";

    /// An empty document: a root map and no sequence yet.
    pub fn new() -> YrsStore {
        YrsStore::from_doc(make_doc(fresh_client()), None)
    }

    /// A document saved with [`PersistentStore::save`], as a new replica; or a bare
    /// Yjs v1 update from the empty state, as another Yjs writer makes
    /// one.
    ///
    /// Bytes from outside are checked before Yrs reads them, and
    /// `InvalidData` answers bytes that are not such a document: a save
    /// whose checksum does not match (damaged since it was written),
    /// bytes that do not decode, an update whose items do not fit the
    /// types they sit in, or a text holding a string embedded as an
    /// object, which reads the same as typed text. An embed of any other
    /// kind in the text (what other Yjs editors write for an image) reads
    /// as one U+FFFC character.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidData`] for bytes that are not such a document.
    pub fn load(bytes: &[u8]) -> Result<YrsStore> {
        let update = sealed::open(bytes)?;
        let blocks = update::read(update).ok_or_else(|| {
            StoreError::InvalidData("bytes that do not decode as a Yjs update".into())
        })?;
        update::check_shape(&blocks).map_err(StoreError::InvalidData)?;
        let store = YrsStore::from_update(update, fresh_client(), None)?;
        store.check_text_widths()?;
        Ok(store)
    }

    fn from_update(bytes: &[u8], client: u64, versions: Option<Versions>) -> Result<YrsStore> {
        let doc = make_doc(client);
        {
            let update = Update::decode_v1(bytes)
                .map_err(|e| StoreError::InvalidData(format!("not a Yjs update: {e}")))?;
            let mut txn = doc.transact_mut();
            txn.apply_update(update)
                .map_err(|e| StoreError::InvalidData(format!("Yrs refused the update: {e}")))?;
        }
        Ok(YrsStore::from_doc(doc, versions))
    }

    fn check_text_widths(&self) -> Result<()> {
        let Some(text) = &self.seq else {
            return Ok(());
        };
        let yrs_units = text.len(&self.doc.transact());
        let cached = {
            let seq = self.seq_cache();
            seq.u16_at(seq.len())
        };
        if cached != yrs_units {
            return Err(StoreError::InvalidData(
                "the text holds a string embedded as an object".into(),
            ));
        }
        Ok(())
    }

    fn from_doc(doc: Doc, versions: Option<Versions>) -> YrsStore {
        let root = doc.get_or_insert_map(ROOT_NAME);
        let versions = versions.unwrap_or_else(|| {
            let snapshot = doc.transact().snapshot();
            Versions::new(fresh_nonce(), snapshot.state_map, snapshot.delete_set)
        });
        let mut store = YrsStore {
            doc,
            root,
            seq: None,
            cache: RefCell::new(None),
            lists: RefCell::new(HashMap::new()),
            parents: HashMap::new(),
            versions,
            dirty: false,
            journal: Vec::new(),
            replaying: false,
            logging: false,
            reset: false,
            patches: Vec::new(),
            #[cfg(test)]
            last_merge: "",
        };
        store.refresh_seq();
        store.rebuild_parents();
        store
    }

    fn write<R>(&mut self, f: impl FnOnce(&mut TransactionMut) -> R) -> R {
        let mut txn = self.doc.transact_mut();
        let out = f(&mut txn);
        self.versions.note_deletes(txn.delete_set());
        out
    }

    fn client(&self) -> ClientID {
        self.doc.client_id()
    }

    fn refresh_seq(&mut self) {
        self.seq = self.find_seq();
        self.invalidate();
    }

    fn find_seq(&self) -> Option<TextRef> {
        let txn = self.doc.transact();
        let text_at = |key: &str| match self.root.get(&txn, key) {
            Some(Out::YText(t)) => Some(t),
            _ => None,
        };
        let found = text_at(CONTENT).or_else(|| {
            let mut keys: Vec<String> = self.root.keys(&txn).map(str::to_owned).collect();
            keys.sort();
            keys.iter().find_map(|k| text_at(k))
        });
        drop(txn);
        found
    }

    fn seq_id(&self) -> Option<ObjectId> {
        self.seq.as_ref().map(|t| obj_id_of(t.as_ref()))
    }

    fn invalidate(&self) {
        *self.cache.borrow_mut() = None;
        self.lists.borrow_mut().clear();
    }

    fn seq_cache(&self) -> Ref<'_, Seq> {
        if self.cache.borrow().is_none() {
            let s = self.build_seq();
            *self.cache.borrow_mut() = Some(s);
        }
        Ref::map(self.cache.borrow(), |c| c.as_ref().expect("just built"))
    }

    fn seq_mut(&mut self) -> &mut Seq {
        if self.cache.get_mut().is_none() {
            let s = self.build_seq();
            *self.cache.get_mut() = Some(s);
        }
        self.cache.get_mut().as_mut().expect("just built")
    }

    #[cfg(any(test, feature = "testing"))]
    fn check_seq(&self, after: &str) {
        if !check_on() {
            return;
        }
        let Some(cached) = self.cache.borrow().as_ref().map(|s| s.clone()) else {
            return;
        };
        let full = self.build_seq();
        if let Some(diff) = cached.first_difference(&full) {
            panic!("yrs sequence cache out of step after {after}: {diff}");
        }
    }

    #[cfg(any(test, feature = "testing"))]
    fn check_indexes(&self, after: &str) {
        if !check_on() {
            return;
        }
        let mut found = Vec::new();
        self.walk_parents(&ObjectId::root(), &mut found);
        let markers: Vec<ObjectId> = self
            .seq_cache()
            .iter()
            .filter_map(|e| match &e.kind {
                ElemKind::Block(id) => Some(id.clone()),
                ElemKind::Char(_) => None,
            })
            .collect();
        for id in markers {
            found.push((id.clone(), Parent::Content));
            self.walk_parents(&id, &mut found);
        }
        for (id, parent) in found {
            let kept = self.parents.get(&id);
            assert_eq!(
                kept,
                Some(&parent),
                "yrs parent index out of step after {after} for {id}"
            );
        }
        let all = self.doc.transact().snapshot().delete_set;
        let noted = self.versions.deleted();
        assert!(
            merge::covers(&all, noted) && merge::covers(noted, &all),
            "yrs delete set out of step after {after}"
        );
        let kept: Vec<ObjectId> = self.lists.borrow().keys().cloned().collect();
        for obj in kept {
            if let Ok(arr) = self.array_ref(&obj)
                && !arr.as_ref().is_deleted()
            {
                self.check_list(&obj, &arr, after);
            }
        }
    }

    fn build_seq(&self) -> Seq {
        let Some(text) = &self.seq else {
            return Seq::default();
        };
        let mut txn = self.doc.transact_mut();
        let now = txn.snapshot();
        let diffs = text.diff_range(
            &mut txn,
            Some(&now),
            Some(&Snapshot::default()),
            YChange::identity,
        );
        drop(txn);
        let mut elems = Vec::new();
        let mut at = 0u32;
        for d in diffs {
            let marks: Arc<Marks> = Arc::new(
                d.attributes
                    .map(|a| {
                        a.iter()
                            .map(|(k, v)| (k.to_string(), any_to_mark(v)))
                            .collect()
                    })
                    .unwrap_or_default(),
            );
            match (&d.insert, d.ychange.as_ref()) {
                (Out::Any(Any::String(s)), Some(change)) => {
                    let base = change.id;
                    let mut off = 0u32;
                    for c in s.chars() {
                        elems.push(Elem {
                            id: ID::new(base.client, base.clock + off),
                            kind: ElemKind::Char(c),
                            marks: Arc::clone(&marks),
                        });
                        off += c.len_utf16() as u32;
                    }
                    at += off;
                }
                (Out::YMap(m), _) => {
                    if let BranchID::Nested(id) = m.as_ref().id() {
                        elems.push(Elem {
                            id,
                            kind: ElemKind::Block(ObjectId::from(id_str(&id))),
                            marks,
                        });
                    }
                    at += 1;
                }
                _ => {
                    let id = text
                        .sticky_index(&self.doc.transact(), at, Assoc::After)
                        .and_then(|s| s.id().copied());
                    if let Some(id) = id {
                        elems.push(Elem {
                            id,
                            kind: ElemKind::Char(OBJECT_REPLACEMENT),
                            marks,
                        });
                    }
                    at += 1;
                }
            }
        }
        Seq::from_elems(elems)
    }

    fn all_ids(&self) -> Vec<ID> {
        let Some(text) = &self.seq else {
            return Vec::new();
        };
        let mut txn = self.doc.transact_mut();
        let all = convert::everything(txn.state_vector());
        let diffs = text.diff_range(
            &mut txn,
            Some(&all),
            Some(&Snapshot::default()),
            YChange::identity,
        );
        drop(txn);
        let mut out = Vec::new();
        for d in diffs {
            match (&d.insert, d.ychange.as_ref()) {
                (Out::Any(Any::String(s)), Some(change)) => {
                    let base = change.id;
                    let mut off = 0u32;
                    for c in s.chars() {
                        out.push(ID::new(base.client, base.clock + off));
                        off += c.len_utf16() as u32;
                    }
                }
                (Out::YMap(m), _) => {
                    if let BranchID::Nested(id) = m.as_ref().id() {
                        out.push(id);
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn branch_of(&self, obj: &ObjectId) -> Option<BranchPtr> {
        if obj.is_root() {
            return Some(BranchPtr::from(self.root.as_ref()));
        }
        let id = parse_id(obj.as_str())?;
        let txn = self.doc.transact();
        let off = StickyIndex::new(IndexScope::Nested(id), Assoc::After).get_offset(&txn)?;
        drop(txn);
        match off.branch.id() {
            BranchID::Nested(b) if b == id => Some(off.branch),
            _ => None,
        }
    }

    fn map_ref(&self, obj: &ObjectId) -> Result<MapRef> {
        let b = self
            .branch_of(obj)
            .ok_or_else(|| StoreError::NoSuchObject(obj.clone()))?;
        match convert::kind(b.type_ref()) {
            Some(Kind::Map) => Ok(MapRef::from(b)),
            _ => Err(StoreError::WrongKind(obj.clone())),
        }
    }

    fn array_ref(&self, obj: &ObjectId) -> Result<ArrayRef> {
        let b = self
            .branch_of(obj)
            .ok_or_else(|| StoreError::NoSuchObject(obj.clone()))?;
        match convert::kind(b.type_ref()) {
            Some(Kind::List) => Ok(ArrayRef::from(b)),
            _ => Err(StoreError::WrongKind(obj.clone())),
        }
    }

    fn seq_ref(&self) -> Result<TextRef> {
        self.seq.clone().ok_or(StoreError::Unsupported(
            "the document has no text sequence yet",
        ))
    }

    fn touch(&mut self, inverse: Inverse) {
        self.dirty = true;
        if !self.replaying {
            self.journal.push(inverse);
        }
    }

    fn emit(&mut self, obj: &ObjectId, action: PatchAction) {
        if self.logging && !self.replaying && !self.reset {
            let patch = common::patch_at(self, obj, action);
            self.patches.push(patch);
        }
    }

    fn save_out(&self, out: &Out) -> Saved {
        match out {
            Out::YMap(m) => {
                let txn = self.doc.transact();
                let entries: Vec<(String, Out)> =
                    m.iter(&txn).map(|(k, v)| (k.to_owned(), v)).collect();
                drop(txn);
                Saved::Map(
                    obj_id_of(m.as_ref()),
                    entries
                        .iter()
                        .map(|(k, v)| (k.clone(), self.save_out(v)))
                        .collect(),
                )
            }
            Out::YArray(a) => {
                let txn = self.doc.transact();
                let items: Vec<Out> = a.iter(&txn).collect();
                drop(txn);
                let id = obj_id_of(a.as_ref());
                let ids = self.with_list_ids(&id, a, <[ID]>::to_vec);
                Saved::List(
                    id,
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, v)| (ids.get(i).copied(), self.save_out(v)))
                        .collect(),
                )
            }
            Out::YText(t) if !self.is_seq(t) => {
                Saved::Field(obj_id_of(t.as_ref()), self.field_elems(t))
            }
            Out::YText(_) => Saved::Text,
            Out::Any(a) => Saved::Scalar(any_to_scalar(a)),
            other => Saved::Scalar(Scalar::Str(format!("{other:?}"))),
        }
    }

    fn is_seq(&self, t: &TextRef) -> bool {
        self.seq_id().as_ref() == Some(&obj_id_of(t.as_ref()))
    }

    fn field_ref(&self, text: &ObjectId) -> Result<TextRef> {
        let b = self
            .branch_of(text)
            .ok_or_else(|| StoreError::NoSuchObject(text.clone()))?;
        match convert::kind(b.type_ref()) {
            Some(Kind::Text) if self.seq_id().as_ref() != Some(text) => Ok(TextRef::from(b)),
            _ => Err(StoreError::WrongKind(text.clone())),
        }
    }

    fn snapshot_now(&self) -> Snapshot {
        let sv = self.doc.transact().state_vector();
        Snapshot::new(sv, self.versions.deleted().clone())
    }

    fn field_elems(&self, t: &TextRef) -> Vec<(char, ID)> {
        let now = self.snapshot_now();
        let mut txn = self.doc.transact_mut();
        let diffs = t.diff_range(
            &mut txn,
            Some(&now),
            Some(&Snapshot::default()),
            YChange::identity,
        );
        drop(txn);
        let mut out = Vec::new();
        for d in diffs {
            if let (Out::Any(Any::String(s)), Some(change)) = (&d.insert, d.ychange.as_ref()) {
                let mut off = 0u32;
                for c in s.chars() {
                    out.push((c, ID::new(change.id.client, change.id.clock + off)));
                    off += c.len_utf16() as u32;
                }
            }
        }
        out
    }

    fn raw_field_splice(
        &mut self,
        t: &TextRef,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<Vec<ID>> {
        let before = t.get_string(&self.doc.transact());
        let from = utf16_at(&before, at);
        let to = utf16_at(&before, at + delete);
        let client = self.client();
        let width = insert.encode_utf16().count() as u32;
        let base = self.write(|txn| {
            if to > from {
                t.remove_range(txn, from, to - from);
            }
            if insert.is_empty() {
                return None;
            }
            let start = txn.state_vector().get(&client);
            t.insert(txn, from, insert);
            let end = txn.state_vector().get(&client);
            (end - start == width).then(|| ID::new(client, start))
        });
        if insert.is_empty() {
            return Ok(Vec::new());
        }
        let n = insert.chars().count();
        Ok(match base {
            Some(base) => {
                let mut clock = base.clock;
                insert
                    .chars()
                    .map(|c| {
                        let id = ID::new(client, clock);
                        clock += c.len_utf16() as u32;
                        id
                    })
                    .collect()
            }
            None => self.field_elems(t)[at..at + n]
                .iter()
                .map(|(_, id)| *id)
                .collect(),
        })
    }

    fn saved_marker(&self, id: &ObjectId) -> Vec<(String, Saved)> {
        match self.map_ref(id) {
            Ok(m) => match self.save_out(&Out::YMap(m)) {
                Saved::Map(_, entries) => entries,
                _ => Vec::new(),
            },
            Err(_) => Vec::new(),
        }
    }

    fn rebuild_parents(&mut self) {
        let mut found = Vec::new();
        let root = ObjectId::root();
        self.walk_parents(&root, &mut found);
        let markers: Vec<ObjectId> = self
            .seq_cache()
            .iter()
            .filter_map(|e| match &e.kind {
                ElemKind::Block(id) => Some(id.clone()),
                ElemKind::Char(_) => None,
            })
            .collect();
        for id in markers {
            found.push((id.clone(), Parent::Content));
            self.walk_parents(&id, &mut found);
        }
        for (id, p) in found {
            self.parents.insert(id, p);
        }
    }

    fn walk_parents(&self, obj: &ObjectId, found: &mut Vec<(ObjectId, Parent)>) {
        let Some(b) = self.branch_of(obj) else {
            return;
        };
        let txn = self.doc.transact();
        let children: Vec<(Parent, Out)> = match convert::kind(b.type_ref()) {
            Some(Kind::Map) => MapRef::from(b)
                .iter(&txn)
                .map(|(k, v)| (Parent::Map(obj.clone(), k.to_owned()), v))
                .collect(),
            Some(Kind::List) => ArrayRef::from(b)
                .iter(&txn)
                .map(|v| (Parent::List(obj.clone()), v))
                .collect(),
            _ => Vec::new(),
        };
        drop(txn);
        for (p, v) in children {
            if let Entry::Object(id, _) = entry_of(&v) {
                found.push((id.clone(), p));
                self.walk_parents(&id, found);
            }
        }
    }

    fn raw_insert(&mut self, pos: usize, text: &str, marks: &Marks) -> Result<ID> {
        let t = self.seq_ref()?;
        let (attrs, at) = {
            let seq = self.seq_cache();
            (attrs_exact(&seq, pos, marks), seq.u16_at(pos))
        };
        let client = self.client();
        let width = text.encode_utf16().count() as u32;
        let base = self.write(|txn| {
            let before = txn.state_vector().get(&client);
            t.insert_with_attributes(txn, at, text, attrs);
            let after = txn.state_vector().get(&client);
            if after - before == width {
                Some(ID::new(client, before))
            } else {
                t.sticky_index(txn, at, Assoc::After)
                    .and_then(|s| s.id().copied())
                    .filter(|id| {
                        id.client == client && id.clock >= before && id.clock + width <= after
                    })
            }
        });
        let Some(base) = base else {
            self.invalidate();
            let seq = self.seq_cache();
            let landed: String = seq
                .range(pos..pos + text.chars().count())
                .map(|e| match e.kind {
                    ElemKind::Char(c) => c,
                    ElemKind::Block(_) => '\u{fffc}',
                })
                .collect();
            return Err(StoreError::Invariant(format!(
                "inserted {text:?} at {pos}, the sequence reads {landed:?} there"
            )));
        };
        let marks = Arc::new(marks.clone());
        let mut clock = base.clock;
        let elems = text
            .chars()
            .map(|c| {
                let e = Elem {
                    id: ID::new(client, clock),
                    kind: ElemKind::Char(c),
                    marks: Arc::clone(&marks),
                };
                clock += c.len_utf16() as u32;
                e
            })
            .collect();
        self.seq_mut().insert(pos, elems);
        self.check_seq("an insert");
        Ok(base)
    }

    fn raw_insert_marker(&mut self, pos: usize, marks: &Marks) -> Result<ObjectId> {
        let t = self.seq_ref()?;
        let (attrs, at) = {
            let seq = self.seq_cache();
            (attrs_exact(&seq, pos, marks), seq.u16_at(pos))
        };
        let m = self.write(|txn| t.insert_embed_with_attributes(txn, at, MarkerPrelim, attrs));
        let id = match m.as_ref().id() {
            BranchID::Nested(id) => id,
            BranchID::Root(_) => unreachable!("a marker is never a root type"),
        };
        let obj = ObjectId::from(id_str(&id));
        self.seq_mut().insert(
            pos,
            vec![Elem {
                id,
                kind: ElemKind::Block(obj.clone()),
                marks: Arc::new(marks.clone()),
            }],
        );
        self.check_seq("a marker insert");
        self.parents.insert(obj.clone(), Parent::Content);
        Ok(obj)
    }

    fn raw_delete(&mut self, pos: usize, len: usize) -> Result<()> {
        self.seq_ref()?;
        let ids = {
            let seq = self.seq_cache();
            let mut ids = IdSet::new();
            let mut run: Option<(ID, u32)> = None;
            for e in seq.range(pos..pos + len) {
                run = match run {
                    Some((start, n))
                        if start.client == e.id.client && start.clock + n == e.id.clock =>
                    {
                        Some((start, n + e.units()))
                    }
                    Some((start, n)) => {
                        ids.insert(start, n);
                        Some((e.id, e.units()))
                    }
                    None => Some((e.id, e.units())),
                };
            }
            if let Some((start, n)) = run {
                ids.insert(start, n);
            }
            ids
        };
        let mut encoder = EncoderV1::new();
        encoder.write_var(0u32);
        ids.encode(&mut encoder);
        let update = Update::decode_v1(&encoder.to_vec()).map_err(yerr)?;
        let missed = self.write(|txn| {
            txn.apply_update(update)
                .map(|()| ids.diff(txn.delete_set()))
                .map_err(yerr)
        })?;
        if !missed.is_empty() {
            self.invalidate();
            return Err(StoreError::Invariant(format!(
                "deleting {len} elements at {pos} left {missed:?} in place"
            )));
        }
        self.seq_mut().remove(pos..pos + len);
        self.check_seq("a delete");
        Ok(())
    }

    fn raw_format(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<&MarkVal>,
    ) -> Result<()> {
        let t = self.seq_ref()?;
        let (from, to) = {
            let seq = self.seq_cache();
            (seq.u16_at(range.start), seq.u16_at(range.end))
        };
        let mut attrs = Attrs::new();
        attrs.insert(Arc::from(name), value.map(mark_to_any).unwrap_or(Any::Null));
        self.write(|txn| t.format(txn, from, to - from, attrs));
        self.seq_mut().set_mark(range, name, value);
        self.check_seq("a format");
        Ok(())
    }

    fn restore_saved(
        &mut self,
        obj: &ObjectId,
        key: &str,
        saved: &Saved,
        redirect: &mut Restored,
    ) -> Result<()> {
        match saved {
            Saved::Scalar(s) => {
                self.put_any(obj, key, s.clone())?;
                Ok(())
            }
            Saved::Text => {
                if obj.is_root() && self.seq.is_none() {
                    self.put_object(obj, key, Kind::Text)?;
                }
                Ok(())
            }
            Saved::Field(old, chars) => {
                let new = self.text_object_create(obj, key)?;
                redirect.object(old, &new);
                let text: String = chars.iter().map(|(c, _)| c).collect();
                let t = self.field_ref(&new)?;
                let fresh = self.raw_field_splice(&t, 0, 0, &text)?;
                for ((_, old), new) in chars.iter().zip(fresh) {
                    redirect.element(*old, &ElementId::from(id_str(&new)));
                }
                Ok(())
            }
            Saved::Map(old, entries) => {
                let new = self.put_object(obj, key, Kind::Map)?;
                redirect.object(old, &new);
                for (k, v) in entries {
                    self.restore_saved(&new, k, v, redirect)?;
                }
                Ok(())
            }
            Saved::List(old, items) => {
                let new = self.put_object(obj, key, Kind::List)?;
                redirect.object(old, &new);
                for (i, (id, item)) in items.iter().enumerate() {
                    self.restore_item(&new, i, item, *id, redirect)?;
                }
                Ok(())
            }
        }
    }

    fn restore_item(
        &mut self,
        list: &ObjectId,
        index: usize,
        saved: &Saved,
        old: Option<ID>,
        redirect: &mut Restored,
    ) -> Result<()> {
        match saved {
            Saved::Scalar(s) => {
                let new = self.list_insert(list, index, s.clone())?;
                if let Some(old) = old {
                    redirect.element(old, &new);
                }
                Ok(())
            }
            Saved::Map(old, entries) => {
                let new = self.list_insert_object(list, index, Kind::Map)?;
                redirect.object(old, &new);
                for (k, v) in entries {
                    self.restore_saved(&new, k, v, redirect)?;
                }
                Ok(())
            }
            Saved::List(old, items) => {
                let new = self.list_insert_object(list, index, Kind::List)?;
                redirect.object(old, &new);
                for (i, (id, item)) in items.iter().enumerate() {
                    self.restore_item(&new, i, item, *id, redirect)?;
                }
                Ok(())
            }
            Saved::Text | Saved::Field(..) => Ok(()),
        }
    }

    fn apply_inverse(&mut self, inverse: Inverse, redirect: &mut Restored) -> Result<()> {
        match inverse {
            Inverse::Remove { pos, len } => {
                self.raw_delete(pos, len)?;
                Ok(())
            }
            Inverse::Reinsert { pos, elems } => {
                let mut p = pos;
                let mut k = 0;
                while k < elems.len() {
                    match &elems[k] {
                        SavedElem::Char(_, marks, _) => {
                            let mut run = String::new();
                            let mut olds = Vec::new();
                            while let Some(SavedElem::Char(c, m, old)) = elems.get(k) {
                                if m != marks {
                                    break;
                                }
                                run.push(*c);
                                olds.push(*old);
                                k += 1;
                            }
                            let n = run.chars().count();
                            let base = self.raw_insert(p, &run, marks)?;
                            let mut clock = base.clock;
                            for (c, old) in run.chars().zip(olds) {
                                let new = ElementId::from(id_str(&ID::new(base.client, clock)));
                                redirect.element(old, &new);
                                clock += c.len_utf16() as u32;
                            }
                            p += n;
                        }
                        SavedElem::Block(old, entries, marks) => {
                            let new = self.raw_insert_marker(p, marks)?;
                            redirect.object(old, &new);
                            for (key, v) in entries {
                                self.restore_saved(&new, key, v, redirect)?;
                            }
                            p += 1;
                            k += 1;
                        }
                    }
                }
                Ok(())
            }
            Inverse::Reformat { pos, name, prev } => {
                let mut s = 0;
                while s < prev.len() {
                    let mut e = s + 1;
                    while e < prev.len() && prev[e] == prev[s] {
                        e += 1;
                    }
                    self.raw_format(pos + s..pos + e, &name, prev[s].as_ref())?;
                    s = e;
                }
                Ok(())
            }
            Inverse::RestoreKey { obj, key, prev } => {
                let obj = redirect.follow(&obj);
                match prev {
                    None => {
                        self.delete_key(&obj, At::Key(&key))?;
                        Ok(())
                    }
                    Some(saved) => self.restore_saved(&obj, &key, &saved, redirect),
                }
            }
            Inverse::ListRemove { obj, index } => {
                let obj = redirect.follow(&obj);
                self.list_delete(&obj, index)?;
                Ok(())
            }
            Inverse::ListReinsert {
                obj,
                index,
                item,
                old,
            } => {
                let obj = redirect.follow(&obj);
                self.restore_item(&obj, index, &item, old, redirect)
            }
            Inverse::FieldSplice {
                text,
                at,
                inserted,
                removed,
            } => {
                let text = redirect.follow(&text);
                let t = self.field_ref(&text)?;
                let back: String = removed.iter().map(|(c, _)| c).collect();
                let fresh = self.raw_field_splice(&t, at, inserted, &back)?;
                for ((_, old), new) in removed.iter().zip(fresh) {
                    redirect.element(*old, &ElementId::from(id_str(&new)));
                }
                Ok(())
            }
        }
    }

    fn put_any(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        let map = self.map_ref(obj)?;
        let prev = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
        let prev = prev.map(|o| self.save_out(&o));
        let any = convert::scalar_to_any(&value);
        self.write(|txn| {
            map.insert(txn, key, any);
        });
        if obj.is_root() && matches!(prev, Some(Saved::Text)) {
            self.refresh_seq();
        }
        self.touch(Inverse::RestoreKey {
            obj: obj.clone(),
            key: key.to_owned(),
            prev,
        });
        self.emit(
            obj,
            PatchAction::PutMap {
                key: key.to_owned(),
                value: Entry::Scalar(value),
            },
        );
        Ok(())
    }

    fn hydrate_out(&self, out: &Out) -> Result<Value> {
        match out {
            Out::Any(a) => Ok(Value::Scalar(any_to_scalar(a))),
            Out::YMap(m) => self.hydrate(&obj_id_of(m.as_ref())),
            Out::YArray(a) => self.hydrate(&obj_id_of(a.as_ref())),
            Out::YText(t) if !self.is_seq(t) => Ok(Value::Text(t.get_string(&self.doc.transact()))),
            Out::YText(_) => Err(StoreError::Unsupported(
                "hydrating the text sequence; read it with spans()",
            )),
            other => Ok(Value::Scalar(Scalar::Str(format!("{other:?}")))),
        }
    }

    fn read_list_ids(&self, arr: &ArrayRef) -> Vec<ID> {
        let txn = self.doc.transact();
        let values: Vec<Out> = arr.iter(&txn).collect();
        values
            .iter()
            .enumerate()
            .map_while(|(i, v)| {
                let nested = match v {
                    Out::YMap(m) => Some(m.as_ref().id()),
                    Out::YArray(a) => Some(a.as_ref().id()),
                    _ => None,
                };
                match nested {
                    Some(BranchID::Nested(id)) => Some(id),
                    _ => arr
                        .sticky_index(&txn, i as u32, Assoc::After)
                        .and_then(|s| s.id().copied()),
                }
            })
            .collect()
    }

    fn with_list_ids<R>(&self, obj: &ObjectId, arr: &ArrayRef, f: impl FnOnce(&[ID]) -> R) -> R {
        let len = arr.len(&self.doc.transact()) as usize;
        let kept = self
            .lists
            .borrow()
            .get(obj)
            .is_some_and(|ids| ids.len() == len);
        if !kept {
            let ids = self.read_list_ids(arr);
            self.lists.borrow_mut().insert(obj.clone(), ids);
        }
        let lists = self.lists.borrow();
        f(&lists[obj])
    }

    fn list_inserted(&mut self, obj: &ObjectId, arr: &ArrayRef, len: usize, index: usize, id: ID) {
        let lists = self.lists.get_mut();
        match lists.get_mut(obj) {
            _ if arr.as_ref().is_deleted() => {
                lists.remove(obj);
            }
            Some(ids) if ids.len() == len => ids.insert(index, id),
            _ => {
                lists.remove(obj);
            }
        }
        self.check_list(obj, arr, "a list insert");
    }

    fn list_deleted(&mut self, obj: &ObjectId, arr: &ArrayRef, len: usize, index: usize) {
        let lists = self.lists.get_mut();
        match lists.get_mut(obj) {
            Some(ids) if ids.len() == len && index < len => {
                ids.remove(index);
            }
            _ => {
                lists.remove(obj);
            }
        }
        self.check_list(obj, arr, "a list delete");
    }

    #[cfg(any(test, feature = "testing"))]
    fn check_list(&self, obj: &ObjectId, arr: &ArrayRef, after: &str) {
        if !check_on() {
            return;
        }
        let Some(kept) = self.lists.borrow().get(obj).cloned() else {
            return;
        };
        let read = self.read_list_ids(arr);
        assert_eq!(kept, read, "yrs list ids out of step after {after}");
    }

    #[cfg(not(any(test, feature = "testing")))]
    fn check_seq(&self, _after: &str) {}

    #[cfg(not(any(test, feature = "testing")))]
    fn check_indexes(&self, _after: &str) {}

    #[cfg(not(any(test, feature = "testing")))]
    fn check_list(&self, _obj: &ObjectId, _arr: &ArrayRef, _after: &str) {}

    fn view_of(&self, version: &Version) -> Result<versions::VersionView> {
        self.versions.view(version).ok_or(StoreError::Unsupported(
            "a version this store instance did not hand out",
        ))
    }

    fn shares_history_with(&self, other: &YrsStore) -> bool {
        match (self.seq_id(), other.seq_id()) {
            (Some(mine), Some(theirs)) => {
                mine == theirs || other.holds(&mine) || self.holds(&theirs)
            }
            _ => true,
        }
    }

    fn holds(&self, id: &ObjectId) -> bool {
        parse_id(id.as_str())
            .is_some_and(|id| id.clock < self.doc.transact().state_vector().get(&id.client))
    }

    fn full_update(&self) -> Vec<u8> {
        let txn = self.doc.transact();
        txn.encode_state_as_update_v1(&StateVector::default())
    }

    fn replica(&mut self) -> YrsStore {
        self.commit();
        let bytes = self.full_update();
        let versions = self.versions.for_copy(fresh_nonce());
        YrsStore::from_update(&bytes, fresh_client(), Some(versions))
            .expect("a replica of this store's own state")
    }
}

impl Store for YrsStore {
    fn len(&self) -> usize {
        self.seq_cache().len()
    }

    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)> {
        let seq = self.seq_cache();
        seq.get(pos).map(|e| (e.element(), e.element_id()))
    }

    fn element_ids(&self, range: Range<usize>) -> Vec<ElementId> {
        self.seq_cache()
            .range(range)
            .map(Elem::element_id)
            .collect()
    }

    fn insert_text(&mut self, pos: usize, text: &str) -> Result<Vec<ElementId>> {
        let marks = {
            let seq = self.seq_cache();
            if pos > seq.len() {
                return Err(StoreError::InvalidPosition(pos));
            }
            if text.is_empty() {
                return Ok(Vec::new());
            }
            inherited_at(&seq, pos)
        };
        let n = text.chars().count();
        let base = self.raw_insert(pos, text, &marks)?;
        let mut clock = base.clock;
        let ids = text
            .chars()
            .map(|c| {
                let id = ElementId::from(id_str(&ID::new(base.client, clock)));
                clock += c.len_utf16() as u32;
                id
            })
            .collect();
        self.touch(Inverse::Remove { pos, len: n });
        if let Some(seq_id) = self.seq_id() {
            self.emit(
                &seq_id,
                PatchAction::SpliceText {
                    index: pos,
                    text: text.to_owned(),
                    marks: convert::visible(&marks),
                },
            );
        }
        Ok(ids)
    }

    fn delete(&mut self, pos: usize, len: usize) -> Result<()> {
        if pos.checked_add(len).is_none_or(|end| end > self.len()) {
            return Err(StoreError::InvalidRange(pos..pos.saturating_add(len)));
        }
        if len == 0 {
            return Ok(());
        }
        let saved = if self.replaying {
            Vec::new()
        } else {
            let removed: Vec<Elem> = self.seq_cache().range(pos..pos + len).cloned().collect();
            removed
                .into_iter()
                .map(|e| match e.kind {
                    ElemKind::Char(c) => SavedElem::Char(c, e.marks, e.id),
                    ElemKind::Block(id) => {
                        let entries = self.saved_marker(&id);
                        SavedElem::Block(id, entries, e.marks)
                    }
                })
                .collect()
        };
        self.raw_delete(pos, len)?;
        self.touch(Inverse::Reinsert { pos, elems: saved });
        if let Some(seq_id) = self.seq_id() {
            self.emit(&seq_id, PatchAction::DeleteSeq { index: pos, len });
        }
        Ok(())
    }

    fn insert_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)> {
        let marks = {
            let seq = self.seq_cache();
            if pos > seq.len() {
                return Err(StoreError::InvalidPosition(pos));
            }
            inherited_at(&seq, pos)
        };
        crate::store::read::check_marker_depth(map)?;
        let marker = self.raw_insert_marker(pos, &marks)?;
        self.touch(Inverse::Remove { pos, len: 1 });
        if let Some(seq_id) = self.seq_id() {
            self.emit(
                &seq_id,
                PatchAction::Insert {
                    index: pos,
                    values: vec![(
                        Entry::Object(marker.clone(), Kind::Map),
                        marker.as_element(),
                    )],
                },
            );
        }
        let created = common::put_entries(self, &marker, map)?;
        Ok((marker, created))
    }

    fn spans(&self) -> Vec<Segment> {
        let seq = self.seq_cache();
        let elems = seq.iter().map(|e| (&e.kind, convert::visible(&e.marks)));
        common::spans(self, elems)
    }

    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()> {
        if range.start > range.end || range.end > self.len() {
            return Err(StoreError::InvalidRange(range));
        }
        if range.is_empty() {
            return Ok(());
        }
        let mv = MarkVal {
            value: value.clone(),
            expand,
        };
        let prev = self
            .seq_cache()
            .range(range.clone())
            .map(|e| e.marks.get(name).cloned())
            .collect();
        self.raw_format(range.clone(), name, Some(&mv))?;
        self.touch(Inverse::Reformat {
            pos: range.start,
            name: name.to_owned(),
            prev,
        });
        if let Some(seq_id) = self.seq_id() {
            self.emit(
                &seq_id,
                PatchAction::Mark {
                    ranges: vec![(range, name.to_owned(), value)],
                },
            );
        }
        Ok(())
    }

    fn marks_at(&self, pos: usize) -> MarkSet {
        self.seq_cache()
            .get(pos)
            .map(|e| convert::visible(&e.marks))
            .unwrap_or_default()
    }

    fn object_kind(&self, obj: &ObjectId) -> Option<Kind> {
        let b = self.branch_of(obj)?;
        convert::kind(b.type_ref())
    }

    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>> {
        if obj.is_root() {
            return Some(Vec::new());
        }
        let mut chain = Vec::new();
        let mut cur = obj.clone();
        loop {
            if chain.len() > self.parents.len() {
                return None;
            }
            let b = self.branch_of(&cur)?;
            if b.is_deleted() {
                return None;
            }
            let step = match self.parents.get(&cur)? {
                Parent::Map(p, key) => match self.get(p, At::Key(key)) {
                    Some(Entry::Object(id, _)) if id == cur => {
                        (p.clone(), PathKey::Key(key.clone()))
                    }
                    _ => return None,
                },
                Parent::List(p) => {
                    let id = parse_id(cur.as_str())?;
                    let arr = self.array_ref(p).ok()?;
                    let index =
                        self.with_list_ids(p, &arr, |ids| ids.iter().position(|e| *e == id))?;
                    (p.clone(), PathKey::Index(index))
                }
                Parent::Content => {
                    let id = parse_id(cur.as_str())?;
                    let index = self.seq_cache().position_of(&id)?;
                    (self.seq_id()?, PathKey::Index(index))
                }
            };
            cur = step.0.clone();
            chain.push(step);
            if cur.is_root() {
                break;
            }
        }
        chain.reverse();
        Some(chain)
    }

    fn get(&self, obj: &ObjectId, key: At<'_>) -> Option<Entry> {
        match key {
            At::Key(key) => {
                let map = self.map_ref(obj).ok()?;
                let txn = self.doc.transact();
                map.get(&txn, key).map(|o| entry_of(&o))
            }
            At::Index(index) => {
                let arr = self.array_ref(obj).ok()?;
                let txn = self.doc.transact();
                arr.get(&txn, u32::try_from(index).ok()?)
                    .map(|o| entry_of(&o))
            }
        }
    }

    fn put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        let map = self.map_ref(obj)?;
        let current = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
        if let Some(Out::Any(a)) = &current
            && any_to_scalar(a) == value
        {
            return Ok(());
        }
        self.put_any(obj, key, value)
    }

    fn put_object(&mut self, obj: &ObjectId, key: &str, kind: Kind) -> Result<ObjectId> {
        let map = self.map_ref(obj)?;
        if kind != Kind::Text {
            crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        }
        if kind == Kind::Text && !obj.is_root() {
            return Err(StoreError::Unsupported(
                "a text sequence under a map other than the root",
            ));
        }
        if kind == Kind::Text && self.seq.is_some() {
            return Err(StoreError::Unsupported(
                "a second text sequence; a document has one",
            ));
        }
        let prev = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
        let prev = prev.map(|o| self.save_out(&o));
        let new = match kind {
            Kind::Text => {
                let t = self.write(|txn| map.insert(txn, key, TextPrelim::new("")));
                let id = obj_id_of(t.as_ref());
                self.seq = Some(t);
                *self.cache.get_mut() = Some(Seq::default());
                id
            }
            Kind::Map => {
                self.write(|txn| obj_id_of(map.insert(txn, key, MapPrelim::default()).as_ref()))
            }
            Kind::List => {
                self.write(|txn| obj_id_of(map.insert(txn, key, ArrayPrelim::default()).as_ref()))
            }
        };
        if obj.is_root() && matches!(prev, Some(Saved::Text)) {
            self.refresh_seq();
        }
        self.parents
            .insert(new.clone(), Parent::Map(obj.clone(), key.to_owned()));
        self.touch(Inverse::RestoreKey {
            obj: obj.clone(),
            key: key.to_owned(),
            prev,
        });
        self.emit(
            obj,
            PatchAction::PutMap {
                key: key.to_owned(),
                value: Entry::Object(new.clone(), kind),
            },
        );
        Ok(new)
    }

    fn delete_key(&mut self, obj: &ObjectId, key: At<'_>) -> Result<()> {
        let key = match key {
            At::Key(key) => key,
            At::Index(index) => return self.list_delete(obj, index),
        };
        let map = self.map_ref(obj)?;
        let prev = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
        let Some(prev) = prev else {
            return Ok(());
        };
        let prev = self.save_out(&prev);
        self.write(|txn| {
            map.remove(txn, key);
        });
        if obj.is_root() && matches!(prev, Saved::Text) {
            self.refresh_seq();
        }
        self.touch(Inverse::RestoreKey {
            obj: obj.clone(),
            key: key.to_owned(),
            prev: Some(prev),
        });
        self.emit(
            obj,
            PatchAction::DeleteMap {
                key: key.to_owned(),
            },
        );
        Ok(())
    }

    fn keys(&self, obj: &ObjectId) -> Vec<String> {
        let Ok(map) = self.map_ref(obj) else {
            return Vec::new();
        };
        let txn = self.doc.transact();
        let mut keys: Vec<String> = map.keys(&txn).map(str::to_owned).collect();
        keys.sort_unstable();
        keys
    }

    fn hydrate(&self, obj: &ObjectId) -> Result<Value> {
        let b = self
            .branch_of(obj)
            .ok_or_else(|| StoreError::NoSuchObject(obj.clone()))?;
        match convert::kind(b.type_ref()) {
            Some(Kind::Map) => {
                let map = MapRef::from(b);
                let txn = self.doc.transact();
                let entries: Vec<(String, Out)> =
                    map.iter(&txn).map(|(k, v)| (k.to_owned(), v)).collect();
                drop(txn);
                let mut out = Map::new();
                for (k, v) in entries {
                    out.insert(k, self.hydrate_out(&v)?);
                }
                Ok(Value::Map(out))
            }
            Some(Kind::List) => {
                let arr = ArrayRef::from(b);
                let txn = self.doc.transact();
                let items: Vec<Out> = arr.iter(&txn).collect();
                drop(txn);
                let mut out = Vec::with_capacity(items.len());
                for v in &items {
                    out.push(self.hydrate_out(v)?);
                }
                Ok(Value::List(out))
            }
            Some(Kind::Text) if self.seq_id().as_ref() != Some(obj) => {
                self.text_object_read(obj).map(Value::Text)
            }
            Some(Kind::Text) => Err(StoreError::Unsupported(
                "hydrating the text sequence; read it with spans()",
            )),
            None => Err(StoreError::WrongKind(obj.clone())),
        }
    }

    fn list_insert(&mut self, obj: &ObjectId, index: usize, value: Scalar) -> Result<ElementId> {
        let arr = self.array_ref(obj)?;
        let len = arr.len(&self.doc.transact()) as usize;
        let index = list_write_index(&arr, len, index)?;
        let client = self.client();
        let any = convert::scalar_to_any(&value);
        let made = self.write(|txn| {
            let before = txn.state_vector().get(&client);
            arr.insert(txn, index as u32, any);
            let after = txn.state_vector().get(&client);
            (after == before + 1).then(|| ID::new(client, before))
        });
        let made = match made {
            Some(id) => id,
            None => {
                let txn = self.doc.transact();
                arr.sticky_index(&txn, index as u32, Assoc::After)
                    .and_then(|s| s.id().copied())
                    .ok_or_else(|| {
                        StoreError::Invariant("the element just inserted is not there".into())
                    })?
            }
        };
        self.list_inserted(obj, &arr, len, index, made);
        let id = ElementId::from(id_str(&made));
        self.touch(Inverse::ListRemove {
            obj: obj.clone(),
            index,
        });
        self.emit(
            obj,
            PatchAction::Insert {
                index,
                values: vec![(Entry::Scalar(value), id.clone())],
            },
        );
        Ok(id)
    }

    fn list_insert_object(&mut self, obj: &ObjectId, index: usize, kind: Kind) -> Result<ObjectId> {
        let arr = self.array_ref(obj)?;
        let len = {
            let txn = self.doc.transact();
            arr.len(&txn) as usize
        };
        let index = list_write_index(&arr, len, index)?;
        if kind != Kind::Text {
            crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        }
        let new = match kind {
            Kind::Map => self.write(|txn| {
                obj_id_of(arr.insert(txn, index as u32, MapPrelim::default()).as_ref())
            }),
            Kind::List => self.write(|txn| {
                obj_id_of(
                    arr.insert(txn, index as u32, ArrayPrelim::default())
                        .as_ref(),
                )
            }),
            Kind::Text => return Err(StoreError::Unsupported("a text in a list")),
        };
        if let Some(id) = parse_id(new.as_str()) {
            self.list_inserted(obj, &arr, len, index, id);
        }
        self.parents.insert(new.clone(), Parent::List(obj.clone()));
        self.touch(Inverse::ListRemove {
            obj: obj.clone(),
            index,
        });
        self.emit(
            obj,
            PatchAction::Insert {
                index,
                values: vec![(Entry::Object(new.clone(), kind), new.as_element())],
            },
        );
        Ok(new)
    }

    fn list_ids(&self, obj: &ObjectId) -> Vec<ElementId> {
        let Ok(arr) = self.array_ref(obj) else {
            return Vec::new();
        };
        self.with_list_ids(obj, &arr, |ids| {
            ids.iter().map(|id| ElementId::from(id_str(id))).collect()
        })
    }

    fn list_position(&self, obj: &ObjectId, cursor: &Cursor) -> Result<usize> {
        let arr = self.array_ref(obj)?;
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(arr.len(&self.doc.transact()) as usize),
            Cursor::At(id, side) => (id, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let id = parse_id(id.as_str()).ok_or_else(invalid)?;
        if let Some(at) = self.with_list_ids(obj, &arr, |ids| ids.iter().position(|i| *i == id)) {
            return Ok(at);
        }
        let txn = self.doc.transact();
        let off = StickyIndex::from_id(id, Assoc::After)
            .get_offset(&txn)
            .ok_or_else(invalid)?;
        let branch: &Branch = arr.as_ref();
        if off.branch.id() != branch.id() {
            return Err(invalid());
        }
        let place = off.index as usize;
        Ok(match side {
            Side::After => place,
            Side::Before => place.saturating_sub(1),
        })
    }

    fn text_object_create(&mut self, obj: &ObjectId, key: &str) -> Result<ObjectId> {
        let map = self.map_ref(obj)?;
        if obj.is_root() {
            return Err(StoreError::Unsupported(
                "a field text at a key of the root, where the sequence goes",
            ));
        }
        crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        let prev = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
        let prev = prev.map(|o| self.save_out(&o));
        let new = self.write(|txn| obj_id_of(map.insert(txn, key, TextPrelim::new("")).as_ref()));
        self.parents
            .insert(new.clone(), Parent::Map(obj.clone(), key.to_owned()));
        self.touch(Inverse::RestoreKey {
            obj: obj.clone(),
            key: key.to_owned(),
            prev,
        });
        self.emit(
            obj,
            PatchAction::PutMap {
                key: key.to_owned(),
                value: Entry::Object(new.clone(), Kind::Text),
            },
        );
        Ok(new)
    }

    fn text_object_read(&self, text: &ObjectId) -> Result<String> {
        let t = self.field_ref(text)?;
        Ok(t.get_string(&self.doc.transact()))
    }

    fn text_object_splice(
        &mut self,
        text: &ObjectId,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<Vec<ElementId>> {
        let t = self.field_ref(text)?;
        let len = t.get_string(&self.doc.transact()).chars().count();
        if at.checked_add(delete).is_none_or(|end| end > len) {
            return Err(StoreError::InvalidRange(at..at.saturating_add(delete)));
        }
        if delete == 0 && insert.is_empty() {
            return Ok(Vec::new());
        }
        let removed: Vec<(char, ID)> = if delete > 0 {
            self.field_elems(&t)[at..at + delete].to_vec()
        } else {
            Vec::new()
        };
        let fresh = self.raw_field_splice(&t, at, delete, insert)?;
        self.touch(Inverse::FieldSplice {
            text: text.clone(),
            at,
            inserted: fresh.len(),
            removed,
        });
        if delete > 0 {
            self.emit(
                text,
                PatchAction::DeleteSeq {
                    index: at,
                    len: delete,
                },
            );
        }
        if !insert.is_empty() {
            self.emit(
                text,
                PatchAction::SpliceText {
                    index: at,
                    text: insert.to_owned(),
                    marks: MarkSet::new(),
                },
            );
        }
        Ok(fresh.iter().map(|id| ElementId::from(id_str(id))).collect())
    }

    fn text_object_ids(&self, text: &ObjectId, range: Range<usize>) -> Vec<ElementId> {
        let Ok(t) = self.field_ref(text) else {
            return Vec::new();
        };
        let elems = self.field_elems(&t);
        let end = range.end.min(elems.len());
        elems[range.start.min(end)..end]
            .iter()
            .map(|(_, id)| ElementId::from(id_str(id)))
            .collect()
    }

    fn text_object_position(&self, text: &ObjectId, cursor: &Cursor) -> Result<usize> {
        let t = self.field_ref(text)?;
        let string = t.get_string(&self.doc.transact());
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(string.chars().count()),
            Cursor::At(id, side) => (id, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let id = parse_id(id.as_str()).ok_or_else(invalid)?;
        let txn = self.doc.transact();
        let off = StickyIndex::from_id(id, Assoc::After)
            .get_offset(&txn)
            .ok_or_else(invalid)?;
        let branch: &Branch = t.as_ref();
        if off.branch.id() != branch.id() {
            return Err(invalid());
        }
        let live = t
            .sticky_index(&txn, off.index, Assoc::After)
            .and_then(|s| s.id().copied())
            == Some(id);
        drop(txn);
        let place = code_points_at(&string, off.index);
        Ok(match side {
            Side::Before if !live => place.saturating_sub(1),
            _ => place,
        })
    }

    fn cursor_at(&self, pos: usize, side: Side) -> Result<Cursor> {
        let seq = self.seq_cache();
        match seq.get(pos) {
            Some(e) => Ok(Cursor::At(e.element_id(), side)),
            None if pos == seq.len() => Ok(Cursor::End),
            None => Err(StoreError::InvalidPosition(pos)),
        }
    }

    fn cursor_at_version(&self, pos: usize, side: Side, version: &Version) -> Result<Cursor> {
        let view = self.view_of(version)?;
        let then: Vec<ID> = self
            .all_ids()
            .into_iter()
            .filter(|id| view.visible(id))
            .collect();
        match then.get(pos) {
            Some(id) => Ok(Cursor::At(ElementId::from(id_str(id)), side)),
            None if pos == then.len() => Ok(Cursor::End),
            None => Err(StoreError::InvalidPosition(pos)),
        }
    }

    fn position(&self, cursor: &Cursor) -> Result<usize> {
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(self.len()),
            Cursor::At(id, side) => (id, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let id = parse_id(id.as_str()).ok_or_else(invalid)?;
        let seq = self.seq_cache();
        if let Some(index) = seq.position_of(&id) {
            return Ok(index);
        }
        let text = self.seq.as_ref().ok_or_else(invalid)?;
        let txn = self.doc.transact();
        let off = StickyIndex::from_id(id, Assoc::After)
            .get_offset(&txn)
            .ok_or_else(invalid)?;
        drop(txn);
        let text_branch: &Branch = text.as_ref();
        if off.branch.id() != text_branch.id() {
            return Err(invalid());
        }
        let place = seq.pos_of_u16(off.index);
        Ok(match side {
            Side::After => place,
            Side::Before => place.saturating_sub(1),
        })
    }

    fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        let view = self.view_of(version)?;
        let all = self.all_ids();
        let then_len = all.iter().filter(|id| view.visible(id)).count();
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(then_len),
            Cursor::At(id, side) => (id, *side),
        };
        let invalid = || StoreError::InvalidCursor(cursor.to_string());
        let id = parse_id(id.as_str()).ok_or_else(invalid)?;
        let k = all.iter().position(|x| *x == id).ok_or_else(invalid)?;
        if !view.existed(&id) {
            return Err(invalid());
        }
        let place = all[..k].iter().filter(|x| view.visible(x)).count();
        Ok(if view.visible(&id) {
            place
        } else {
            match side {
                Side::After => place,
                Side::Before => place.saturating_sub(1),
            }
        })
    }

    fn version(&mut self) -> Version {
        self.commit();
        self.versions.current()
    }

    fn actor(&self) -> String {
        self.doc.client_id().get().to_string()
    }

    fn commit(&mut self) {
        self.journal.clear();
        if self.dirty {
            let sv = self.doc.transact().state_vector();
            self.versions.commit(sv);
            self.dirty = false;
        }
    }

    fn abandon(&mut self) -> Vec<Replaced> {
        let journal = std::mem::take(&mut self.journal);
        if journal.is_empty() {
            self.dirty = false;
            self.patches.clear();
            self.logging = false;
            self.reset = false;
            return Vec::new();
        }
        self.replaying = true;
        self.logging = false;
        let mut redirect = Restored::default();
        for inverse in journal.into_iter().rev() {
            let applied = self.apply_inverse(inverse, &mut redirect);
            debug_assert!(applied.is_ok(), "an abandon's inverse failed: {applied:?}");
        }
        self.replaying = false;
        self.dirty = false;
        self.patches.clear();
        self.reset = false;
        self.refresh_seq();
        self.rebuild_parents();
        redirect.replaced
    }

    fn begin_log(&mut self) {
        self.logging = true;
    }

    fn take_patches(&mut self) -> Vec<Patch> {
        self.logging = false;
        self.reset = false;
        std::mem::take(&mut self.patches)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::NONE
            .with_merge(true)
            .with_persist(true)
            .with_history(true)
            .with_field_texts(true)
            .with_delivery(Delivery::Snapshots)
    }

    fn clone_with_new_actor(&self) -> Box<dyn Store> {
        let bytes = self.full_update();
        let versions = self.versions.for_copy(fresh_nonce());
        let mut copy = YrsStore::from_update(&bytes, fresh_client(), Some(versions))
            .expect("a copy of this store's state");
        copy.logging = self.logging;
        copy.reset = self.reset;
        copy.dirty = self.dirty;
        Box::new(copy)
    }

    fn tier(&mut self) -> Tier<'_> {
        Tier::Replicated(self)
    }
}

impl PersistentStore for YrsStore {
    fn save(&mut self) -> Result<Vec<u8>> {
        self.commit();
        Ok(sealed::seal(&self.full_update()))
    }
}

impl ReplicatedStore for YrsStore {
    fn merge(&mut self, other: &mut dyn Store) -> Result<()> {
        let Some(other) = (other as &mut dyn StdAny).downcast_mut::<YrsStore>() else {
            return Err(StoreError::Mismatch(
                "merging a store that is not a YrsStore".into(),
            ));
        };
        self.commit();
        other.commit();
        if !self.shares_history_with(other) {
            return Err(StoreError::Mismatch(
                "another document: neither store holds the item that made the other's text \
                 sequence"
                    .into(),
            ));
        }
        let sv = self.doc.transact().state_vector();
        let update = other.doc.transact().encode_state_as_update_v1(&sv);
        self.merge_update(&update, other)
    }

    fn fork(&mut self) -> Result<Box<dyn Store>> {
        Ok(Box::new(self.replica()))
    }

    /// A packet is a whole replica ([`PersistentStore::save`]): it is read in full as
    /// [`YrsStore::load`] reads one, checked to be this document's as
    /// [`ReplicatedStore::merge`] checks a replica, and merged. Its one unit is
    /// applied when it changed this replica and held otherwise; it waits
    /// when Yrs keeps part of it back. Yrs cannot say whether both sides
    /// wrote, so the receipt has no concurrency facts.
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt> {
        let mut replica = YrsStore::load(bytes)?;
        let before = self.version();
        self.merge(&mut replica)?;
        let changed = self.version() != before;
        let waiting = self.waiting();
        Ok(Receipt::counted(
            usize::from(changed && !waiting),
            usize::from(!changed),
            usize::from(changed && waiting),
        ))
    }

    fn waiting(&mut self) -> bool {
        let txn = self.doc.transact();
        txn.store().pending_update().is_some() || txn.store().pending_ds().is_some()
    }
}

impl YrsStore {
    fn seq_for_capture(&self) -> Vec<(String, Element, MarkSet)> {
        self.seq_cache()
            .iter()
            .map(|e| (id_str(&e.id), e.element(), convert::visible(&e.marks)))
            .collect()
    }
}
