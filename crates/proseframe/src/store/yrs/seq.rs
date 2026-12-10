use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::store::chunked::{Chunked, Item};
use crate::store::{Element, ElementId};
use yrs::ID;

use crate::store::yrs::convert::{MarkVal, Marks, id_str};

pub(crate) use crate::store::common::ElemKind;

#[derive(Clone, Debug)]
pub(crate) struct Elem {
    pub id: ID,
    pub kind: ElemKind,
    pub marks: Arc<Marks>,
}

impl Elem {
    pub(crate) fn element(&self) -> Element {
        match &self.kind {
            ElemKind::Char(c) => Element::Char(*c),
            ElemKind::Block(id) => Element::Block(id.clone()),
        }
    }

    pub(crate) fn element_id(&self) -> ElementId {
        ElementId::from(id_str(&self.id))
    }

    pub(crate) fn units(&self) -> u32 {
        match &self.kind {
            ElemKind::Char(c) => c.len_utf16() as u32,
            ElemKind::Block(_) => 1,
        }
    }

    pub(crate) fn is_block(&self) -> bool {
        matches!(self.kind, ElemKind::Block(_))
    }
}

impl Item for Elem {
    type Key = ID;
    type Index = HashMap<ID, u32>;
    const WIDE: bool = true;

    fn key(&self) -> ID {
        self.id
    }

    fn width(&self) -> u32 {
        self.units()
    }
}

pub(super) type Seq = Chunked<Elem>;

impl Chunked<Elem> {
    pub(crate) fn u16_at(&self, pos: usize) -> u32 {
        self.width_before(pos) as u32
    }

    pub(crate) fn pos_of_u16(&self, offset: u32) -> usize {
        self.pos_at_width(u64::from(offset))
    }

    pub(crate) fn position_of(&self, id: &ID) -> Option<usize> {
        self.find(id, |e| e.id == *id).map(|(pos, _)| pos)
    }

    pub(crate) fn units_of(&self, id: &ID) -> Option<u32> {
        self.find(id, |e| e.id == *id).map(|(_, e)| e.units())
    }

    pub(crate) fn set_mark(&mut self, range: Range<usize>, name: &str, value: Option<&MarkVal>) {
        let mut memo: Option<(Arc<Marks>, Arc<Marks>)> = None;
        for e in self.range_mut(range) {
            if let Some((old, new)) = &memo
                && Arc::ptr_eq(old, &e.marks)
            {
                e.marks = Arc::clone(new);
                continue;
            }
            let mut marks = (*e.marks).clone();
            match value {
                Some(v) => {
                    marks.insert(name.to_owned(), v.clone());
                }
                None => {
                    marks.remove(name);
                }
            }
            let new = Arc::new(marks);
            let old = std::mem::replace(&mut e.marks, Arc::clone(&new));
            memo = Some((old, new));
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn first_difference(&self, other: &Seq) -> Option<String> {
        if self.len() != other.len() {
            return Some(format!("length {} against {}", self.len(), other.len()));
        }
        for (p, (a, b)) in self.iter().zip(other.iter()).enumerate() {
            if a.id != b.id || a.kind != b.kind || a.marks != b.marks {
                return Some(format!("position {p}: {a:?} against {b:?}"));
            }
        }
        for p in [0, self.len() / 2, self.len()] {
            if self.u16_at(p) != other.u16_at(p) {
                return Some(format!(
                    "UTF-16 offset of {p}: {} against {}",
                    self.u16_at(p),
                    other.u16_at(p)
                ));
            }
        }
        for e in other.iter() {
            if self.position_of(&e.id) != other.position_of(&e.id) {
                return Some(format!("the index places {:?} wrongly", e.id));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yrs::ClientID;

    fn chars(from: u32, s: &str) -> Vec<Elem> {
        let mut clock = from;
        s.chars()
            .map(|c| {
                let e = Elem {
                    id: ID::new(ClientID::new(1), clock),
                    kind: ElemKind::Char(c),
                    marks: Arc::new(Marks::new()),
                };
                clock += c.len_utf16() as u32;
                e
            })
            .collect()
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
        let mut model: Vec<char> = Vec::new();
        let mut clock = 0u32;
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
                let s: String = (0..n)
                    .map(|k| if k % 7 == 3 { '😀' } else { 'a' })
                    .collect();
                let pos = rnd(len + 1);
                let elems = chars(clock, &s);
                clock += s.encode_utf16().count() as u32;
                model.splice(pos..pos, s.chars());
                seq.insert(pos, elems);
            } else {
                let pos = rnd(len);
                let n = 1 + rnd((len - pos).min(if step % 89 == 0 { 2000 } else { 30 }));
                model.drain(pos..pos + n);
                seq.remove(pos..pos + n);
            }
            assert_eq!(seq.len(), model.len());
            let s: String = model.iter().collect();
            assert_eq!(text(&seq), s);
            let p = rnd(model.len() + 1);
            let u: u32 = model[..p].iter().map(|c| c.len_utf16() as u32).sum();
            assert_eq!(seq.u16_at(p), u);
            assert_eq!(seq.pos_of_u16(u), p);
            if p < model.len() {
                let e = seq.get(p).unwrap().clone();
                assert_eq!(seq.position_of(&e.id), Some(p));
                assert_eq!(seq.range(p..p + 1).next().unwrap().id, e.id);
            }
        }
        let rebuilt = Seq::from_elems(seq.iter().cloned().collect());
        assert_eq!(seq.first_difference(&rebuilt), None);
    }

    #[test]
    fn a_mark_over_a_range_touches_only_the_range() {
        let mut seq = Seq::from_elems(chars(0, &"abcdefghij".repeat(100)));
        let v = MarkVal {
            value: None,
            expand: crate::store::Expand::After,
        };
        seq.set_mark(250..700, "bold", Some(&v));
        for (p, e) in seq.iter().enumerate() {
            assert_eq!(e.marks.contains_key("bold"), (250..700).contains(&p), "{p}");
        }
        seq.set_mark(300..310, "bold", None);
        assert!(!seq.get(305).unwrap().marks.contains_key("bold"));
        assert!(seq.get(299).unwrap().marks.contains_key("bold"));
    }
}
