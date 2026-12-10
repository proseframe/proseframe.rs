use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use crate::store::{
    ElementId, Entry, Kind, MarkSet, ObjectId, Patch, PatchAction, Result, Scalar, Store,
};
use yrs::block::ItemContent;
use yrs::types::text::{ChangeKind, YChange};
use yrs::types::{Change, Delta, EntryChange, Event, Events, TypeRef};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{
    Any, Array as _, Assoc, BranchID, ClientID, DeepObservable, ID, IdSet, IndexedSequence,
    Map as _, Out, ReadTxn, Snapshot, StateVector, StickyIndex, Text as _, TextRef, Transact,
    TransactionMut, Update,
};

use crate::store::yrs::convert::{MarkVal, Marks, any_to_mark, id_str, visible};
use crate::store::yrs::seq::{Elem, ElemKind, Seq};
use crate::store::yrs::{Parent, YrsStore, entry_of, obj_id_of, yerr};
use crate::store::yrs::{diff, update};

#[derive(Debug)]
enum Content {
    Text(String),
    Map,
    Other,
}

#[derive(Debug)]
struct Struct {
    start: u32,
    len: u32,
    content: Content,
}

#[derive(Debug, Default)]
pub(super) struct Structs {
    by_client: HashMap<ClientID, Vec<Struct>>,
    /// How many structs the update holds.
    pub count: usize,
    /// It holds a format item: marks may change anywhere.
    pub formats: bool,
}

impl Structs {
    fn of(blocks: &[update::Block]) -> Structs {
        let mut out = Structs::default();
        for block in blocks {
            if block.len == 0 {
                continue;
            }
            let content = match block.item.as_ref().map(|i| &i.content) {
                Some(ItemContent::String(s)) => Content::Text(s.as_str().to_owned()),
                Some(ItemContent::Type(b)) if *b.type_ref() == TypeRef::Map => Content::Map,
                Some(ItemContent::Format(..)) => {
                    out.formats = true;
                    Content::Other
                }
                _ => Content::Other,
            };
            out.by_client.entry(block.client).or_default().push(Struct {
                start: block.start,
                len: block.len,
                content,
            });
            out.count += 1;
        }
        out
    }

    pub(super) fn text_from(&self, id: &ID) -> Option<Vec<(u32, char)>> {
        let list = self.by_client.get(&id.client)?;
        let at = list.partition_point(|s| s.start + s.len <= id.clock);
        let s = list.get(at)?;
        if id.clock < s.start {
            return None;
        }
        let Content::Text(text) = &s.content else {
            return None;
        };
        let mut clock = s.start;
        let mut out = Vec::new();
        for c in text.chars() {
            if clock >= id.clock {
                out.push((clock, c));
            }
            clock += c.len_utf16() as u32;
        }
        (out.first().map(|f| f.0) == Some(id.clock)).then_some(out)
    }

    fn made(&self) -> impl Iterator<Item = (ID, Option<char>)> + '_ {
        self.by_client.iter().flat_map(|(client, list)| {
            list.iter().flat_map(move |s| {
                let units: Vec<(ID, Option<char>)> = match &s.content {
                    Content::Text(text) => {
                        let mut clock = s.start;
                        text.chars()
                            .map(|c| {
                                let id = ID::new(*client, clock);
                                clock += c.len_utf16() as u32;
                                (id, Some(c))
                            })
                            .collect()
                    }
                    Content::Map => vec![(ID::new(*client, s.start), None)],
                    Content::Other => Vec::new(),
                };
                units
            })
        })
    }
}

#[derive(Debug)]
pub(super) enum TextOp {
    Retain(u32, Vec<(String, Option<MarkVal>)>),
    Delete(u32),
    Text(String, Marks),
    Marker(ID, Marks),
}

#[derive(Debug)]
pub(super) enum MapChange {
    Put(Entry),
    Removed,
}

#[derive(Debug)]
pub(super) enum ListOp {
    Retain(u32),
    Delete(u32),
    Insert(Vec<Entry>),
}

#[derive(Debug, Default)]
pub(super) struct Seen {
    /// The sequence, as the store found it before the merge: a text
    /// event on any other text is a field text's.
    pub seq: Option<ObjectId>,
    /// The sequence's change, and how (or the change of a text when there
    /// is no sequence).
    pub text: Option<(ObjectId, Vec<TextOp>)>,
    /// How many times a text event named the sequence (more than one is a
    /// sequence the store cannot follow).
    pub texts: usize,
    /// The field texts that changed, each once.
    pub fields: Vec<ObjectId>,
    pub maps: Vec<(ObjectId, Vec<(String, MapChange)>)>,
    pub lists: Vec<(ObjectId, Vec<ListOp>)>,
    /// An event of a kind the adapter never writes (XML, a weak link), or
    /// an embed in the text that is not a map.
    pub foreign: bool,
    /// Read the text's delta (one walk of the text); without it the text
    /// event only says the text changed.
    pub want_delta: bool,
}

fn marks_of(attrs: Option<&yrs::types::Attrs>) -> Marks {
    attrs
        .map(|a| {
            a.iter()
                .filter(|(_, v)| !matches!(v, Any::Null | Any::Undefined))
                .map(|(k, v)| (k.to_string(), any_to_mark(v)))
                .collect()
        })
        .unwrap_or_default()
}

