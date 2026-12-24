use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use yrs::block::ItemContent;
use yrs::types::{Event, TypeRef};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Assoc, DeepObservable, ID, IdSet, ReadTxn, StickyIndex, Transact, Update};

use crate::store::yrs::convert::id_str;
use crate::store::yrs::formats::{cleared, formats};
use crate::store::yrs::update::{self, BlockIndex};
use crate::store::yrs::{YrsStore, diff, obj_id_of, yerr};
use crate::store::{ObjectId, Result, Store};

const OBSERVER: &str = "proseframe-merge";

#[derive(Clone, Copy)]
enum ChainEnd {
    Keyed(usize),
    Local(ID),
    Elsewhere,
}

impl YrsStore {
    pub(super) fn merge_update(&mut self, bytes: &[u8]) -> Result<()> {
        let parts = update::read_parts(bytes);
        let updates = self.removals_of_own_keys_apart(bytes, parts.as_ref())?;
        if let Some((blocks, _)) = &parts {
            let known = self.doc.transact().state_vector();
            self.marks_cleared.extend(cleared(&formats(blocks, &known)));
        }
        let logged = self.log.wants();
        let collected = match &parts {
            Some((blocks, _)) if logged => self.keys_collected(blocks),
            _ => Vec::new(),
        };
        let before = logged.then(|| diff::Capture::read(self));
        let seq = self.seq_id();
        let written: Arc<Mutex<diff::Written>> = Arc::default();
        if logged {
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
        let applied = updates.into_iter().try_fold(false, |changed, update| {
            self.apply(|txn| -> Result<bool> {
                txn.apply_update(update).map_err(yerr)?;
                Ok(changed || !txn.insert_set().is_empty() || !txn.delete_set().is_empty())
            })
        });
        if logged {
            self.root.unobserve_deep(OBSERVER);
        }
        self.refresh_seq();
        self.rebuild_parents();
        let changed = applied.inspect_err(|_| self.log.reset())?;
        self.dirty |= changed;
        if self.seq_id() != seq {
            self.log.reset();
        } else if let Some(before) = before {
            let after = diff::Capture::read(self);
            let mut written =
                std::mem::take(&mut *written.lock().unwrap_or_else(|e| e.into_inner()));
            for (obj, key) in collected {
                written.entry(obj).or_default().insert(key);
            }
            let patches = diff::patches(&before, &after, &written, |obj| self.path_of(obj));
            self.log.extend(patches);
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
        let mut chains = Chains::new(blocks);
        let mut maps = MapItems::new(self);
        for (k, b) in blocks.iter().enumerate() {
            let content = b.item.as_ref().map(|item| &item.content);
            if !chains.ends_a_chain(k)
                || !matches!(content, Some(ItemContent::Any(_) | ItemContent::Type(_)))
                || !deleted.contains(&ID::new(b.client, b.start))
            {
                continue;
            }
            let keyed = match chains.end_of(k) {
                ChainEnd::Keyed(_) => true,
                ChainEnd::Local(origin) => maps.hold(origin),
                ChainEnd::Elsewhere => false,
            };
            if keyed {
                removed.insert(ID::new(b.client, b.start), b.len);
            }
        }
        removed
    }

    fn keys_collected(&self, blocks: &[update::Block]) -> Vec<(ObjectId, String)> {
        let known = self.doc.transact().state_vector();
        let mut chains = Chains::new(blocks);
        let mut maps = MapItems::new(self);
        let (mut found, mut local) = (Vec::new(), Vec::new());
        for (k, b) in blocks.iter().enumerate() {
            let content = b.item.as_ref().map(|item| &item.content);
            if !chains.ends_a_chain(k)
                || !matches!(content, Some(ItemContent::Deleted(_)))
                || b.start < known.get(&b.client)
            {
                continue;
            }
            match chains.end_of(k) {
                ChainEnd::Keyed(top) => found.extend(blocks[top].item.as_ref().and_then(key_of)),
                ChainEnd::Local(origin) if maps.hold(origin) => local.push(origin),
                ChainEnd::Local(_) | ChainEnd::Elsewhere => {}
            }
        }
        if !local.is_empty() {
            let mine = update::read(&self.full_update()).unwrap_or_default();
            let mut chains = Chains::new(&mine);
            for origin in local {
                if let Some(k) = chains.index.find(&origin)
                    && let ChainEnd::Keyed(top) = chains.end_of(k)
                {
                    found.extend(mine[top].item.as_ref().and_then(key_of));
                }
            }
        }
        found
    }
}

fn key_of(item: &update::Item) -> Option<(ObjectId, String)> {
    let key = item.parent_sub.as_ref()?.to_string();
    match &item.parent {
        update::Parent::Type(id) => Some((ObjectId::from(id_str(id)), key)),
        update::Parent::Named(_) => Some((ObjectId::root(), key)),
        update::Parent::FromOrigin => None,
    }
}

struct Chains<'a> {
    blocks: &'a [update::Block],
    index: BlockIndex<'a>,
    ends: Vec<Option<ChainEnd>>,
    on_chain: Vec<bool>,
}

impl<'a> Chains<'a> {
    fn new(blocks: &'a [update::Block]) -> Chains<'a> {
        Chains {
            blocks,
            index: BlockIndex::new(blocks),
            ends: vec![None; blocks.len()],
            on_chain: vec![false; blocks.len()],
        }
    }

    fn ends_a_chain(&self, k: usize) -> bool {
        let item = self.blocks[k].item.as_ref();
        item.is_some_and(|item| item.right_origin.is_none())
    }

    fn end_of(&mut self, start: usize) -> ChainEnd {
        let mut chain = Vec::new();
        let mut k = start;
        let end = loop {
            if let Some(end) = self.ends[k] {
                break end;
            }
            let Some(item) = &self.blocks[k].item else {
                break ChainEnd::Elsewhere;
            };
            let origin = match (&item.parent, item.origin, item.right_origin) {
                (update::Parent::FromOrigin, Some(origin), None) => origin,
                (update::Parent::FromOrigin, ..) => break ChainEnd::Elsewhere,
                _ if item.parent_sub.is_some() => break ChainEnd::Keyed(k),
                _ => break ChainEnd::Elsewhere,
            };
            chain.push(k);
            self.on_chain[k] = true;
            match self.index.find(&origin) {
                Some(j) if !self.on_chain[j] => k = j,
                Some(_) => break ChainEnd::Elsewhere,
                None => break ChainEnd::Local(origin),
            }
        };
        for k in chain {
            self.on_chain[k] = false;
            self.ends[k] = Some(end);
        }
        end
    }
}

struct MapItems<'a> {
    store: &'a YrsStore,
    text: Option<HashSet<ID>>,
    asked: HashMap<ID, bool>,
}

impl<'a> MapItems<'a> {
    fn new(store: &'a YrsStore) -> MapItems<'a> {
        MapItems {
            store,
            text: None,
            asked: HashMap::new(),
        }
    }

    fn hold(&mut self, origin: ID) -> bool {
        if let Some(held) = self.asked.get(&origin) {
            return *held;
        }
        let store = self.store;
        let text = self
            .text
            .get_or_insert_with(|| store.all_ids().into_iter().collect());
        let held = !text.contains(&origin)
            && StickyIndex::from_id(origin, Assoc::After)
                .get_offset(&store.doc.transact())
                .is_some_and(|at| *at.branch.type_ref() == TypeRef::Map);
        self.asked.insert(origin, held);
        held
    }
}
