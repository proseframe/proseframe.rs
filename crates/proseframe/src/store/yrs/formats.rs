use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use yrs::block::ItemContent;
use yrs::{ID, ReadTxn, Snapshot, StateVector, Transact};

use crate::store::yrs::convert::{MarkVal, Marks, any_to_mark};
use crate::store::yrs::seq::Elem;
use crate::store::yrs::update;
use crate::store::yrs::{Any, Upto, YrsStore};
use crate::store::{Expand, Result, Store};

type Formats = Vec<(Arc<str>, Option<MarkVal>)>;

#[derive(Debug)]
pub(super) struct Meant {
    id: ID,
    name: String,
    value: Option<MarkVal>,
    or: Option<Option<MarkVal>>,
}

pub(super) fn cleared(formats: &Formats) -> impl Iterator<Item = String> + '_ {
    formats
        .iter()
        .filter(|(_, value)| value.as_ref().is_some_and(|v| v.value.is_none()))
        .map(|(name, _)| name.to_string())
}

pub(super) fn formats(blocks: &[update::Block], known: &StateVector) -> Formats {
    let format = |block: &update::Block| {
        let ItemContent::Format(name, value) = &block.item.as_ref()?.content else {
            return None;
        };
        let value = (**value != Any::Null).then(|| any_to_mark(value));
        (block.start >= known.get(&block.client)).then(|| (Arc::clone(name), value))
    };
    blocks.iter().filter_map(format).collect()
}

fn shown(marks: &Marks, name: &str) -> Option<MarkVal> {
    marks.get(name).filter(|mark| mark.value.is_some()).cloned()
}

impl YrsStore {
    pub(super) fn meant(&self, other: &YrsStore, incoming: &[u8]) -> Result<Vec<Meant>> {
        let (mine, theirs) = (self.doc.transact(), other.doc.transact());
        let (my_state, their_state) = (mine.state_vector(), theirs.state_vector());
        let names = |update: &[u8], known: &StateVector| -> BTreeSet<Arc<str>> {
            let blocks = update::read(update).unwrap_or_default();
            let formats = formats(&blocks, known);
            formats.into_iter().map(|(name, _)| name).collect()
        };
        let theirs_marked = names(incoming, &my_state);
        if theirs_marked.is_empty() {
            return Ok(Vec::new());
        }
        let outgoing = mine.encode_state_as_update_v1(&their_state);
        let marked = &theirs_marked & &names(&outgoing, &their_state);
        if marked.is_empty() {
            return Ok(Vec::new());
        }
        let shared_state: StateVector = my_state
            .iter()
            .map(|(client, clock)| (*client, (*clock).min(their_state.get(client))))
            .filter(|(_, clock)| *clock > 0)
            .collect();
        let mut deleted = self.versions.deleted().intersect(other.versions.deleted());
        if let Some(then) = self
            .versions
            .deleted_at(&shared_state)
            .or_else(|| other.versions.deleted_at(&shared_state))
        {
            deleted.intersect_with(&then);
        }
        let shared = Snapshot::new(shared_state, deleted);
        drop((mine, theirs));
        let Some(text) = &self.seq else {
            return Ok(Vec::new());
        };
        let marks = |elems: &[Elem]| -> HashMap<ID, Arc<Marks>> {
            elems.iter().map(|e| (e.id, Arc::clone(&e.marks))).collect()
        };
        let before = marks(&self.text_elems(text, Upto::At(&shared)));
        let theirs: HashMap<ID, Arc<Marks>> = other
            .seq_cache()
            .iter()
            .map(|e| (e.id, Arc::clone(&e.marks)))
            .collect();
        let mut meant = Vec::new();
        for name in &marked {
            for e in self.seq_cache().iter() {
                let (Some(before), Some(theirs)) = (before.get(&e.id), theirs.get(&e.id)) else {
                    continue;
                };
                let was = shown(before, name);
                let (mine, theirs) = (shown(&e.marks, name), shown(theirs, name));
                if mine == was && theirs == was {
                    continue;
                }
                let (value, or) = if mine == theirs || theirs == was {
                    (mine, None)
                } else if mine == was {
                    (theirs, None)
                } else {
                    (mine, Some(theirs))
                };
                meant.push(Meant {
                    id: e.id,
                    name: name.to_string(),
                    value,
                    or,
                });
            }
        }
        Ok(meant)
    }

    pub(super) fn mark_as_meant(&mut self) -> Result<bool> {
        let mut ranges: Vec<(Range<usize>, String, Option<MarkVal>)> = Vec::new();
        for Meant {
            id,
            name,
            value,
            or,
        } in std::mem::take(&mut self.meant)
        {
            let seq = self.seq_cache();
            let Some((pos, e)) = seq
                .position_of(&id)
                .and_then(|pos| Some((pos, seq.get(pos)?)))
            else {
                continue;
            };
            let now = shown(&e.marks, &name);
            if now == value || or.is_some_and(|or| now == or) {
                continue;
            }
            match ranges.last_mut() {
                Some((range, of, to)) if range.end == pos && *of == name && *to == value => {
                    range.end = pos + 1;
                }
                _ => ranges.push((pos..pos + 1, name, value)),
            }
        }
        let wrote = !ranges.is_empty();
        for (range, name, value) in ranges {
            let expand = value.as_ref().map_or(Expand::None, |mark| mark.expand);
            self.mark(range, &name, value.and_then(|mark| mark.value), expand)?;
        }
        Ok(wrote)
    }
}
