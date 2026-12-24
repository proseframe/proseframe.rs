use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use yrs::block::ItemContent;
use yrs::{ClientID, ID, ReadTxn, Transact};

use crate::store::yrs::convert::{MarkVal, Marks, any_to_mark};
use crate::store::yrs::update;
use crate::store::yrs::{Any, YrsStore};
use crate::store::{Result, Store};

pub(super) struct Overlapped {
    names: HashMap<String, Ends>,
    marks: HashMap<ID, Arc<Marks>>,
}

#[derive(Debug)]
pub(super) struct ClosedEarly {
    id: ID,
    name: String,
    had: MarkVal,
    now: Option<MarkVal>,
}

#[derive(Default)]
struct Ends {
    opened: Vec<Option<MarkVal>>,
    closed: Vec<Option<MarkVal>>,
}

type Formats = HashMap<(ClientID, u32), (Arc<str>, Option<MarkVal>)>;

pub(super) fn cleared(formats: &Formats) -> impl Iterator<Item = String> + '_ {
    let clears = |value: &Option<MarkVal>| value.as_ref().is_some_and(|v| v.value.is_none());
    formats
        .values()
        .filter(move |(_, value)| clears(value))
        .map(|(name, _)| name.to_string())
}

impl YrsStore {
    pub(super) fn formats(&self, blocks: &[update::Block]) -> Formats {
        let known = self.doc.transact().state_vector();
        let format = |block: &update::Block| {
            let ItemContent::Format(name, value) = &block.item.as_ref()?.content else {
                return None;
            };
            let value = (**value != Any::Null).then(|| any_to_mark(value));
            (block.start >= known.get(&block.client))
                .then(|| ((block.client, block.start), (Arc::clone(name), value)))
        };
        blocks.iter().filter_map(format).collect()
    }

    pub(super) fn overlapped(&self, formats: &Formats) -> Option<Overlapped> {
        let mut names: HashMap<String, Ends> = HashMap::new();
        for ((client, clock), (name, value)) in formats {
            let closes = clock
                .checked_sub(1)
                .and_then(|before| formats.get(&(*client, before)))
                .is_some_and(|(opened, _)| opened == name);
            let ends = names.entry(name.to_string()).or_default();
            if closes {
                ends.closed.push(value.clone());
            } else {
                ends.opened.push(value.clone());
            }
        }
        names.retain(|_, ends| !ends.closed.is_empty());
        if names.is_empty() {
            return None;
        }
        let marks = self
            .seq_cache()
            .iter()
            .filter(|e| e.marks.keys().any(|name| names.contains_key(name)))
            .map(|e| (e.id, Arc::clone(&e.marks)))
            .collect();
        Some(Overlapped { names, marks })
    }

    pub(super) fn closed_early(&self, overlapped: Overlapped) -> Vec<ClosedEarly> {
        let Overlapped { names, marks } = overlapped;
        let mut lost = Vec::new();
        for (name, ends) in &names {
            for e in self.seq_cache().iter() {
                let Some(had) = marks.get(&e.id).and_then(|m| m.get(name)) else {
                    continue;
                };
                let now = e.marks.get(name).cloned();
                if now.as_ref() != Some(had)
                    && ends.closed.contains(&now)
                    && !ends.opened.contains(&now)
                {
                    lost.push(ClosedEarly {
                        id: e.id,
                        name: name.clone(),
                        had: had.clone(),
                        now,
                    });
                }
            }
        }
        lost
    }

    pub(super) fn reopen(&mut self) -> Result<bool> {
        let mut ranges: Vec<(Range<usize>, String, MarkVal)> = Vec::new();
        for closed in std::mem::take(&mut self.closed_early) {
            let ClosedEarly { id, name, had, now } = closed;
            let seq = self.seq_cache();
            let still = seq
                .position_of(&id)
                .filter(|&pos| seq.get(pos).and_then(|e| e.marks.get(&name)) == now.as_ref());
            let Some(pos) = still else { continue };
            match ranges.last_mut() {
                Some((range, of, value)) if range.end == pos && *of == name && *value == had => {
                    range.end = pos + 1;
                }
                _ => ranges.push((pos..pos + 1, name, had)),
            }
        }
        let wrote = !ranges.is_empty();
        for (range, name, had) in ranges {
            self.mark(range, &name, had.value, had.expand)?;
        }
        Ok(wrote)
    }
}
