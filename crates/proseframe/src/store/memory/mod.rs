mod seq;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::store::common::{self, ElemKind, StoredMark};
use crate::store::error::{Result, StoreError};
use crate::store::ids::{Cursor, ElementId, ObjectId, Replaced, Side, Version};
use crate::store::patch::{Patch, PatchAction};
use crate::store::socket::{Capabilities, Store};
use crate::store::value::{
    At, Element, Entry, Expand, Kind, Map, MarkSet, PathKey, Scalar, Segment, Value,
};
use seq::Seq;

type Marks = BTreeMap<String, (Scalar, Expand)>;

#[derive(Clone, Debug)]
struct Elem {
    id: ElementId,
    n: u64,
    kind: ElemKind,
    marks: Marks,
}

impl Elem {
    fn element(&self) -> Element {
        match &self.kind {
            ElemKind::Char(c) => Element::Char(*c),
            ElemKind::Block(id) => Element::Block(id.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Slot {
    Scalar(Scalar),
    Object(ObjectId),
}

#[derive(Clone, Debug)]
enum Parent {
    Map(ObjectId, String),
    List(ObjectId),
    Content,
}

#[derive(Clone, Debug)]
struct Object {
    kind: Kind,
    map: BTreeMap<String, Slot>,
    list: Vec<(ElementId, Slot)>,
    text: FieldText,
    parent: Option<Parent>,
}

impl Object {
    fn new(kind: Kind, parent: Option<Parent>) -> Object {
        Object {
            kind,
            map: BTreeMap::new(),
            list: Vec::new(),
            text: FieldText::default(),
            parent,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct FieldText {
    chars: Vec<char>,
    ids: Vec<ElementId>,
    tombs: HashMap<ElementId, Option<ElementId>>,
}

impl FieldText {
    fn position(&self, cursor: &Cursor) -> Option<usize> {
        let (id, side) = match cursor {
            Cursor::Start => return Some(0),
            Cursor::End => return Some(self.ids.len()),
            Cursor::At(id, side) => (id, *side),
        };
        if let Some(index) = self.ids.iter().position(|i| i == id) {
            return Some(index);
        }
        let mut cur = id;
        for _ in 0..=self.tombs.len() {
            let place = match self.tombs.get(cur)? {
                None => self.ids.len(),
                Some(next) => match self.ids.iter().position(|i| i == next) {
                    Some(index) => index,
                    None => {
                        cur = next;
                        continue;
                    }
                },
            };
            return Some(match side {
                Side::After => place,
                Side::Before => place.saturating_sub(1),
            });
        }
        None
    }
}

#[derive(Clone, Debug)]
struct Tomb {
    next: Option<ElementId>,
    made_in: u64,
}

#[derive(Debug, Default)]
struct Tombs(std::sync::Mutex<HashMap<ElementId, Tomb>>);

impl Tombs {
    fn get_mut(&mut self) -> &mut HashMap<ElementId, Tomb> {
        self.0.get_mut().unwrap_or_else(|e| e.into_inner())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ElementId, Tomb>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Clone for Tombs {
    fn clone(&self) -> Tombs {
        Tombs(std::sync::Mutex::new(self.lock().clone()))
    }
}

#[derive(Clone, Debug)]
enum SeqChange {
    Inserted { pos: usize, len: usize },
    Deleted { pos: usize, ids: Vec<ElementId> },
}

#[derive(Clone, Debug)]
enum Undo {
    RemoveElements {
        pos: usize,
        len: usize,
    },
    Reinsert {
        pos: usize,
        elems: Vec<Elem>,
    },
    RestoreMarks {
        pos: usize,
        name: String,
        prev: Vec<Option<(Scalar, Expand)>>,
    },
    RestoreSlot {
        obj: ObjectId,
        key: String,
        prev: Option<Slot>,
    },
    ForgetObjects(Vec<ObjectId>),
    ListRemove {
        obj: ObjectId,
        index: usize,
    },
    ListReinsert {
        obj: ObjectId,
        index: usize,
        item: (ElementId, Slot),
    },
    UnbindSequence,
    FieldSplice {
        text: ObjectId,
        at: usize,
        inserted: usize,
        removed: Vec<(char, ElementId)>,
    },
}

/// A store that lives in memory only. See the module docs.
#[derive(Clone, Debug)]
pub struct MemoryStore {
    actor: String,
    counter: u64,
    seq: ObjectId,
    elements: Seq,
    objects: HashMap<ObjectId, Object>,
    tombs: Tombs,
    version: u64,
    nonces: Vec<(u64, u64)>,
    dirty: bool,
    journal: Vec<Undo>,
    seq_history: Option<Vec<(u64, SeqChange)>>,
    logging: bool,
    patches: Vec<Patch>,
}

impl MemoryStore {
    fn list_delete(&mut self, obj: &ObjectId, index: usize) -> Result<()> {
        let list = &mut self.list_mut(obj)?.list;
        if index >= list.len() {
            return Err(StoreError::InvalidIndex(index));
        }
        let item = list.remove(index);
        self.touch(Undo::ListReinsert {
            obj: obj.clone(),
            index,
            item,
        });
        self.emit(obj, PatchAction::DeleteSeq { index, len: 1 });
        Ok(())
    }
}

impl Default for MemoryStore {
    fn default() -> Self {
        MemoryStore::new()
    }
}

fn fresh_actor() -> String {
    format!("memory-{:012x}", common::fresh_seed() & 0xffff_ffff_ffff)
}

fn fresh_nonce() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl StoredMark for (Scalar, Expand) {
    fn same_value(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn expand(&self) -> Expand {
        self.1
    }
}

fn visible(marks: &Marks) -> MarkSet {
    marks
        .iter()
        .filter(|(_, (v, _))| !v.is_null())
        .map(|(k, (v, _))| (k.clone(), v.clone()))
        .collect()
}

impl MemoryStore {
    /// The store's short name, `memory`: what a host or a test harness
    /// calls it when it lets someone choose a store.
    pub const NAME: &'static str = "memory";

    /// An empty document: a root map and an unbound sequence. The layout
    /// above it (which root keys exist, what the first block is) is the
    /// caller's to write through the trait.
    pub fn new() -> MemoryStore {
        let mut store = MemoryStore {
            actor: fresh_actor(),
            counter: 0,
            seq: ObjectId::root(),
            elements: Seq::default(),
            objects: HashMap::new(),
            tombs: Tombs::default(),
            version: 0,
            nonces: vec![(fresh_nonce(), 0)],
            dirty: false,
            journal: Vec::new(),
            seq_history: None,
            logging: false,
            patches: Vec::new(),
        };
        store
            .objects
            .insert(ObjectId::root(), Object::new(Kind::Map, None));
        let seq = store.fresh_object_id();
        store
            .objects
            .insert(seq.clone(), Object::new(Kind::Text, None));
        store.seq = seq;
        store
    }

    /// An empty document, as [`MemoryStore::new`], that also keeps the
    /// sequence's history and so answers [`Store::cursor_at_version`] and
    /// [`Store::position_at_version`] (it reports the `history`
    /// capability). The history grows with every insertion and deletion
    /// for the store's life and is copied by `clone_with_new_actor`; for
    /// tests and hosts that want those reads.
    pub fn with_history() -> MemoryStore {
        MemoryStore {
            seq_history: Some(Vec::new()),
            ..MemoryStore::new()
        }
    }

    fn fresh(&mut self) -> String {
        self.counter += 1;
        format!("{}@{}", self.counter, self.actor)
    }

    fn fresh_element_id(&mut self) -> ElementId {
        ElementId::from(self.fresh())
    }

    fn fresh_object_id(&mut self) -> ObjectId {
        ObjectId::from(self.fresh())
    }

    fn touch(&mut self, undo: Undo) {
        self.dirty = true;
        self.journal.push(undo);
    }

    fn emit(&mut self, obj: &ObjectId, action: PatchAction) {
        if self.logging {
            let patch = common::patch_at(self, obj, action);
            self.patches.push(patch);
        }
    }

    fn index_of(&self, id: &ElementId) -> Option<usize> {
        self.elements.position_of(id)
    }

    fn inherited(&self, pos: usize) -> Marks {
        let left = pos
            .checked_sub(1)
            .and_then(|p| self.elements.get(p))
            .map(|e| &e.marks);
        let right = self.elements.get(pos).map(|e| &e.marks);
        common::inherited(left, right)
    }

    fn map_mut(&mut self, obj: &ObjectId) -> Result<&mut Object> {
        let o = self
            .objects
            .get_mut(obj)
            .ok_or_else(|| StoreError::NoSuchObject(obj.clone()))?;
        if o.kind != Kind::Map {
            return Err(StoreError::WrongKind(obj.clone()));
        }
        Ok(o)
    }

    fn list_mut(&mut self, obj: &ObjectId) -> Result<&mut Object> {
        let o = self
            .objects
            .get_mut(obj)
            .ok_or_else(|| StoreError::NoSuchObject(obj.clone()))?;
        if o.kind != Kind::List {
            return Err(StoreError::WrongKind(obj.clone()));
        }
        Ok(o)
    }

    fn entry_of(&self, slot: &Slot) -> Entry {
        match slot {
            Slot::Scalar(s) => Entry::Scalar(s.clone()),
            Slot::Object(id) => Entry::Object(
                id.clone(),
                self.objects.get(id).map_or(Kind::Map, |o| o.kind),
            ),
        }
    }

    fn put_slot(&mut self, obj: &ObjectId, key: &str, slot: Slot) -> Result<()> {
        let prev = self.map_mut(obj)?.map.insert(key.to_owned(), slot.clone());
        self.touch(Undo::RestoreSlot {
            obj: obj.clone(),
            key: key.to_owned(),
            prev,
        });
        let value = self.entry_of(&slot);
        self.emit(
            obj,
            PatchAction::PutMap {
                key: key.to_owned(),
                value,
            },
        );
        Ok(())
    }

    fn create_object(&mut self, kind: Kind, parent: Parent) -> ObjectId {
        let id = self.fresh_object_id();
        self.objects
            .insert(id.clone(), Object::new(kind, Some(parent)));
        self.touch(Undo::ForgetObjects(vec![id.clone()]));
        id
    }

    fn hydrate_slot(&self, slot: &Slot) -> Result<Value> {
        match slot {
            Slot::Scalar(s) => Ok(Value::Scalar(s.clone())),
            Slot::Object(id) => self.hydrate(id),
        }
    }

    fn nonce_at(&self, version: u64) -> u64 {
        let at = self.nonces.partition_point(|(_, from)| *from <= version);
        self.nonces[at.saturating_sub(1)].0
    }

    fn current_version(&self) -> Version {
        let mut bytes = self.nonce_at(self.version).to_be_bytes().to_vec();
        bytes.extend_from_slice(&self.version.to_be_bytes());
        Version::from_bytes(bytes)
    }

    fn note_seq(&mut self, change: SeqChange) {
        if let Some(history) = &mut self.seq_history {
            history.push((self.version + 1, change));
        }
    }

    fn ids_at(&self, version: &Version) -> Result<Vec<ElementId>> {
        let history = self.seq_history.as_ref().ok_or(StoreError::Unsupported(
            "reads at a version; this in-memory store keeps no history (MemoryStore::with_history)",
        ))?;
        let not_ours = StoreError::Unsupported("a version that is not this store's");
        let bytes = version.as_bytes();
        if bytes.len() != 16 {
            return Err(not_ours);
        }
        let (nonce, at) = bytes.split_at(8);
        let nonce = u64::from_be_bytes(nonce.try_into().expect("eight bytes"));
        let at = u64::from_be_bytes(at.try_into().expect("eight bytes"));
        if at > self.version {
            return Err(StoreError::Unsupported(
                "a version this store has not reached",
            ));
        }
        if self.nonce_at(at) != nonce {
            return Err(not_ours);
        }
        let mut ids: Vec<ElementId> = self.elements.iter().map(|e| e.id.clone()).collect();
        for (made_in, change) in history.iter().rev() {
            if *made_in <= at {
                break;
            }
            match change {
                SeqChange::Inserted { pos, len } => {
                    ids.drain(*pos..*pos + *len);
                }
                SeqChange::Deleted { pos, ids: gone } => {
                    ids.splice(*pos..*pos, gone.iter().cloned());
                }
            }
        }
        Ok(ids)
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn forget_mark(&mut self, range: Range<usize>, name: &str) {
        let mut prev = Vec::with_capacity(range.len());
        for e in self.elements.range_mut(range.clone()) {
            prev.push(e.marks.remove(name));
        }
        self.touch(Undo::RestoreMarks {
            pos: range.start,
            name: name.to_owned(),
            prev,
        });
        let seq = self.seq.clone();
        self.emit(
            &seq,
            PatchAction::Mark {
                ranges: vec![(range, name.to_owned(), None)],
            },
        );
    }

    fn apply_undo(&mut self, undo: Undo) {
        match undo {
            Undo::RemoveElements { pos, len } => {
                self.elements.remove(pos..pos + len);
            }
            Undo::Reinsert { pos, elems } => {
                for e in &elems {
                    self.tombs.get_mut().remove(&e.id);
                }
                self.elements.insert(pos, elems);
            }
            Undo::RestoreMarks { pos, name, prev } => {
                let range = pos..pos + prev.len();
                for (e, p) in self.elements.range_mut(range).zip(prev) {
                    let marks = &mut e.marks;
                    match p {
                        Some(v) => {
                            marks.insert(name.clone(), v);
                        }
                        None => {
                            marks.remove(&name);
                        }
                    }
                }
            }
            Undo::RestoreSlot { obj, key, prev } => {
                if let Some(o) = self.objects.get_mut(&obj) {
                    match prev {
                        Some(slot) => {
                            o.map.insert(key, slot);
                        }
                        None => {
                            o.map.remove(&key);
                        }
                    }
                }
            }
            Undo::ForgetObjects(ids) => {
                for id in ids {
                    self.objects.remove(&id);
                }
            }
            Undo::ListRemove { obj, index } => {
                if let Some(o) = self.objects.get_mut(&obj) {
                    o.list.remove(index);
                }
            }
            Undo::ListReinsert { obj, index, item } => {
                if let Some(o) = self.objects.get_mut(&obj) {
                    o.list.insert(index, item);
                }
            }
            Undo::UnbindSequence => {
                if let Some(o) = self.objects.get_mut(&self.seq) {
                    o.parent = None;
                }
            }
            Undo::FieldSplice {
                text,
                at,
                inserted,
                removed,
            } => {
                if let Some(o) = self.objects.get_mut(&text) {
                    let t = &mut o.text;
                    t.chars.drain(at..at + inserted);
                    t.ids.drain(at..at + inserted);
                    for (k, (c, id)) in removed.into_iter().enumerate() {
                        t.tombs.remove(&id);
                        t.chars.insert(at + k, c);
                        t.ids.insert(at + k, id);
                    }
                }
            }
        }
    }

    fn field(&self, text: &ObjectId) -> Result<&FieldText> {
        let o = self
            .objects
            .get(text)
            .ok_or_else(|| StoreError::NoSuchObject(text.clone()))?;
        if o.kind != Kind::Text || *text == self.seq {
            return Err(StoreError::WrongKind(text.clone()));
        }
        Ok(&o.text)
    }
}

impl Store for MemoryStore {
    fn len(&self) -> usize {
        self.elements.len()
    }

    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)> {
        self.elements.get(pos).map(|e| (e.element(), e.id.clone()))
    }

    fn element_ids(&self, range: Range<usize>) -> Vec<ElementId> {
        self.elements.range(range).map(|e| e.id.clone()).collect()
    }

    fn insert_text(&mut self, pos: usize, text: &str) -> Result<Vec<ElementId>> {
        if pos > self.elements.len() {
            return Err(StoreError::InvalidPosition(pos));
        }
        if text.is_empty() {
            return Ok(Vec::new());
        }
        let marks = self.inherited(pos);
        let mut elems = Vec::new();
        let mut ids = Vec::new();
        for c in text.chars() {
            let id = self.fresh_element_id();
            ids.push(id.clone());
            elems.push(Elem {
                id,
                n: self.counter,
                kind: ElemKind::Char(c),
                marks: marks.clone(),
            });
        }
        let n = elems.len();
        self.elements.insert(pos, elems);
        self.touch(Undo::RemoveElements { pos, len: n });
        self.note_seq(SeqChange::Inserted { pos, len: n });
        let seq = self.seq.clone();
        self.emit(
            &seq,
            PatchAction::SpliceText {
                index: pos,
                text: text.to_owned(),
                marks: visible(&marks),
            },
        );
        Ok(ids)
    }

    fn delete(&mut self, pos: usize, len: usize) -> Result<()> {
        if pos
            .checked_add(len)
            .is_none_or(|end| end > self.elements.len())
        {
            return Err(StoreError::InvalidRange(pos..pos.saturating_add(len)));
        }
        if len == 0 {
            return Ok(());
        }
        let removed = self.elements.remove(pos..pos + len);
        let next = self.elements.get(pos).map(|e| e.id.clone());
        for e in &removed {
            let tomb = Tomb {
                next: next.clone(),
                made_in: self.version + 1,
            };
            self.tombs.get_mut().insert(e.id.clone(), tomb);
        }
        let ids = removed.iter().map(|e| e.id.clone()).collect();
        self.note_seq(SeqChange::Deleted { pos, ids });
        self.touch(Undo::Reinsert {
            pos,
            elems: removed,
        });
        let seq = self.seq.clone();
        self.emit(&seq, PatchAction::DeleteSeq { index: pos, len });
        Ok(())
    }

    fn insert_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)> {
        if pos > self.elements.len() {
            return Err(StoreError::InvalidPosition(pos));
        }
        crate::store::read::check_marker_depth(map)?;
        let marker = self.create_object(Kind::Map, Parent::Content);
        let n = self.counter;
        let marks = self.inherited(pos);
        self.elements.insert(
            pos,
            vec![Elem {
                id: marker.as_element(),
                n,
                kind: ElemKind::Block(marker.clone()),
                marks,
            }],
        );
        self.touch(Undo::RemoveElements { pos, len: 1 });
        self.note_seq(SeqChange::Inserted { pos, len: 1 });
        let seq = self.seq.clone();
        self.emit(
            &seq,
            PatchAction::Insert {
                index: pos,
                values: vec![(
                    Entry::Object(marker.clone(), Kind::Map),
                    marker.as_element(),
                )],
            },
        );
        let created = common::put_entries(self, &marker, map)?;
        Ok((marker, created))
    }

    fn spans(&self) -> Vec<Segment> {
        let elems = self.elements.iter().map(|e| (&e.kind, visible(&e.marks)));
        common::spans(self, elems)
    }

    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()> {
        if range.start > range.end || range.end > self.elements.len() {
            return Err(StoreError::InvalidRange(range));
        }
        if range.is_empty() {
            return Ok(());
        }
        let stored = value.clone().unwrap_or(Scalar::Null);
        let mut prev = Vec::with_capacity(range.len());
        for e in self.elements.range_mut(range.clone()) {
            prev.push(e.marks.insert(name.to_owned(), (stored.clone(), expand)));
        }
        self.touch(Undo::RestoreMarks {
            pos: range.start,
            name: name.to_owned(),
            prev,
        });
        let seq = self.seq.clone();
        self.emit(
            &seq,
            PatchAction::Mark {
                ranges: vec![(range, name.to_owned(), value)],
            },
        );
        Ok(())
    }

    fn marks_at(&self, pos: usize) -> MarkSet {
        self.elements
            .get(pos)
            .map(|e| visible(&e.marks))
            .unwrap_or_default()
    }

    fn object_kind(&self, obj: &ObjectId) -> Option<Kind> {
        self.objects.get(obj).map(|o| o.kind)
    }

    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>> {
        if obj.is_root() {
            return Some(Vec::new());
        }
        let mut chain = Vec::new();
        let mut cur = obj.clone();
        loop {
            if chain.len() > self.objects.len() {
                return None;
            }
            let o = self.objects.get(&cur)?;
            let step = match o.parent.as_ref()? {
                Parent::Map(p, key) => {
                    let slot = self.objects.get(p)?.map.get(key)?;
                    if *slot != Slot::Object(cur.clone()) {
                        return None;
                    }
                    (p.clone(), PathKey::Key(key.clone()))
                }
                Parent::List(p) => {
                    let index = self
                        .objects
                        .get(p)?
                        .list
                        .iter()
                        .position(|(_, slot)| *slot == Slot::Object(cur.clone()))?;
                    (p.clone(), PathKey::Index(index))
                }
                Parent::Content => {
                    let index = self.elements.position_of(&cur.as_element())?;
                    let at = self.elements.get(index)?;
                    if at.kind != ElemKind::Block(cur.clone()) {
                        return None;
                    }
                    (self.seq.clone(), PathKey::Index(index))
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
        let o = self.objects.get(obj)?;
        let slot = match (o.kind, key) {
            (Kind::Map, At::Key(key)) => o.map.get(key)?,
            (Kind::List, At::Index(index)) => &o.list.get(index)?.1,
            _ => return None,
        };
        Some(self.entry_of(slot))
    }

    fn put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        if let Some(Slot::Scalar(held)) = self.map_mut(obj)?.map.get(key)
            && *held == value
        {
            return Ok(());
        }
        self.put_slot(obj, key, Slot::Scalar(value))
    }

    fn put_object(&mut self, obj: &ObjectId, key: &str, kind: Kind) -> Result<ObjectId> {
        self.map_mut(obj)?;
        if kind != Kind::Text {
            crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        }
        let id = match kind {
            Kind::Text => {
                if !obj.is_root() {
                    return Err(StoreError::Unsupported(
                        "a text sequence under a map other than the root",
                    ));
                }
                let seq = self.seq.clone();
                let bound = self.objects.get(&seq).is_some_and(|o| o.parent.is_some());
                if bound {
                    return Err(StoreError::Unsupported(
                        "a second text sequence; a document has one",
                    ));
                }
                if let Some(o) = self.objects.get_mut(&seq) {
                    o.parent = Some(Parent::Map(obj.clone(), key.to_owned()));
                }
                self.touch(Undo::UnbindSequence);
                seq
            }
            Kind::Map | Kind::List => {
                self.create_object(kind, Parent::Map(obj.clone(), key.to_owned()))
            }
        };
        self.put_slot(obj, key, Slot::Object(id.clone()))?;
        Ok(id)
    }

    fn delete_key(&mut self, obj: &ObjectId, key: At<'_>) -> Result<()> {
        let key = match key {
            At::Key(key) => key,
            At::Index(index) => return self.list_delete(obj, index),
        };
        let Some(prev) = self.map_mut(obj)?.map.remove(key) else {
            return Ok(());
        };
        self.touch(Undo::RestoreSlot {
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
        match self.objects.get(obj) {
            Some(o) if o.kind == Kind::Map => o.map.keys().cloned().collect(),
            _ => Vec::new(),
        }
    }

    fn hydrate(&self, obj: &ObjectId) -> Result<Value> {
        let o = self
            .objects
            .get(obj)
            .ok_or_else(|| StoreError::NoSuchObject(obj.clone()))?;
        match o.kind {
            Kind::Map => {
                let mut map = Map::new();
                for (key, slot) in &o.map {
                    map.insert(key.clone(), self.hydrate_slot(slot)?);
                }
                Ok(Value::Map(map))
            }
            Kind::List => {
                let mut list = Vec::with_capacity(o.list.len());
                for (_, slot) in &o.list {
                    list.push(self.hydrate_slot(slot)?);
                }
                Ok(Value::List(list))
            }
            Kind::Text if *obj != self.seq => Ok(Value::Text(o.text.chars.iter().collect())),
            Kind::Text => Err(StoreError::Unsupported(
                "hydrating the text sequence; read it with spans()",
            )),
        }
    }

    fn list_insert(&mut self, obj: &ObjectId, index: usize, value: Scalar) -> Result<ElementId> {
        let len = self.list_mut(obj)?.list.len();
        if index > len {
            return Err(StoreError::InvalidIndex(index));
        }
        let id = self.fresh_element_id();
        self.list_mut(obj)?
            .list
            .insert(index, (id.clone(), Slot::Scalar(value.clone())));
        self.touch(Undo::ListRemove {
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

    fn list_insert_object(
        &mut self,
        list: &ObjectId,
        index: usize,
        kind: Kind,
    ) -> Result<ObjectId> {
        if kind == Kind::Text {
            return Err(StoreError::Unsupported("a text in a list"));
        }
        if index > self.list_mut(list)?.list.len() {
            return Err(StoreError::InvalidIndex(index));
        }
        crate::store::read::check_depth(crate::store::read::depth_of(self, list), 1)?;
        let child = self.create_object(kind, Parent::List(list.clone()));
        let elem = self.fresh_element_id();
        self.list_mut(list)?
            .list
            .insert(index, (elem.clone(), Slot::Object(child.clone())));
        self.touch(Undo::ListRemove {
            obj: list.clone(),
            index,
        });
        let entry = self.entry_of(&Slot::Object(child.clone()));
        self.emit(
            list,
            PatchAction::Insert {
                index,
                values: vec![(entry, elem)],
            },
        );
        Ok(child)
    }

    fn list_ids(&self, obj: &ObjectId) -> Vec<ElementId> {
        match self.objects.get(obj) {
            Some(o) if o.kind == Kind::List => o.list.iter().map(|(id, _)| id.clone()).collect(),
            _ => Vec::new(),
        }
    }

    fn text_object_create(&mut self, obj: &ObjectId, key: &str) -> Result<ObjectId> {
        self.map_mut(obj)?;
        if obj.is_root() {
            return Err(StoreError::Unsupported(
                "a field text at a key of the root, where the sequence goes",
            ));
        }
        crate::store::read::check_depth(crate::store::read::depth_of(self, obj), 1)?;
        let id = self.create_object(Kind::Text, Parent::Map(obj.clone(), key.to_owned()));
        self.put_slot(obj, key, Slot::Object(id.clone()))?;
        Ok(id)
    }

    fn text_object_read(&self, text: &ObjectId) -> Result<String> {
        Ok(self.field(text)?.chars.iter().collect())
    }

    fn text_object_splice(
        &mut self,
        text: &ObjectId,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<Vec<ElementId>> {
        let len = self.field(text)?.chars.len();
        if at.checked_add(delete).is_none_or(|end| end > len) {
            return Err(StoreError::InvalidRange(at..at.saturating_add(delete)));
        }
        let fresh: Vec<ElementId> = insert.chars().map(|_| self.fresh_element_id()).collect();
        let o = self
            .objects
            .get_mut(text)
            .expect("a field text: checked above");
        let t = &mut o.text;
        let after = t.ids.get(at + delete).cloned();
        let removed: Vec<(char, ElementId)> = t
            .chars
            .drain(at..at + delete)
            .zip(t.ids.drain(at..at + delete))
            .collect();
        for (_, id) in &removed {
            t.tombs.insert(id.clone(), after.clone());
        }
        for (k, (c, id)) in insert.chars().zip(&fresh).enumerate() {
            t.chars.insert(at + k, c);
            t.ids.insert(at + k, id.clone());
        }
        if delete == 0 && fresh.is_empty() {
            return Ok(fresh);
        }
        self.touch(Undo::FieldSplice {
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
        Ok(fresh)
    }

    fn text_object_ids(&self, text: &ObjectId, range: Range<usize>) -> Vec<ElementId> {
        let Ok(t) = self.field(text) else {
            return Vec::new();
        };
        let end = range.end.min(t.ids.len());
        t.ids
            .get(range.start.min(end)..end)
            .map(<[ElementId]>::to_vec)
            .unwrap_or_default()
    }

    fn text_object_position(&self, text: &ObjectId, cursor: &Cursor) -> Result<usize> {
        self.field(text)?
            .position(cursor)
            .ok_or_else(|| StoreError::InvalidCursor(cursor.to_string()))
    }

    fn cursor_at(&self, pos: usize, side: Side) -> Result<Cursor> {
        match self.elements.get(pos) {
            Some(e) => Ok(Cursor::At(e.id.clone(), side)),
            None if pos == self.elements.len() => Ok(Cursor::End),
            None => Err(StoreError::InvalidPosition(pos)),
        }
    }

    fn cursor_at_version(&self, pos: usize, side: Side, version: &Version) -> Result<Cursor> {
        let ids = self.ids_at(version)?;
        match ids.get(pos) {
            Some(id) => Ok(Cursor::At(id.clone(), side)),
            None if pos == ids.len() => Ok(Cursor::End),
            None => Err(StoreError::InvalidPosition(pos)),
        }
    }

    fn position(&self, cursor: &Cursor) -> Result<usize> {
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(self.elements.len()),
            Cursor::At(id, side) => (id, *side),
        };
        if let Some(index) = self.index_of(id) {
            return Ok(index);
        }
        let mut tombs = self.tombs.lock();
        let mut walked = vec![id.clone()];
        let (place, survivor) = loop {
            let cur = walked
                .last()
                .expect("the walk starts at the cursor's element");
            let tomb = tombs
                .get(cur)
                .ok_or_else(|| StoreError::InvalidCursor(cursor.to_string()))?;
            match &tomb.next {
                None => break (self.elements.len(), None),
                Some(next) => match self.index_of(next) {
                    Some(index) => break (index, Some(next.clone())),
                    None => walked.push(next.clone()),
                },
            }
        };
        let settled = walked[1..]
            .iter()
            .all(|w| tombs.get(w).is_some_and(|t| t.made_in <= self.version));
        if walked.len() > 1 && settled && self.seq_history.is_none() {
            for w in &walked {
                if let Some(tomb) = tombs.get_mut(w) {
                    tomb.next = survivor.clone();
                }
            }
        }
        drop(tombs);
        Ok(match side {
            Side::After => place,
            Side::Before => place.saturating_sub(1),
        })
    }

    fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        let ids = self.ids_at(version)?;
        let (id, side) = match cursor {
            Cursor::Start => return Ok(0),
            Cursor::End => return Ok(ids.len()),
            Cursor::At(id, side) => (id, *side),
        };
        let index_of = |id: &ElementId| ids.iter().position(|e| e == id);
        if let Some(index) = index_of(id) {
            return Ok(index);
        }
        let tombs = self.tombs.lock();
        let mut cur = id;
        let place = loop {
            let tomb = tombs
                .get(cur)
                .ok_or_else(|| StoreError::InvalidCursor(cursor.to_string()))?;
            match &tomb.next {
                None => break ids.len(),
                Some(next) => match index_of(next) {
                    Some(index) => break index,
                    None => cur = next,
                },
            }
        };
        Ok(match side {
            Side::After => place,
            Side::Before => place.saturating_sub(1),
        })
    }

    fn version(&mut self) -> Version {
        self.commit();
        self.current_version()
    }

    fn actor(&self) -> String {
        self.actor.clone()
    }

    fn commit(&mut self) {
        self.journal.clear();
        if self.dirty {
            self.version += 1;
            self.dirty = false;
        }
    }

    fn abandon(&mut self) -> Vec<Replaced> {
        let journal = std::mem::take(&mut self.journal);
        for undo in journal.into_iter().rev() {
            self.apply_undo(undo);
        }
        if let Some(history) = &mut self.seq_history {
            while history
                .last()
                .is_some_and(|(made_in, _)| *made_in > self.version)
            {
                history.pop();
            }
        }
        self.dirty = false;
        self.patches.clear();
        self.logging = false;
        Vec::new()
    }

    fn begin_log(&mut self) {
        self.logging = true;
    }

    fn take_patches(&mut self) -> Vec<Patch> {
        self.logging = false;
        std::mem::take(&mut self.patches)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::NONE
            .with_history(self.seq_history.is_some())
            .with_field_texts(true)
    }

    fn clone_with_new_actor(&self) -> Box<dyn Store> {
        let mut copy = self.clone();
        copy.actor = fresh_actor();
        copy.nonces.push((fresh_nonce(), copy.version + 1));
        Box::new(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::testing::{layout, text};

    #[test]
    fn a_resolve_shortens_the_tombstone_chain_it_walked() {
        let mut store = MemoryStore::new();
        layout(&mut store);
        store.insert_text(1, "abcdefgh").unwrap();
        store.commit();
        let a = store.cursor_at(1, Side::After).unwrap();
        let first = store.element_ids(1..2)[0].clone();
        for _ in 0..5 {
            store.delete(1, 1).unwrap();
            store.commit();
        }
        let survivor = store.element_ids(1..2)[0].clone();
        assert_eq!(text(&store), "\u{fffc}fgh");
        assert_eq!(store.position(&a), Ok(1));
        assert_eq!(
            store.tombs.lock()[&first].next.as_ref(),
            Some(&survivor),
            "straight to the f"
        );
        assert_eq!(store.position(&a), Ok(1));

        store.delete(1, 1).unwrap();
        assert_eq!(store.position(&a), Ok(1), "the g now");
        assert_eq!(store.tombs.lock()[&first].next.as_ref(), Some(&survivor));
        store.abandon();
        assert_eq!(store.position(&a), Ok(1), "the f again");
        assert_eq!(store.element_ids(1..2)[0], survivor);
    }

    #[test]
    fn the_sequence_is_not_bound_under_its_own_marker() {
        let mut store = MemoryStore::new();
        let (marker, created) = store
            .insert_block(0, &crate::store::testing::paragraph())
            .unwrap();
        let attrs = &created.iter().find(|(k, _)| k == "attrs").unwrap().1;
        for map in [&marker, attrs] {
            assert!(matches!(
                store.put_object(map, "x", Kind::Text),
                Err(StoreError::Unsupported(_))
            ));
            assert_eq!(store.path_of(map), None, "the sequence is bound nowhere");
        }
    }
}
