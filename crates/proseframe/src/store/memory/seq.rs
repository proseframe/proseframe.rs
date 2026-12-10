use super::Elem;
use crate::store::chunked::{Chunked, Index, Item};
use crate::store::ids::ElementId;

pub(super) type Seq = Chunked<Elem>;

impl Item for Elem {
    type Key = u64;
    type Index = Counters;

    fn key(&self) -> u64 {
        self.n
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Counters(Vec<u32>);

const NONE: u32 = u32::MAX;

impl Index<u64> for Counters {
    fn get(&self, n: &u64) -> Option<u32> {
        let key = *self.0.get(usize::try_from(*n).ok()?)?;
        (key != NONE).then_some(key)
    }

    fn set(&mut self, n: u64, key: u32) {
        let n = n as usize;
        if n >= self.0.len() {
            self.0.resize(n + 1, NONE);
        }
        self.0[n] = key;
    }

    fn unset(&mut self, n: &u64) {
        if let Some(slot) = self.0.get_mut(*n as usize) {
            *slot = NONE;
        }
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

#[cfg(test)]
mod tests {
    use super::super::{Elem, ElemKind, Marks};
    use super::*;
    use crate::store::ids::ObjectId;

    fn elem(n: usize, c: char) -> Elem {
        Elem {
            id: ElementId::from(format!("{n}@test")),
            n: n as u64,
            kind: if c == '|' {
                ElemKind::Block(ObjectId::from(format!("{n}@test")))
            } else {
                ElemKind::Char(c)
            },
            marks: Marks::new(),
        }
    }

    fn text(seq: &Seq) -> String {
        seq.iter()
            .map(|e| match e.kind {
                ElemKind::Char(c) => c,
                ElemKind::Block(_) => '|',
            })
            .collect()
    }

    #[test]
    fn splices_match_a_plain_vector() {
        let mut seq = Seq::default();
        let mut model: Vec<(usize, char)> = Vec::new();
        let mut next = 0usize;
        let mut state = 7u64;
        let mut rnd = |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) as usize) % n.max(1)
        };
        for step in 0..3000 {
            let len = model.len();
            if rnd(3) > 0 || len == 0 {
                let n = 1 + rnd(if step % 97 == 0 { 1500 } else { 20 });
                let pos = rnd(len + 1);
                let new: Vec<(usize, char)> = (0..n)
                    .map(|k| (next + k, if k % 7 == 3 { '|' } else { 'a' }))
                    .collect();
                next += n;
                seq.insert(pos, new.iter().map(|&(i, c)| elem(i, c)).collect());
                model.splice(pos..pos, new);
            } else {
                let pos = rnd(len);
                let n = 1 + rnd((len - pos).min(if step % 89 == 0 { 2000 } else { 30 }));
                let gone: Vec<ElementId> =
                    seq.remove(pos..pos + n).into_iter().map(|e| e.id).collect();
                let expected: Vec<ElementId> = model
                    .drain(pos..pos + n)
                    .map(|(i, _)| ElementId::from(format!("{i}@test")))
                    .collect();
                assert_eq!(gone, expected);
                for id in &gone {
                    assert_eq!(seq.position_of(id), None, "a removed id is not found");
                }
            }
            assert_eq!(seq.len(), model.len());
            let s: String = model.iter().map(|&(_, c)| c).collect();
            assert_eq!(text(&seq), s);
            let p = rnd(model.len() + 1);
            if p < model.len() {
                let id = ElementId::from(format!("{}@test", model[p].0));
                assert_eq!(seq.get(p).unwrap().id, id);
                assert_eq!(seq.position_of(&id), Some(p));
                let end = (p + 600).min(model.len());
                let ids: Vec<ElementId> = seq.range(p..end).map(|e| e.id.clone()).collect();
                assert_eq!(ids.len(), end - p);
                assert_eq!(ids[0], id);
            } else {
                assert!(seq.get(p).is_none());
                assert_eq!(seq.range(p..p + 5).count(), 0);
            }
        }
    }

    #[test]
    fn a_change_in_place_touches_only_the_range() {
        let mut seq = Seq::default();
        seq.insert(0, (0..1000).map(|i| elem(i, 'a')).collect());
        for e in seq.range_mut(250..700) {
            e.kind = ElemKind::Char('b');
        }
        let s = text(&seq);
        assert_eq!(s.find('b'), Some(250));
        assert_eq!(s.rfind('b'), Some(699));
        assert_eq!(
            seq.range_mut(990..2000).count(),
            10,
            "clamped to the length"
        );
    }
}