impl Seen {
    fn record(&mut self, txn: &TransactionMut, events: &Events) {
        for event in events.iter() {
            match event {
                Event::Text(e) => {
                    let target = obj_id_of(e.target().as_ref());
                    if self.seq.as_ref().is_some_and(|seq| *seq != target) {
                        if !self.fields.contains(&target) {
                            self.fields.push(target);
                        }
                        continue;
                    }
                    self.texts += 1;
                    if !self.want_delta {
                        self.text = Some((obj_id_of(e.target().as_ref()), Vec::new()));
                        continue;
                    }
                    let mut ops = Vec::new();
                    for d in e.delta(txn) {
                        ops.push(match d {
                            Delta::Retain(n, attrs) => {
                                let mut changed: Vec<(String, Option<MarkVal>)> = attrs
                                    .iter()
                                    .flat_map(|a| a.iter())
                                    .map(|(k, v)| {
                                        let v = match v {
                                            Any::Null | Any::Undefined => None,
                                            v => Some(any_to_mark(v)),
                                        };
                                        (k.to_string(), v)
                                    })
                                    .collect();
                                changed.sort_by(|a, b| a.0.cmp(&b.0));
                                TextOp::Retain(*n, changed)
                            }
                            Delta::Deleted(n) => TextOp::Delete(*n),
                            Delta::Inserted(Out::Any(Any::String(s)), attrs) => {
                                TextOp::Text(s.to_string(), marks_of(attrs.as_deref()))
                            }
                            Delta::Inserted(Out::YMap(m), attrs) => match m.as_ref().id() {
                                BranchID::Nested(id) => {
                                    TextOp::Marker(id, marks_of(attrs.as_deref()))
                                }
                                BranchID::Root(_) => {
                                    self.foreign = true;
                                    continue;
                                }
                            },
                            Delta::Inserted(..) => {
                                self.foreign = true;
                                continue;
                            }
                        });
                    }
                    self.text = Some((obj_id_of(e.target().as_ref()), ops));
                }
                Event::Map(e) => {
                    let mut changes: Vec<(String, MapChange)> = e
                        .keys(txn)
                        .iter()
                        .map(|(k, c)| {
                            let change = match c {
                                EntryChange::Inserted(v) | EntryChange::Updated(_, v) => {
                                    MapChange::Put(entry_of(v))
                                }
                                EntryChange::Removed(_) => MapChange::Removed,
                            };
                            (k.to_string(), change)
                        })
                        .collect();
                    changes.sort_by(|a, b| a.0.cmp(&b.0));
                    self.maps.push((obj_id_of(e.target().as_ref()), changes));
                }
                Event::Array(e) => {
                    let ops = e
                        .delta(txn)
                        .iter()
                        .map(|c| match c {
                            Change::Retain(n) => ListOp::Retain(*n),
                            Change::Removed(n) => ListOp::Delete(*n),
                            Change::Added(values) => {
                                ListOp::Insert(values.iter().map(entry_of).collect())
                            }
                        })
                        .collect();
                    self.lists.push((obj_id_of(e.target().as_ref()), ops));
                }
                _ => self.foreign = true,
            }
        }
    }
}

pub(super) type Sink = Arc<Mutex<Seen>>;

pub(super) fn observer(sink: Sink) -> impl FnMut(&TransactionMut, &Events) + Send + Sync + 'static {
    move |txn, events| {
        let mut seen = sink.lock().unwrap_or_else(|e| e.into_inner());
        seen.record(txn, events);
    }
}

const OBSERVER: &str = "proseframe-merge";

const MAX_STRUCTS: usize = 256;

