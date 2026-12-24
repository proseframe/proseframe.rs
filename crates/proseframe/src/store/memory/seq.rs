use super::Elem;
use crate::store::chunked::{Chunked, Counters, Item};
use crate::store::ids::ElementId;

pub(super) type Seq = Chunked<Elem>;

impl Item for Elem {
    type Key = u64;
    type Index = Counters;

    fn key(&self) -> u64 {
        self.n
    }
}

fn counter(id: &ElementId) -> Option<u64> {
    let (n, _) = id.as_str().split_once('@')?;
    n.parse().ok()
}

impl Chunked<Elem> {
    pub(super) fn position_of(&self, id: &ElementId) -> Option<usize> {
        self.find(&counter(id)?, |e| e.id == *id)
            .map(|(pos, _)| pos)
    }
}
