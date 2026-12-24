//! A document store on Yrs, the Rust port of Yjs: [`YrsStore`], behind
//! the `yrs` feature (off by default).

#![forbid(unsafe_code)]

mod convert;
mod diff;
mod formats;
mod merge;
mod sealed;
mod seq;
mod update;
mod versions;

use std::any::Any as StdAny;
use std::cell::{Ref, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use crate::store::socket::{PersistentStore, ReplicatedStore, Tier};
use crate::store::{
    At, Capabilities, Cursor, Delivery, Element, ElementId, Entry, Expand, Kind, Map, MarkSet,
    ObjectId, Patch, PatchAction, PathKey, Receipt, Replaced, Result, Scalar, Segment, Side, Store,
    StoreError, Version,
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

use crate::store::common::{self, ElemKind, Parent, PatchLog, StoredMark, Tree};
use convert::{MarkVal, Marks, any_to_mark, any_to_scalar, id_str, mark_to_any, parse_id};
use seq::{Elem, Seq};
use versions::Versions;

const ROOT_NAME: &str = "root";
const OBJECT_REPLACEMENT: char = '\u{fffc}';
const CONTENT: &str = "content";

#[cfg(any(test, feature = "testing"))]
static CHECK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Turn on (or off) the check that compares the incremental caches (the
/// sequence and the parent index) with a full read after every write, and
/// panics on the first difference. Slow: O(document) per write. Setting
/// `YRS_CHECK_CACHE` in the environment turns it on too.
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

    fn shown(&self) -> Option<&Scalar> {
        self.value.as_ref()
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

#[derive(Clone, Copy)]
enum Upto<'a> {
    Now,
    Everything,
    At(&'a Snapshot),
}

#[derive(Debug)]
struct Begun {
    state: Vec<u8>,
    deleted: IdSet,
    dirty: bool,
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

fn char_ids(base: ID, s: &str) -> impl Iterator<Item = (char, ID)> + '_ {
    s.chars().scan(base.clock, move |clock, c| {
        let id = ID::new(base.client, *clock);
        *clock += c.len_utf16() as u32;
        Some((c, id))
    })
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

fn deletes_only(ids: &IdSet) -> Vec<u8> {
    let mut encoder = EncoderV1::new();
    encoder.write_var(0u32);
    ids.encode(&mut encoder);
    encoder.to_vec()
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
    parents: HashMap<ObjectId, Parent>,
    versions: Versions,
    dirty: bool,
    begun: Option<Begun>,
    meant: Vec<formats::Meant>,
    marks_cleared: BTreeSet<String>,
    log: PatchLog,
}

impl YrsStore {
    fn list_delete(&mut self, obj: &ObjectId, index: usize) -> Result<()> {
        let arr = self.array_ref(obj)?;
        let len = arr.len(&self.doc.transact()) as usize;
        if index >= len {
            if arr.as_ref().is_deleted() {
                return Ok(());
            }
            return Err(StoreError::InvalidIndex(index));
        }
        self.write(|txn| arr.remove(txn, index as u32));
        self.dirty = true;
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
            let update = update::decode(bytes)?;
            let applied = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                doc.transact_mut().apply_update(update)
            }));
            applied
                .map_err(|_| StoreError::InvalidData("an update Yrs panicked applying".into()))?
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
            parents: HashMap::new(),
            versions,
            dirty: false,
            begun: None,
            meant: Vec::new(),
            marks_cleared: BTreeSet::new(),
            log: PatchLog::default(),
        };
        store.refresh_seq();
        store.rebuild_parents();
        store
    }

    fn write<R>(&mut self, f: impl FnOnce(&mut TransactionMut) -> R) -> R {
        if self.begun.is_none() {
            self.begun = Some(Begun {
                state: self.full_update(),
                deleted: IdSet::new(),
                dirty: self.dirty,
            });
        }
        self.apply(f)
    }

    fn apply<R>(&mut self, f: impl FnOnce(&mut TransactionMut) -> R) -> R {
        let mut txn = self.doc.transact_mut();
        let out = f(&mut txn);
        let deleted = txn.delete_set();
        self.versions.note_deletes(deleted);
        if let Some(begun) = &mut self.begun
            && !deleted.is_empty()
        {
            begun.deleted.merge_with(deleted.clone());
        }
        out
    }

    fn reload_at(&mut self, begun: Begun) {
        self.versions.forget_deletes(&begun.deleted);
        let doc = make_doc(self.client().get());
        {
            let update = Update::decode_v1(&begun.state).expect("an update this store encoded");
            doc.transact_mut()
                .apply_update(update)
                .expect("the store's own state at the transaction's start");
        }
        self.root = doc.get_or_insert_map(ROOT_NAME);
        self.doc = doc;
        self.refresh_seq();
        self.parents.clear();
        self.rebuild_parents();
        self.dirty = begun.dirty;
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
            all.diff(noted).is_empty() && noted.diff(&all).is_empty(),
            "yrs delete set out of step after {after}"
        );
    }

    fn build_seq(&self) -> Seq {
        match &self.seq {
            Some(text) => Seq::from_elems(self.text_elems(text, Upto::Now)),
            None => Seq::default(),
        }
    }

    fn all_ids(&self) -> Vec<ID> {
        match &self.seq {
            Some(text) => self
                .text_elems(text, Upto::Everything)
                .iter()
                .map(|e| e.id)
                .collect(),
            None => Vec::new(),
        }
    }

    fn text_elems(&self, text: &TextRef, upto: Upto<'_>) -> Vec<Elem> {
        let snapshot = match upto {
            Upto::Now => self.snapshot_now(),
            Upto::Everything => convert::everything(self.doc.transact().state_vector()),
            Upto::At(snapshot) => snapshot.clone(),
        };
        let diffs = {
            let mut txn = self.doc.transact_mut();
            text.diff_range(
                &mut txn,
                Some(&snapshot),
                Some(&Snapshot::default()),
                YChange::identity,
            )
        };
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
            let elem = |id, kind| Elem {
                id,
                kind,
                marks: Arc::clone(&marks),
            };
            match (&d.insert, d.ychange) {
                (Out::Any(Any::String(s)), Some(change)) => {
                    elems.extend(char_ids(change.id, s).map(|(c, id)| elem(id, ElemKind::Char(c))));
                    at += s.encode_utf16().count() as u32;
                }
                (Out::YMap(m), _) => {
                    if let BranchID::Nested(id) = m.as_ref().id() {
                        elems.push(elem(id, ElemKind::Block(ObjectId::from(id_str(&id)))));
                    }
                    at += 1;
                }
                _ if matches!(upto, Upto::Now) => {
                    let id = text
                        .sticky_index(&self.doc.transact(), at, Assoc::After)
                        .and_then(|s| s.id().copied());
                    if let Some(id) = id {
                        elems.push(elem(id, ElemKind::Char(OBJECT_REPLACEMENT)));
                    }
                    at += 1;
                }
                _ => {}
            }
        }
        elems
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

    fn emit(&mut self, obj: &ObjectId, action: PatchAction) {
        if self.log.wants() {
            let patch = common::patch_at(self, obj, action);
            self.log.push(patch);
        }
    }

    fn is_seq(&self, t: &TextRef) -> bool {
        self.seq_id().as_ref() == Some(&obj_id_of(t.as_ref()))
    }

    fn was_seq(&self, out: Option<&Out>) -> bool {
        matches!(out, Some(Out::YText(t)) if self.is_seq(t))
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
        self.text_elems(t, Upto::Now)
            .into_iter()
            .filter_map(|e| match e.kind {
                ElemKind::Char(c) => Some((c, e.id)),
                ElemKind::Block(_) => None,
            })
            .collect()
    }

    fn offset_of(&self, id: ID, branch: &Branch) -> Option<u32> {
        let txn = self.doc.transact();
        let off = StickyIndex::from_id(id, Assoc::After).get_offset(&txn)?;
        (off.branch.id() == branch.id()).then_some(off.index)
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
            Some(base) => char_ids(base, insert).map(|(_, id)| id).collect(),
            None => self.field_elems(t)[at..at + n]
                .iter()
                .map(|(_, id)| *id)
                .collect(),
        })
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
        let elems = char_ids(base, text)
            .map(|(c, id)| Elem {
                id,
                kind: ElemKind::Char(c),
                marks: Arc::clone(&marks),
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
        let update = Update::decode_v1(&deletes_only(&ids)).map_err(yerr)?;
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

    fn put_any(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        let map = self.map_ref(obj)?;
        let prev = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
        let any = convert::scalar_to_any(&value);
        self.write(|txn| {
            map.insert(txn, key, any);
        });
        if self.was_seq(prev.as_ref()) {
            self.refresh_seq();
        }
        self.dirty = true;
        self.emit(
            obj,
            PatchAction::PutMap {
                key: key.to_owned(),
                value: Entry::Scalar(value),
            },
        );
        Ok(())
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

    #[cfg(not(any(test, feature = "testing")))]
    fn check_seq(&self, _after: &str) {}

    #[cfg(not(any(test, feature = "testing")))]
    fn check_indexes(&self, _after: &str) {}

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

impl Tree for YrsStore {
    fn parent(&self, obj: &ObjectId) -> Option<&Parent> {
        if self.branch_of(obj)?.is_deleted() {
            return None;
        }
        self.parents.get(obj)
    }

    fn list_index(&self, list: &ObjectId, obj: &ObjectId) -> Option<usize> {
        let id = parse_id(obj.as_str())?;
        let arr = self.array_ref(list).ok()?;
        self.read_list_ids(&arr).iter().position(|e| *e == id)
    }

    fn marker_index(&self, marker: &ObjectId) -> Option<(ObjectId, usize)> {
        let id = parse_id(marker.as_str())?;
        let index = self.seq_cache().position_of(&id)?;
        Some((self.seq_id()?, index))
    }

    fn objects(&self) -> usize {
        self.parents.len()
    }
}

impl Store for YrsStore {
    fn len(&self) -> usize {
        self.seq_cache().len()
    }

    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)> {
        let seq = self.seq_cache();
        seq.get(pos).map(|e| (e.kind.element(), e.element_id()))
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
            common::check_position(pos, seq.len())?;
            if text.is_empty() {
                return Ok(Vec::new());
            }
            inherited_at(&seq, pos)
        };
        let base = self.raw_insert(pos, text, &marks)?;
        let ids = char_ids(base, text)
            .map(|(_, id)| ElementId::from(id_str(&id)))
            .collect();
        self.dirty = true;
        if let Some(seq_id) = self.seq_id() {
            self.emit(
                &seq_id,
                PatchAction::SpliceText {
                    index: pos,
                    text: text.to_owned(),
                    marks: common::visible(&marks),
                },
            );
        }
        Ok(ids)
    }

    fn delete(&mut self, pos: usize, len: usize) -> Result<()> {
        common::check_span(pos, len, self.len())?;
        if len == 0 {
            return Ok(());
        }
        self.raw_delete(pos, len)?;
        self.dirty = true;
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
            common::check_position(pos, seq.len())?;
            inherited_at(&seq, pos)
        };
        crate::store::read::check_marker_depth(map)?;
        let marker = self.raw_insert_marker(pos, &marks)?;
        self.dirty = true;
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
        let elems = seq.iter().map(|e| (&e.kind, common::visible(&e.marks)));
        common::spans(self, elems)
    }

    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()> {
        common::check_range(&range, self.len())?;
        if range.is_empty() {
            return Ok(());
        }
        let mv = MarkVal {
            value: value.clone(),
            expand,
        };
        self.raw_format(range.clone(), name, Some(&mv))?;
        self.dirty = true;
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
            .map(|e| common::visible(&e.marks))
            .unwrap_or_default()
    }

    fn object_kind(&self, obj: &ObjectId) -> Option<Kind> {
        let b = self.branch_of(obj)?;
        convert::kind(b.type_ref())
    }

    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>> {
        common::path_of(self, obj)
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
        common::check_put_object(self, obj, kind, self.seq.is_some())?;
        let prev = {
            let txn = self.doc.transact();
            map.get(&txn, key)
        };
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
        if self.was_seq(prev.as_ref()) {
            self.refresh_seq();
        }
        self.parents
            .insert(new.clone(), Parent::Map(obj.clone(), key.to_owned()));
        self.dirty = true;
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
        if prev.is_none() {
            return Ok(());
        }
        self.write(|txn| {
            map.remove(txn, key);
        });
        if self.was_seq(prev.as_ref()) {
            self.refresh_seq();
        }
        self.dirty = true;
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
        let id = ElementId::from(id_str(&made));
        self.dirty = true;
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
        common::check_list_object(self, obj, kind)?;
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
            Kind::Text => unreachable!("refused by check_list_object"),
        };
        self.parents.insert(new.clone(), Parent::List(obj.clone()));
        self.dirty = true;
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
        self.read_list_ids(&arr)
            .iter()
            .map(|id| ElementId::from(id_str(id)))
            .collect()
    }

    fn list_position(&self, obj: &ObjectId, cursor: &Cursor) -> Result<usize> {
        let arr = self.array_ref(obj)?;
        let len = || arr.len(&self.doc.transact()) as usize;
        common::resolve(cursor, len, |id, side| {
            let invalid = || StoreError::InvalidCursor(cursor.to_string());
            let id = parse_id(id.as_str()).ok_or_else(invalid)?;
            if let Some(at) = self.read_list_ids(&arr).iter().position(|i| *i == id) {
                return Ok(at);
            }
            let place = self.offset_of(id, arr.as_ref()).ok_or_else(invalid)? as usize;
            Ok(common::beside(place, side))
        })
    }

    fn text_object_create(&mut self, obj: &ObjectId, key: &str) -> Result<ObjectId> {
        let map = self.map_ref(obj)?;
        common::check_field_text(self, obj)?;
        let new = self.write(|txn| obj_id_of(map.insert(txn, key, TextPrelim::new("")).as_ref()));
        self.parents
            .insert(new.clone(), Parent::Map(obj.clone(), key.to_owned()));
        self.dirty = true;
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
        common::check_span(at, delete, len)?;
        if delete == 0 && insert.is_empty() {
            return Ok(Vec::new());
        }
        let fresh = self.raw_field_splice(&t, at, delete, insert)?;
        self.dirty = true;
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
        common::resolve(
            cursor,
            || string.chars().count(),
            |id, side| {
                let invalid = || StoreError::InvalidCursor(cursor.to_string());
                let id = parse_id(id.as_str()).ok_or_else(invalid)?;
                let offset = self.offset_of(id, t.as_ref()).ok_or_else(invalid)?;
                let live = t
                    .sticky_index(&self.doc.transact(), offset, Assoc::After)
                    .and_then(|s| s.id().copied())
                    == Some(id);
                let place = code_points_at(&string, offset);
                Ok(if live {
                    place
                } else {
                    common::beside(place, side)
                })
            },
        )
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
        common::resolve(
            cursor,
            || self.len(),
            |id, side| {
                let invalid = || StoreError::InvalidCursor(cursor.to_string());
                let id = parse_id(id.as_str()).ok_or_else(invalid)?;
                let seq = self.seq_cache();
                if let Some(index) = seq.position_of(&id) {
                    return Ok(index);
                }
                let text = self.seq.as_ref().ok_or_else(invalid)?;
                let offset = self.offset_of(id, text.as_ref()).ok_or_else(invalid)?;
                Ok(common::beside(seq.pos_of_u16(offset), side))
            },
        )
    }

    fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        let view = self.view_of(version)?;
        let all = self.all_ids();
        let then_len = || all.iter().filter(|id| view.visible(id)).count();
        common::resolve(cursor, then_len, |id, side| {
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
                common::beside(place, side)
            })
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
        self.begun = None;
        if self.dirty {
            let sv = self.doc.transact().state_vector();
            self.versions.commit(sv);
            self.dirty = false;
        }
    }

    fn abandon(&mut self) -> Vec<Replaced> {
        if let Some(begun) = self.begun.take() {
            self.reload_at(begun);
        }
        self.log.take();
        Vec::new()
    }

    fn begin_log(&mut self) {
        self.marks_cleared.clear();
        self.log.begin();
    }

    fn take_patches(&mut self) -> Vec<Patch> {
        self.log.take()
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
        copy.log = self.log.emptied();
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
        let meant = self.meant(other, &update)?;
        self.merge_update(&update)?;
        self.meant = meant;
        Ok(())
    }

    fn fork(&mut self) -> Result<Box<dyn Store>> {
        Ok(Box::new(self.replica()))
    }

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

    fn settle_marks(&mut self) -> Result<bool> {
        self.mark_as_meant()
    }

    fn marks_cleared(&mut self) -> Vec<String> {
        std::mem::take(&mut self.marks_cleared)
            .into_iter()
            .collect()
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
            .map(|e| (id_str(&e.id), e.kind.element(), common::visible(&e.marks)))
            .collect()
    }
}
