use std::collections::{BinaryHeap, HashMap};

use automerge::ChangeHash;

use super::{AutomergeStore, version_of_heads};
use crate::store::{Result, Version};

pub(crate) struct Row {
    pub(crate) version: Version,
    pub(crate) actor: String,
    pub(crate) timestamp: i64,
    pub(crate) message: Option<String>,
}

pub(crate) fn version_of(heads: &[ChangeHash]) -> Version {
    version_of_heads(heads)
}

impl AutomergeStore {
    pub(crate) fn history_page(
        &mut self,
        frontier: &Version,
        skip: usize,
        limit: usize,
    ) -> Result<(Vec<Row>, bool)> {
        self.close_stamped();
        let heads = self.checked_heads(frontier)?;
        let all = self.doc.get_changes_meta(&[]);
        let by_hash: HashMap<ChangeHash, usize> =
            all.iter().enumerate().map(|(i, c)| (c.hash, i)).collect();
        let mut under = vec![false; all.len()];
        let mut stack: Vec<usize> = heads
            .iter()
            .filter_map(|h| by_hash.get(h).copied())
            .collect();
        while let Some(i) = stack.pop() {
            if std::mem::replace(&mut under[i], true) {
                continue;
            }
            stack.extend(all[i].deps.iter().filter_map(|d| by_hash.get(d).copied()));
        }
        let mut waiting = vec![0usize; all.len()];
        for (i, change) in all.iter().enumerate() {
            if under[i] {
                for dep in &change.deps {
                    if let Some(&d) = by_hash.get(dep) {
                        waiting[d] += 1;
                    }
                }
            }
        }
        let key = |i: usize| (all[i].timestamp, all[i].hash, i);
        let mut ready: BinaryHeap<_> = (0..all.len())
            .filter(|&i| under[i] && waiting[i] == 0)
            .map(key)
            .collect();
        let mut entries = Vec::new();
        let mut passed = 0;
        let mut more = false;
        while let Some((_, _, i)) = ready.pop() {
            if entries.len() == limit {
                more = true;
                break;
            }
            if passed < skip {
                passed += 1;
            } else {
                entries.push(row(&all[i]));
            }
            for dep in &all[i].deps {
                if let Some(&d) = by_hash.get(dep) {
                    waiting[d] -= 1;
                    if waiting[d] == 0 {
                        ready.push(key(d));
                    }
                }
            }
        }
        Ok((entries, more))
    }
}

fn row(change: &automerge::ChangeMetadata<'_>) -> Row {
    Row {
        version: version_of_heads(&[change.hash]),
        actor: change.actor.to_hex_string(),
        timestamp: change.timestamp,
        message: change.message.as_deref().map(str::to_owned),
    }
}
