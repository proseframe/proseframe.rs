use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use yrs::block::ItemContent;
use yrs::types::{Event, TypeRef};
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Assoc, DeepObservable, ID, IdSet, StickyIndex, Transact, Update};

use crate::store::yrs::formats::cleared;
use crate::store::yrs::update::{self, BlockIndex};
use crate::store::yrs::{YrsStore, diff, obj_id_of, yerr};
use crate::store::{Result, Store};

const OBSERVER: &str = "proseframe-merge";

#[derive(Clone, Copy)]
enum ChainEnd {
    Keyed,
    Local(ID),
    Elsewhere,
}

impl YrsStore {
    pub(super) fn merge_update(&mut self, bytes: &[u8]) -> Result<()> {
        let parts = update::read_parts(bytes);
        let updates = self.removals_of_own_keys_apart(bytes, parts.as_ref())?;
        let formats = parts
            .as_ref()
            .map(|(blocks, _)| self.formats(blocks))
            .unwrap_or_default();
        let overlapped = self.overlapped(&formats);
        self.marks_cleared.extend(cleared(&formats));
        let logged = self.log.wants();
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
        self.closed_early = overlapped.map_or_else(Vec::new, |marks| self.closed_early(marks));
        if self.seq_id() != seq {
            self.log.reset();
        } else if let Some(before) = before {
            let after = diff::Capture::read(self);
            let written = std::mem::take(&mut *written.lock().unwrap_or_else(|e| e.into_inner()));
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
        let index = BlockIndex::new(blocks);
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
                match index.find(&origin) {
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
}
