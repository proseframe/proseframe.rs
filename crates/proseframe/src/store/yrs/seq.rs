use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use crate::store::ElementId;
use crate::store::chunked::{Chunked, Item};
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
    pub(crate) fn element_id(&self) -> ElementId {
        ElementId::from(id_str(&self.id))
    }

    pub(crate) fn units(&self) -> u32 {
        match &self.kind {
            ElemKind::Char(c) => c.len_utf16() as u32,
            ElemKind::Block(_) => 1,
        }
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