#[derive(Debug)]
struct Fallback(&'static str);

#[derive(Clone, Copy)]
enum ChainEnd {
    Keyed,
    Local(ID),
    Elsewhere,
}

type Action = (ObjectId, PatchAction);

type Created = (ObjectId, Kind, Parent);

fn shown(m: Option<&MarkVal>) -> Option<Scalar> {
    m.and_then(|m| m.value.clone()).filter(|v| !v.is_null())
}

fn ids_for(
    text: &TextRef,
    txn: &impl ReadTxn,
    structs: &Structs,
    deleted: &IdSet,
    mut at: u32,
    s: &str,
) -> Option<Vec<ID>> {
    let want: Vec<char> = s.chars().collect();
    let mut ids = Vec::with_capacity(want.len());
    while ids.len() < want.len() {
        let first = *text.sticky_index(txn, at, Assoc::After)?.id()?;
        let mut took = false;
        for (clock, c) in structs.text_from(&first)? {
            let Some(&expected) = want.get(ids.len()) else {
                break;
            };
            let unit = ID::new(first.client, clock);
            if deleted.contains(&unit) {
                continue;
            }
            if c != expected {
                break;
            }
            ids.push(unit);
            at += c.len_utf16() as u32;
            took = true;
        }
        if !took {
            return None;
        }
    }
    Some(ids)
}

pub(super) fn covers(outer: &IdSet, inner: &IdSet) -> bool {
    let theirs: HashMap<ClientID, Vec<Range<u32>>> = outer
        .iter()
        .map(|(client, ranges)| (*client, ranges.iter().cloned().collect()))
        .collect();
    inner.iter().all(|(client, ranges)| {
        let Some(outer) = theirs.get(client) else {
            return ranges.is_empty();
        };
        let mut k = 0;
        ranges.iter().all(|r| {
            while k < outer.len() && outer[k].end <= r.start {
                k += 1;
            }
            let mut reach = match outer.get(k) {
                Some(o) if o.start <= r.start => o.end,
                _ => return false,
            };
            let mut j = k + 1;
            while reach < r.end {
                match outer.get(j) {
                    Some(o) if o.start <= reach => reach = reach.max(o.end),
                    _ => return false,
                }
                j += 1;
            }
            true
        })
    })
}

impl YrsStore {
    pub(super) fn merge_update(&mut self, bytes: &[u8], other: &YrsStore) -> Result<()> {
        let parts = update::read_parts(bytes);
        let mut updates = self.removals_of_own_keys_apart(bytes, parts.as_ref())?;
        let structs = parts
            .map(|(blocks, _)| Structs::of(&blocks))
            .filter(|s| s.count <= MAX_STRUCTS);
        let Some(structs) = structs else {
            #[cfg(test)]
            {
                self.last_merge = "whole";
            }
            return self.merge_whole(updates);
        };
        let removals = (updates.len() > 1).then(|| updates.pop()).flatten();
        let update = updates.pop().expect("an update to apply");
        if self.seq.is_some() {
            self.seq_mut();
        }
        let mut fast = self.behind(other, &structs);
        let sink: Sink = Arc::default();
        sink.lock().unwrap_or_else(|e| e.into_inner()).seq = self.seq_id();
        let before = self.doc.transact().state_vector();
        self.root
            .observe_deep(OBSERVER, observer(Arc::clone(&sink)));
        let applied = {
            let mut txn = self.doc.transact_mut();
            let applied = txn.apply_update(update).map_err(yerr);
            let changed = !txn.insert_set().is_empty() || !txn.delete_set().is_empty();
            let deleted = txn.delete_set().clone();
            fast = fast
                && applied.is_ok()
                && self.deletes_are_elements(&txn, txn.insert_set(), &deleted);
            sink.lock().unwrap_or_else(|e| e.into_inner()).want_delta = !fast;
            self.versions.note_deletes(&deleted);
            drop(txn);
            applied.and_then(|()| match removals {
                Some(removals) => {
                    let mut txn = self.doc.transact_mut();
                    txn.apply_update(removals).map_err(yerr)?;
                    let removed = txn.delete_set().clone();
                    self.versions.note_deletes(&removed);
                    drop(txn);
                    Ok((true, deleted.merge(&removed)))
                }
                None => Ok((changed, deleted)),
            })
        };
        self.root.unobserve_deep(OBSERVER);
        let seen = std::mem::take(&mut *sink.lock().unwrap_or_else(|e| e.into_inner()));
        let (changed, deleted) = match applied {
            Ok(done) => done,
            Err(e) => {
                self.reset_after_merge();
                return Err(e);
            }
        };
        if changed {
            self.dirty = true;
        }
        let taken = {
            let theirs = other.cache.borrow();
            let theirs = if fast { theirs.as_ref() } else { None };
            self.take_seen(seen, &structs, &deleted, theirs, &before)
        };
        match taken {
            Ok(actions) => {
                #[cfg(test)]
                {
                    self.last_merge = if fast { "known" } else { "delta" };
                }
                if self.logging && !self.replaying && !self.reset {
                    for (obj, action) in actions {
                        if let Some(path) = self.path_of(&obj) {
                            self.patches.push(Patch { obj, path, action });
                        }
                    }
                }
            }
            Err(Fallback(_why)) => {
                #[cfg(test)]
                {
                    self.last_merge = "reset";
                }
                self.reset_after_merge();
            }
        }
        self.check_seq("a merge");
        self.check_indexes("a merge");
        Ok(())
    }

    fn removals_of_own_keys_apart(
        &self,
        bytes: &[u8],
        parts: Option<&(Vec<update::Block>, usize)>,
    ) -> Result<Vec<Update>> {
        let whole = Update::decode_v1(bytes).map_err(yerr)?;
        let Some((blocks, deletes_at)) = parts else {
            return Ok(vec![whole]);
        };
        let removed = self.own_keys_removed(blocks, whole.delete_set());
        if removed.is_empty() {
            return Ok(vec![whole]);
        }
        let kept = whole.delete_set().diff(&removed);
        let mut first = bytes[..*deletes_at].to_vec();
        first.extend(kept.encode_v1());
        let mut second = vec![0];
        second.extend(removed.encode_v1());
        Ok(vec![
            Update::decode_v1(&first).map_err(yerr)?,
            Update::decode_v1(&second).map_err(yerr)?,
        ])
    }

    fn own_keys_removed(&self, blocks: &[update::Block], deleted: &IdSet) -> IdSet {
        let mut removed = IdSet::new();
        let candidates: Vec<usize> = (0..blocks.len())
            .filter(|&k| {
                let b = &blocks[k];
                b.item.as_ref().is_some_and(|item| {
                    matches!(item.content, ItemContent::Any(_) | ItemContent::Type(_))
                        && item.right_origin.is_none()
                        && deleted.contains(&ID::new(b.client, b.start))
                })
            })
            .collect();
        if candidates.is_empty() {
            return removed;
        }
        let mut by_client: HashMap<ClientID, Vec<usize>> = HashMap::new();
        for (k, b) in blocks.iter().enumerate() {
            by_client.entry(b.client).or_default().push(k);
        }
        let find = |id: &ID| -> Option<usize> {
            let list = by_client.get(&id.client)?;
            let at = list.partition_point(|&k| blocks[k].start + blocks[k].len <= id.clock);
            let k = *list.get(at)?;
            (blocks[k].start <= id.clock).then_some(k)
        };
        let mut ends: Vec<Option<ChainEnd>> = vec![None; blocks.len()];
        let mut on_chain = vec![false; blocks.len()];
        let mut end_of = |start: usize| -> ChainEnd {
            let mut chain = Vec::new();
            let mut k = start;
            let end = loop {
                if let Some(end) = ends[k] {
                    break end;
                }
                let Some(item) = &blocks[k].item else {
                    break ChainEnd::Elsewhere;
                };
                let origin = match (&item.parent, item.origin, item.right_origin) {
                    (update::Parent::FromOrigin, Some(origin), None) => origin,
                    (update::Parent::FromOrigin, ..) => break ChainEnd::Elsewhere,
                    _ if item.parent_sub.is_some() => break ChainEnd::Keyed,
                    _ => break ChainEnd::Elsewhere,
                };
                chain.push(k);
                on_chain[k] = true;
                match find(&origin) {
                    Some(j) if !on_chain[j] => k = j,
                    Some(_) => break ChainEnd::Elsewhere,
                    None => break ChainEnd::Local(origin),
                }
            };
            for k in chain {
                on_chain[k] = false;
                ends[k] = Some(end);
            }
            end
        };
        let txn = self.doc.transact();
        let cache = self.cache.borrow();
        let mut local: HashMap<ID, bool> = HashMap::new();
        let mut in_a_map = |origin: ID| -> bool {
            *local.entry(origin).or_insert_with(|| {
                let in_text = cache
                    .as_ref()
                    .is_some_and(|c| c.units_of(&origin).is_some());
                !in_text
                    && StickyIndex::from_id(origin, Assoc::After)
                        .get_offset(&txn)
                        .is_some_and(|at| *at.branch.type_ref() == TypeRef::Map)
            })
        };
        for k in candidates {
            let scalar = matches!(
                blocks[k].item.as_ref().map(|i| &i.content),
                Some(ItemContent::Any(_))
            );
            let keyed = match end_of(k) {
                ChainEnd::Keyed => true,
                ChainEnd::Local(origin) => scalar && in_a_map(origin),
                ChainEnd::Elsewhere => false,
            };
            if keyed {
                removed.insert(ID::new(blocks[k].client, blocks[k].start), blocks[k].len);
            }
        }
        removed
    }

    fn behind(&self, other: &YrsStore, structs: &Structs) -> bool {
        if structs.formats {
            return false;
        }
        match (self.seq_id(), other.seq_id()) {
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
        if self.cache.borrow().is_none() || other.cache.borrow().is_none() {
            return false;
        }
        let mine = self.doc.transact().state_vector();
        let theirs = other.doc.transact().state_vector();
        mine.iter()
            .all(|(client, clock)| theirs.get(client) >= *clock)
            && covers(other.versions.deleted(), self.versions.deleted())
    }

    fn deletes_are_elements(&self, txn: &TransactionMut, made: &IdSet, deleted: &IdSet) -> bool {
        const MAX_LOOKUPS: usize = 64;
        let cache = self.cache.borrow();
        let (Some(cache), Some(text)) = (cache.as_ref(), self.seq.as_ref()) else {
            return false;
        };
        let text = {
            let branch: &yrs::branch::Branch = text.as_ref();
            branch.id()
        };
        let mut lookups = 0;
        for (client, ranges) in deleted.iter() {
            for range in ranges.iter() {
                let mut clock = range.start;
                while clock < range.end {
                    let id = ID::new(*client, clock);
                    if let Some(units) = cache.units_of(&id) {
                        clock += units;
                        continue;
                    }
                    if made.contains(&id) {
                        clock += 1;
                        continue;
                    }
                    lookups += 1;
                    if lookups > MAX_LOOKUPS {
                        return false;
                    }
                    match StickyIndex::from_id(id, Assoc::After).get_offset(txn) {
                        Some(at) if at.branch.id() != text => clock += 1,
                        _ => return false,
                    }
                }
            }
        }
        true
    }

    fn merge_whole(&mut self, updates: Vec<Update>) -> Result<()> {
        let before =
            (self.logging && !self.replaying && !self.reset).then(|| diff::Capture::read(self));
        let written: Arc<Mutex<diff::Written>> = Arc::default();
        if before.is_some() {
            let sink = Arc::clone(&written);
            self.root.observe_deep(OBSERVER, move |txn, events| {
                let mut written = sink.lock().unwrap_or_else(|e| e.into_inner());
                for event in events.iter() {
                    if let Event::Map(e) = event {
                        let keys = written.entry(obj_id_of(e.target().as_ref())).or_default();
                        keys.extend(e.keys(txn).keys().map(|key| key.to_string()));
                    }
                }
            });
        }
        let mut changed = Ok(false);
        for update in updates {
            let applied = self.write(|txn| -> Result<bool> {
                txn.apply_update(update).map_err(yerr)?;
                Ok(!txn.insert_set().is_empty() || !txn.delete_set().is_empty())
            });
            changed = changed.and_then(|was| applied.map(|now| was || now));
            if changed.is_err() {
                break;
            }
        }
        if before.is_some() {
            self.root.unobserve_deep(OBSERVER);
        }
        self.refresh_seq();
        self.rebuild_parents();
        if changed? {
            self.dirty = true;
        }
        if let Some(before) = before {
            let after = diff::Capture::read(self);
            let written = std::mem::take(&mut *written.lock().unwrap_or_else(|e| e.into_inner()));
            let patches = diff::patches(&before, &after, &written, |obj| self.path_of(obj));
            self.patches.extend(patches);
        }
        Ok(())
    }

    fn reset_after_merge(&mut self) {
        self.refresh_seq();
        self.rebuild_parents();
        if self.logging && !self.replaying {
            self.patches.clear();
            self.patches.push(Patch {
                obj: ObjectId::root(),
                path: Vec::new(),
                action: PatchAction::Reset,
            });
            self.reset = true;
        }
    }

    fn take_seen(
        &mut self,
        seen: Seen,
        structs: &Structs,
        deleted: &IdSet,
        theirs: Option<&Seq>,
        before: &StateVector,
    ) -> std::result::Result<Vec<Action>, Fallback> {
        if seen.foreign {
            return Err(Fallback("an event of a kind the store never writes"));
        }
        if seen.texts > 1 {
            return Err(Fallback("more than one text changed"));
        }
        let same = match (&self.find_seq(), &self.seq) {
            (Some(a), Some(b)) => obj_id_of(a.as_ref()) == obj_id_of(b.as_ref()),
            (None, None) => true,
            _ => false,
        };
        if !same {
            return Err(Fallback("the sequence changed"));
        }
        let mut actions = Vec::new();
        if let Some((target, ops)) = seen.text {
            if Some(&target) != self.seq_id().as_ref() {
                return Err(Fallback("a text other than the sequence changed"));
            }
            let mut created = Vec::new();
            match theirs {
                Some(theirs) => self.splice_known(
                    &target,
                    theirs,
                    structs,
                    deleted,
                    &mut actions,
                    &mut created,
                )?,
                None => {
                    self.splice_seq(&target, ops, structs, deleted, &mut actions, &mut created)?
                }
            }
            self.fill_created(created, &mut actions)?;
        }

        let mut maps = seen.maps;
        maps.sort_by(|a, b| a.0.cmp(&b.0));
        for (obj, changes) in maps {
            let mut created = Vec::new();
            for (key, change) in changes {
                match change {
                    MapChange::Put(entry) => {
                        if let Entry::Object(id, kind) = &entry {
                            created.push((
                                id.clone(),
                                *kind,
                                Parent::Map(obj.clone(), key.clone()),
                            ));
                        }
                        actions.push((obj.clone(), PatchAction::PutMap { key, value: entry }));
                    }
                    MapChange::Removed => {
                        actions.push((obj.clone(), PatchAction::DeleteMap { key }));
                    }
                }
            }
            self.fill_created(created, &mut actions)?;
        }

        let mut lists = seen.lists;
        lists.sort_by(|a, b| a.0.cmp(&b.0));
        for (obj, ops) in lists {
            self.lists.get_mut().remove(&obj);
            let ids: Vec<ID> = if ops.iter().any(|o| matches!(o, ListOp::Insert(_))) {
                let arr = self
                    .array_ref(&obj)
                    .map_err(|_| Fallback("a list that changed is not there"))?;
                self.with_list_ids(&obj, &arr, <[ID]>::to_vec)
            } else {
                Vec::new()
            };
            let mut created = Vec::new();
            let mut at = 0usize;
            for op in ops {
                match op {
                    ListOp::Retain(n) => at += n as usize,
                    ListOp::Delete(n) => actions.push((
                        obj.clone(),
                        PatchAction::DeleteSeq {
                            index: at,
                            len: n as usize,
                        },
                    )),
                    ListOp::Insert(entries) => {
                        let n = entries.len();
                        let own = ids
                            .get(at..at + n)
                            .ok_or(Fallback("a list's ids do not cover its inserts"))?;
                        let values = entries
                            .into_iter()
                            .zip(own)
                            .map(|(e, id)| {
                                if let Entry::Object(o, kind) = &e {
                                    created.push((o.clone(), *kind, Parent::List(obj.clone())));
                                }
                                (e, ElementId::from(id_str(id)))
                            })
                            .collect();
                        actions.push((obj.clone(), PatchAction::Insert { index: at, values }));
                        at += n;
                    }
                }
            }
            self.fill_created(created, &mut actions)?;
        }

        let mut fields = seen.fields;
        fields.sort();
        for field in fields {
            self.field_actions(&field, before, deleted, &mut actions)?;
        }
        Ok(actions)
    }

    fn field_actions(
        &self,
        field: &ObjectId,
        before: &StateVector,
        deleted: &IdSet,
        actions: &mut Vec<Action>,
    ) -> std::result::Result<(), Fallback> {
        let Ok(t) = self.field_ref(field) else {
            return Ok(());
        };
        let now = self.snapshot_now();
        let then = Snapshot::new(before.clone(), now.delete_set.diff(deleted));
        let diffs = {
            let mut txn = self.doc.transact_mut();
            t.diff_range(&mut txn, Some(&now), Some(&then), YChange::identity)
        };
        let mut at = 0usize;
        for d in diffs {
            let Out::Any(Any::String(s)) = &d.insert else {
                return Err(Fallback("a field text holding something other than text"));
            };
            let n = s.chars().count();
            match d.ychange.map(|c| c.kind) {
                None => at += n,
                Some(ChangeKind::Added) => {
                    actions.push((
                        field.clone(),
                        PatchAction::SpliceText {
                            index: at,
                            text: s.to_string(),
                            marks: MarkSet::new(),
                        },
                    ));
                    at += n;
                }
                Some(ChangeKind::Removed) => {
                    actions.push((field.clone(), PatchAction::DeleteSeq { index: at, len: n }))
                }
            }
        }
        Ok(())
    }

    fn splice_known(
        &mut self,
        seq_id: &ObjectId,
        theirs: &Seq,
        structs: &Structs,
        deleted: &IdSet,
        actions: &mut Vec<Action>,
        created: &mut Vec<Created>,
    ) -> std::result::Result<(), Fallback> {
        let cache = self
            .cache
            .get_mut()
            .as_mut()
            .ok_or(Fallback("no sequence cache"))?;
        let mut gone: Vec<usize> = Vec::new();
        for (client, ranges) in deleted.iter() {
            for range in ranges.iter() {
                for clock in range.clone() {
                    if let Some(p) = cache.position_of(&ID::new(*client, clock)) {
                        gone.push(p);
                    }
                }
            }
        }
        gone.sort_unstable();
        let mut end = gone.len();
        while end > 0 {
            let mut start = end - 1;
            while start > 0 && gone[start - 1] + 1 == gone[start] {
                start -= 1;
            }
            let (from, n) = (gone[start], end - start);
            cache.remove(from..from + n);
            actions.push((
                seq_id.clone(),
                PatchAction::DeleteSeq {
                    index: from,
                    len: n,
                },
            ));
            end = start;
        }
        let mut made: Vec<(usize, Elem)> = structs
            .made()
            .filter(|(id, _)| !deleted.contains(id))
            .filter_map(|(id, _)| {
                let p = theirs.position_of(&id)?;
                Some((p, theirs.get(p)?.clone()))
            })
            .collect();
        made.sort_unstable_by_key(|(p, _)| *p);
        let mut k = 0;
        while k < made.len() {
            let (p, first) = &made[k];
            let p = *p;
            if let ElemKind::Block(obj) = &first.kind {
                let obj = obj.clone();
                cache.insert(p, vec![made[k].1.clone()]);
                actions.push((
                    seq_id.clone(),
                    PatchAction::Insert {
                        index: p,
                        values: vec![(Entry::Object(obj.clone(), Kind::Map), obj.as_element())],
                    },
                ));
                created.push((obj, Kind::Map, Parent::Content));
                k += 1;
                continue;
            }
            let marks = Arc::clone(&first.marks);
            let mut end = k;
            while end < made.len()
                && made[end].0 == p + (end - k)
                && !made[end].1.is_block()
                && made[end].1.marks == marks
            {
                end += 1;
            }
            let elems: Vec<Elem> = made[k..end].iter().map(|(_, e)| e.clone()).collect();
            let text: String = elems
                .iter()
                .filter_map(|e| match e.kind {
                    ElemKind::Char(c) => Some(c),
                    ElemKind::Block(_) => None,
                })
                .collect();
            cache.insert(p, elems);
            actions.push((
                seq_id.clone(),
                PatchAction::SpliceText {
                    index: p,
                    text,
                    marks: visible(&marks),
                },
            ));
            k = end;
        }
        if cache.len() != theirs.len() || cache.u16_at(cache.len()) != theirs.u16_at(theirs.len()) {
            return Err(Fallback("the other replica's sequence reads otherwise"));
        }
        Ok(())
    }

    fn splice_seq(
        &mut self,
        seq_id: &ObjectId,
        ops: Vec<TextOp>,
        structs: &Structs,
        deleted: &IdSet,
        actions: &mut Vec<Action>,
        created: &mut Vec<Created>,
    ) -> std::result::Result<(), Fallback> {
        let text = self.seq.clone().ok_or(Fallback("no sequence"))?;
        let cache = self
            .cache
            .get_mut()
            .as_mut()
            .ok_or(Fallback("no sequence cache"))?;
        let txn = self.doc.transact();
        let (mut p, mut u) = (0usize, 0u32);
        let end_of = |cache: &Seq, from: usize, units: u32| -> Option<usize> {
            let to = cache.pos_of_u16(units);
            (to >= from && cache.u16_at(to) == units).then_some(to)
        };
        for op in ops {
            match op {
                TextOp::Retain(n, changed) => {
                    let q = end_of(cache, p, u + n).ok_or(Fallback("a retain off the cache"))?;
                    let mut ranges: Vec<(Range<usize>, String, Option<Scalar>)> = Vec::new();
                    for (name, value) in changed {
                        let now = shown(value.as_ref());
                        let mut run: Option<Range<usize>> = None;
                        for (k, e) in cache.range(p..q).enumerate() {
                            if shown(e.marks.get(&name)) == now {
                                continue;
                            }
                            match &mut run {
                                Some(r) if r.end == p + k => r.end += 1,
                                _ => {
                                    if let Some(r) = run.take() {
                                        ranges.push((r, name.clone(), now.clone()));
                                    }
                                    run = Some(p + k..p + k + 1);
                                }
                            }
                        }
                        if let Some(r) = run {
                            ranges.push((r, name.clone(), now.clone()));
                        }
                        cache.set_mark(p..q, &name, value.as_ref());
                    }
                    if !ranges.is_empty() {
                        actions.push((seq_id.clone(), PatchAction::Mark { ranges }));
                    }
                    p = q;
                    u += n;
                }
                TextOp::Delete(n) => {
                    let q = end_of(cache, p, u + n).ok_or(Fallback("a delete off the cache"))?;
                    if q == p {
                        return Err(Fallback("a delete of nothing the cache holds"));
                    }
                    cache.remove(p..q);
                    actions.push((
                        seq_id.clone(),
                        PatchAction::DeleteSeq {
                            index: p,
                            len: q - p,
                        },
                    ));
                }
                TextOp::Text(s, marks) => {
                    let ids = ids_for(&text, &txn, structs, deleted, u, &s)
                        .ok_or(Fallback("inserted text whose ids could not be read"))?;
                    let shared = Arc::new(marks);
                    let elems: Vec<Elem> = s
                        .chars()
                        .zip(ids)
                        .map(|(c, id)| Elem {
                            id,
                            kind: ElemKind::Char(c),
                            marks: Arc::clone(&shared),
                        })
                        .collect();
                    let n = elems.len();
                    u += s.encode_utf16().count() as u32;
                    cache.insert(p, elems);
                    actions.push((
                        seq_id.clone(),
                        PatchAction::SpliceText {
                            index: p,
                            text: s,
                            marks: visible(&shared),
                        },
                    ));
                    p += n;
                }
                TextOp::Marker(id, marks) => {
                    let obj = ObjectId::from(id_str(&id));
                    cache.insert(
                        p,
                        vec![Elem {
                            id,
                            kind: ElemKind::Block(obj.clone()),
                            marks: Arc::new(marks),
                        }],
                    );
                    actions.push((
                        seq_id.clone(),
                        PatchAction::Insert {
                            index: p,
                            values: vec![(Entry::Object(obj.clone(), Kind::Map), obj.as_element())],
                        },
                    ));
                    created.push((obj, Kind::Map, Parent::Content));
                    p += 1;
                    u += 1;
                }
            }
        }
        Ok(())
    }

    fn fill_created(
        &mut self,
        created: Vec<Created>,
        actions: &mut Vec<Action>,
    ) -> std::result::Result<(), Fallback> {
        for (id, kind, parent) in created {
            self.parents.insert(id.clone(), parent);
            self.fill_new(&id, kind, actions)?;
        }
        Ok(())
    }

    fn fill_new(
        &mut self,
        obj: &ObjectId,
        kind: Kind,
        actions: &mut Vec<Action>,
    ) -> std::result::Result<(), Fallback> {
        let mut created = Vec::new();
        match kind {
            Kind::Text => {
                if let Ok(text) = self.text_object_read(obj)
                    && !text.is_empty()
                {
                    actions.push((
                        obj.clone(),
                        PatchAction::SpliceText {
                            index: 0,
                            text,
                            marks: MarkSet::new(),
                        },
                    ));
                }
            }
            Kind::Map => {
                let Ok(map) = self.map_ref(obj) else {
                    return Ok(());
                };
                let mut entries: Vec<(String, Entry)> = {
                    let txn = self.doc.transact();
                    map.iter(&txn)
                        .map(|(k, v)| (k.to_owned(), entry_of(&v)))
                        .collect()
                };
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                for (key, entry) in entries {
                    if let Entry::Object(id, kind) = &entry {
                        created.push((id.clone(), *kind, Parent::Map(obj.clone(), key.clone())));
                    }
                    actions.push((obj.clone(), PatchAction::PutMap { key, value: entry }));
                }
            }
            Kind::List => {
                let Ok(arr) = self.array_ref(obj) else {
                    return Ok(());
                };
                let items: Vec<Entry> = {
                    let txn = self.doc.transact();
                    arr.iter(&txn).map(|v| entry_of(&v)).collect()
                };
                if !items.is_empty() {
                    let ids = self.with_list_ids(obj, &arr, <[ID]>::to_vec);
                    if ids.len() != items.len() {
                        return Err(Fallback("a new list's ids could not be read"));
                    }
                    let values = items
                        .into_iter()
                        .zip(&ids)
                        .map(|(e, id)| {
                            if let Entry::Object(o, kind) = &e {
                                created.push((o.clone(), *kind, Parent::List(obj.clone())));
                            }
                            (e, ElementId::from(id_str(id)))
                        })
                        .collect();
                    actions.push((obj.clone(), PatchAction::Insert { index: 0, values }));
                }
            }
        }
        self.fill_created(created, actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::socket::ReplicatedStore;
    use crate::store::testing::{Layout, layout, paragraph};
    use crate::store::yrs::set_cache_check;
    use crate::store::{At, Expand, MarkSet, PathKey, Segment};

    #[derive(Clone, Debug, PartialEq)]
    enum Slot {
        Char(char, MarkSet),
        Marker(ObjectId),
    }

    fn slots(store: &dyn Store) -> Vec<Slot> {
        let mut out = Vec::new();
        for span in store.spans() {
            match span {
                Segment::Block { id, .. } => out.push(Slot::Marker(id)),
                Segment::Text { text, marks } => {
                    out.extend(text.chars().map(|c| Slot::Char(c, marks.clone())))
                }
            }
        }
        out
    }

    fn replay(mut seq: Vec<Slot>, content: &ObjectId, patches: &[Patch]) -> Vec<Slot> {
        for p in patches.iter().filter(|p| p.obj == *content) {
            match &p.action {
                PatchAction::SpliceText { index, text, marks } => {
                    let run: Vec<Slot> =
                        text.chars().map(|c| Slot::Char(c, marks.clone())).collect();
                    seq.splice(*index..*index, run);
                }
                PatchAction::DeleteSeq { index, len } => {
                    seq.drain(*index..index + len);
                }
                PatchAction::Insert { index, values } => {
                    for (k, (entry, _)) in values.iter().enumerate() {
                        let id = entry.object().expect("a marker").clone();
                        seq.insert(index + k, Slot::Marker(id));
                    }
                }
                PatchAction::Mark { ranges } => {
                    for (range, name, value) in ranges {
                        for slot in &mut seq[range.clone()] {
                            if let Slot::Char(_, marks) = slot {
                                match value {
                                    Some(v) => marks.insert(name.clone(), v.clone()),
                                    None => marks.remove(name),
                                };
                            }
                        }
                    }
                }
                other => panic!("{other:?} on the sequence"),
            }
        }
        seq
    }

    fn replicas() -> (YrsStore, YrsStore, Layout) {
        set_cache_check(true);
        let mut a = YrsStore::new();
        let l = layout(&mut a);
        a.insert_text(1, "hello world").unwrap();
        a.insert_block(12, &paragraph()).unwrap();
        a.insert_text(13, "second").unwrap();
        a.commit();
        let b = a.replica();
        (a, b, l)
    }

    fn merge_logged(a: &mut YrsStore, b: &mut YrsStore, l: &Layout) -> Vec<Patch> {
        let before = slots(a);
        a.begin_log();
        a.merge(b).unwrap();
        let patches = a.take_patches();
        if !matches!(patches.as_slice(), [p] if p.action == PatchAction::Reset) {
            assert_eq!(
                replay(before, &l.content, &patches),
                slots(a),
                "{patches:#?}"
            );
        }
        let fresh = a.clone_with_new_actor();
        assert_eq!(slots(a), slots(fresh.as_ref()));
        assert_eq!(a.element_ids(0..a.len()), fresh.element_ids(0..fresh.len()));
        patches
    }

    fn content_path() -> Vec<(ObjectId, PathKey)> {
        vec![(ObjectId::root(), PathKey::Key("content".into()))]
    }

    #[test]
    fn a_remote_insert_is_one_splice_with_the_remote_ids() {
        let (mut a, mut b, l) = replicas();
        let ids = b.insert_text(7, "big ").unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "known");
        assert_eq!(
            patches,
            vec![Patch {
                obj: l.content.clone(),
                path: content_path(),
                action: PatchAction::SpliceText {
                    index: 7,
                    text: "big ".into(),
                    marks: MarkSet::new(),
                },
            }]
        );
        assert_eq!(a.element_ids(7..11), ids);
    }

    #[test]
    fn a_remote_delete_is_one_delete() {
        let (mut a, mut b, l) = replicas();
        b.delete(1, 6).unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "known");
        assert_eq!(patches.len(), 1);
        assert_eq!(
            patches[0].action,
            PatchAction::DeleteSeq { index: 1, len: 6 }
        );
    }

    #[test]
    fn a_remote_mark_is_one_mark() {
        let (mut a, mut b, l) = replicas();
        b.mark(1..6, "bold", Some(Scalar::Bool(true)), Expand::After)
            .unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "delta");
        assert_eq!(
            patches.iter().map(|p| &p.action).collect::<Vec<_>>(),
            vec![&PatchAction::Mark {
                ranges: vec![(1..6, "bold".into(), Some(Scalar::Bool(true)))],
            }]
        );
        b.insert_text(6, "!").unwrap();
        b.commit();
        merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.marks_at(6).get("bold"), Some(&Scalar::Bool(true)));
    }

    #[test]
    fn a_remote_split_inserts_the_marker_and_fills_its_map() {
        let (mut a, mut b, l) = replicas();
        let (marker, _) = b.insert_block(6, &paragraph()).unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "known");
        assert_eq!(
            patches[0].action,
            PatchAction::Insert {
                index: 6,
                values: vec![(
                    Entry::Object(marker.clone(), Kind::Map),
                    marker.as_element()
                )],
            }
        );
        let keys: Vec<&str> = patches
            .iter()
            .filter(|p| p.obj == marker)
            .map(|p| match &p.action {
                PatchAction::PutMap { key, .. } => key.as_str(),
                other => panic!("{other:?} on the new marker"),
            })
            .collect();
        assert_eq!(keys, ["attrs", "parents", "type"]);
        let on_marker = patches.iter().find(|p| p.obj == marker).unwrap();
        assert_eq!(
            on_marker.path.last(),
            Some(&(l.content.clone(), PathKey::Index(6)))
        );
        let attrs = b
            .get(&marker, At::Key("attrs"))
            .unwrap()
            .object()
            .unwrap()
            .clone();
        b.put(&attrs, "level", Scalar::Int(2)).unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].obj, attrs);
        assert_eq!(patches[0].path[1], (l.content.clone(), PathKey::Index(6)));
    }

    #[test]
    fn a_remote_join_deletes_the_marker() {
        let (mut a, mut b, l) = replicas();
        b.delete(12, 1).unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(
            patches.iter().map(|p| &p.action).collect::<Vec<_>>(),
            vec![&PatchAction::DeleteSeq { index: 12, len: 1 }]
        );
        assert_eq!(slots(&a), slots(&b));
    }

    #[test]
    fn concurrent_edits_merge_both_ways() {
        let (mut a, mut b, l) = replicas();
        a.insert_text(3, "AA").unwrap();
        a.mark(1..9, "em", Some(Scalar::from("x")), Expand::After)
            .unwrap();
        a.delete(14, 2).unwrap();
        a.commit();
        b.insert_text(3, "BB").unwrap();
        b.insert_block(9, &paragraph()).unwrap();
        b.delete(1, 1).unwrap();
        b.mark(2..12, "bold", Some(Scalar::Bool(true)), Expand::None)
            .unwrap();
        b.commit();
        merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "delta");
        merge_logged(&mut b, &mut a, &l);
        assert_eq!(slots(&a), slots(&b));
        assert_eq!(a.element_ids(0..a.len()), b.element_ids(0..b.len()));
    }

    #[test]
    fn a_merge_without_the_log_keeps_the_caches_and_logs_nothing() {
        let (mut a, mut b, _) = replicas();
        b.insert_text(2, "xyz").unwrap();
        b.mark(1..4, "bold", Some(Scalar::Bool(true)), Expand::After)
            .unwrap();
        b.commit();
        a.insert_text(5, "q").unwrap();
        a.commit();
        a.merge(&mut b).unwrap();
        assert!(a.take_patches().is_empty());
        b.merge(&mut a).unwrap();
        assert_eq!(slots(&a), slots(&b));
        assert_eq!(a.element_ids(0..a.len()), b.element_ids(0..b.len()));
    }

    #[test]
    fn remote_puts_on_side_objects_are_puts_and_list_inserts() {
        let (mut a, mut b, l) = replicas();
        b.put(&l.meta, "title", Scalar::from("t")).unwrap();
        let rows = b.put_object(&l.objects, "rows", Kind::List).unwrap();
        let first = b.list_insert(&rows, 0, Scalar::Int(1)).unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert!(patches.contains(&Patch {
            obj: l.meta.clone(),
            path: vec![(ObjectId::root(), PathKey::Key("meta".into()))],
            action: PatchAction::PutMap {
                key: "title".into(),
                value: Entry::Scalar(Scalar::from("t")),
            },
        }));
        let insert = patches
            .iter()
            .find(|p| p.obj == rows)
            .expect("the new list's items");
        assert_eq!(
            insert.action,
            PatchAction::Insert {
                index: 0,
                values: vec![(Entry::Scalar(Scalar::Int(1)), first.clone())],
            }
        );
        let second = b.list_insert(&rows, 1, Scalar::Int(2)).unwrap();
        b.list_delete(&rows, 0).unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        let on_rows: Vec<&PatchAction> = patches
            .iter()
            .filter(|p| p.obj == rows)
            .map(|p| &p.action)
            .collect();
        assert_eq!(
            on_rows,
            vec![
                &PatchAction::DeleteSeq { index: 0, len: 1 },
                &PatchAction::Insert {
                    index: 0,
                    values: vec![(Entry::Scalar(Scalar::Int(2)), second.clone())],
                },
            ]
        );
        assert_eq!(a.list_ids(&rows), vec![second]);
    }

    #[test]
    fn an_update_past_the_limit_is_compared_whole() {
        let (mut a, mut b, l) = replicas();
        for _ in 0..MAX_STRUCTS + 10 {
            b.insert_text(1, "z").unwrap();
            b.commit();
        }
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "whole");
        assert!(!patches.is_empty());
        assert_eq!(slots(&a), slots(&b));
    }

    #[test]
    fn a_replaced_sequence_is_a_lone_reset() {
        let (mut a, mut b, l) = replicas();
        b.delete_key(&ObjectId::root(), At::Key("content")).unwrap();
        b.put_object(&ObjectId::root(), "content", Kind::Text)
            .unwrap();
        b.insert_text(0, "new").unwrap();
        b.commit();
        let patches = merge_logged(&mut a, &mut b, &l);
        assert_eq!(a.last_merge, "reset");
        assert_eq!(
            patches,
            vec![Patch {
                obj: ObjectId::root(),
                path: Vec::new(),
                action: PatchAction::Reset,
            }]
        );
        assert_eq!(slots(&a), slots(&b));
        b.insert_text(0, "more").unwrap();
        b.commit();
        b.delete_key(&ObjectId::root(), At::Key("content")).unwrap();
        b.put_object(&ObjectId::root(), "content", Kind::Text)
            .unwrap();
        b.commit();
        a.begin_log();
        a.merge(&mut b).unwrap();
        a.insert_text(0, "x").unwrap();
        assert_eq!(a.take_patches().len(), 1);
    }
}
