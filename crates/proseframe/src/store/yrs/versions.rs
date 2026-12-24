use std::collections::HashMap;

use crate::store::Version;
use yrs::{ID, IdSet, StateVector};

#[derive(Debug)]
struct Record {
    key: [u8; 16],
    sv: StateVector,
    ds: IdSet,
}

#[derive(Debug)]
pub(super) struct Versions {
    nonce: u64,
    next: u64,
    records: Vec<Record>,
    by_key: HashMap<[u8; 16], usize>,
    pending: IdSet,
    deleted: IdSet,
}

pub(super) struct VersionView {
    sv: StateVector,
    ds: IdSet,
}

impl VersionView {
    pub(super) fn visible(&self, id: &ID) -> bool {
        self.existed(id) && !self.ds.contains(id)
    }

    pub(super) fn existed(&self, id: &ID) -> bool {
        id.clock < self.sv.get(&id.client)
    }
}

impl Versions {
    pub(super) fn new(nonce: u64, sv: StateVector, ds: IdSet) -> Versions {
        let mut v = Versions {
            nonce,
            next: 0,
            records: Vec::new(),
            by_key: HashMap::new(),
            deleted: ds.clone(),
            pending: ds,
        };
        v.commit(sv);
        v
    }

    pub(super) fn note_deletes(&mut self, ds: &IdSet) {
        if !ds.is_empty() {
            self.pending.merge_with(ds.clone());
            self.deleted.merge_with(ds.clone());
        }
    }

    pub(super) fn forget_deletes(&mut self, ds: &IdSet) {
        if !ds.is_empty() {
            self.pending = self.pending.diff(ds);
            self.deleted = self.deleted.diff(ds);
        }
    }

    pub(super) fn deleted(&self) -> &IdSet {
        &self.deleted
    }

    pub(super) fn commit(&mut self, sv: StateVector) {
        let mut key = [0u8; 16];
        key[..8].copy_from_slice(&self.nonce.to_be_bytes());
        key[8..].copy_from_slice(&self.next.to_be_bytes());
        self.next += 1;
        self.by_key.insert(key, self.records.len());
        self.records.push(Record {
            key,
            sv,
            ds: std::mem::take(&mut self.pending),
        });
    }

    pub(super) fn current(&self) -> Version {
        let last = self.records.last().expect("a history has a first version");
        Version::from_bytes(last.key.to_vec())
    }

    pub(super) fn view(&self, version: &Version) -> Option<VersionView> {
        let key: [u8; 16] = version.as_bytes().try_into().ok()?;
        let at = *self.by_key.get(&key)?;
        Some(VersionView {
            sv: self.records[at].sv.clone(),
            ds: self.deleted_by(at),
        })
    }

    pub(super) fn deleted_at(&self, sv: &StateVector) -> Option<IdSet> {
        let at = self.records.iter().rposition(|r| r.sv == *sv)?;
        Some(self.deleted_by(at))
    }

    fn deleted_by(&self, at: usize) -> IdSet {
        let mut ds = IdSet::new();
        for r in &self.records[..=at] {
            if !r.ds.is_empty() {
                ds.merge_with(r.ds.clone());
            }
        }
        ds
    }

    pub(super) fn for_copy(&self, nonce: u64) -> Versions {
        Versions {
            nonce,
            next: 0,
            records: self
                .records
                .iter()
                .map(|r| Record {
                    key: r.key,
                    sv: r.sv.clone(),
                    ds: r.ds.clone(),
                })
                .collect(),
            by_key: self.by_key.clone(),
            pending: self.pending.clone(),
            deleted: self.deleted.clone(),
        }
    }
}
