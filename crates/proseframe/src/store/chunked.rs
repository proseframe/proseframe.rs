use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::ops::Range;

use crate::store::fenwick::Fenwick;

const MAX: usize = 512;
const HALF: usize = MAX / 2;

pub(crate) trait Item {
    type Key;
    type Index: Index<Self::Key> + Clone + Debug + Default;
    const WIDE: bool = false;

    fn key(&self) -> Self::Key;

    fn width(&self) -> u32 {
        0
    }
}

pub(crate) trait Index<K> {
    fn get(&self, key: &K) -> Option<u32>;
    fn set(&mut self, key: K, chunk: u32);
    fn unset(&mut self, key: &K);
    fn reserve(&mut self, _additional: usize) {}
}

impl<K: Eq + Hash> Index<K> for HashMap<K, u32> {
    fn get(&self, key: &K) -> Option<u32> {
        HashMap::get(self, key).copied()
    }

    fn set(&mut self, key: K, chunk: u32) {
        self.insert(key, chunk);
    }

    fn unset(&mut self, key: &K) {
        self.remove(key);
    }

    fn reserve(&mut self, additional: usize) {
        HashMap::reserve(self, additional);
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Counters(Vec<u32>);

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

#[derive(Clone, Debug)]
struct Chunk<E> {
    key: u32,
    elems: Vec<E>,
    width: u32,
}

impl<E: Item> Chunk<E> {
    fn new(key: u32, elems: Vec<E>) -> Chunk<E> {
        let width = width_of(&elems);
        Chunk { key, elems, width }
    }
}

fn width_of<E: Item>(elems: &[E]) -> u32 {
    if E::WIDE {
        elems.iter().map(Item::width).sum()
    } else {
        0
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Chunked<E: Item> {
    chunks: Vec<Chunk<E>>,
    counts: Fenwick,
    widths: Fenwick,
    at: Vec<usize>,
    index: E::Index,
    len: usize,
}

impl<E: Item> Default for Chunked<E> {
    fn default() -> Self {
        Chunked {
            chunks: Vec::new(),
            counts: Fenwick::default(),
            widths: Fenwick::default(),
            at: Vec::new(),
            index: E::Index::default(),
            len: 0,
        }
    }
}

impl<E: Item> Chunked<E> {
    pub(crate) fn from_elems(elems: Vec<E>) -> Chunked<E> {
        let mut seq: Chunked<E> = Chunked::default();
        seq.index.reserve(elems.len());
        seq.append(elems);
        seq
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    fn rebuild_trees(&mut self) {
        self.counts = Fenwick::build(self.chunks.iter().map(|c| c.elems.len() as u64));
        if E::WIDE {
            self.widths = Fenwick::build(self.chunks.iter().map(|c| u64::from(c.width)));
        }
    }

    fn reindex(&mut self) {
        self.chunks.retain(|c| !c.elems.is_empty());
        for slot in self.at.iter_mut() {
            *slot = usize::MAX;
        }
        for (i, c) in self.chunks.iter().enumerate() {
            self.at[c.key as usize] = i;
        }
        self.rebuild_trees();
    }

    fn new_key(&mut self) -> u32 {
        self.at.push(usize::MAX);
        (self.at.len() - 1) as u32
    }

    fn locate(&self, pos: usize) -> (usize, usize) {
        let (c, off) = self.counts.seek(pos as u64);
        (c, off as usize)
    }

    pub(crate) fn get(&self, pos: usize) -> Option<&E> {
        if pos >= self.len {
            return None;
        }
        let (c, off) = self.locate(pos);
        self.chunks[c].elems.get(off)
    }

    pub(crate) fn find(&self, key: &E::Key, is: impl Fn(&E) -> bool) -> Option<(usize, &E)> {
        let chunk = self.index.get(key)?;
        let c = self.at[chunk as usize];
        let (off, e) = self.chunks[c]
            .elems
            .iter()
            .enumerate()
            .find(|(_, e)| is(e))?;
        Some((self.counts.prefix(c) as usize + off, e))
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &E> {
        self.chunks.iter().flat_map(|c| c.elems.iter())
    }

    fn span(&self, range: Range<usize>) -> (usize, usize, usize) {
        let end = range.end.min(self.len);
        let start = range.start.min(end);
        let (c, off) = if start < self.len {
            self.locate(start)
        } else {
            (self.chunks.len(), 0)
        };
        (c, off, end - start)
    }

    pub(crate) fn range(&self, range: Range<usize>) -> impl Iterator<Item = &E> {
        let (c, off, n) = self.span(range);
        self.chunks[c..]
            .iter()
            .flat_map(|c| c.elems.iter())
            .skip(off)
            .take(n)
    }

    pub(crate) fn range_mut(&mut self, range: Range<usize>) -> impl Iterator<Item = &mut E> {
        let (c, off, n) = self.span(range);
        self.chunks[c..]
            .iter_mut()
            .flat_map(|c| c.elems.iter_mut())
            .skip(off)
            .take(n)
    }

    #[cfg(any(test, feature = "yrs"))]
    pub(crate) fn width_before(&self, pos: usize) -> u64 {
        if pos >= self.len {
            return self.widths.prefix(self.chunks.len());
        }
        let (c, off) = self.locate(pos);
        self.widths.prefix(c) + u64::from(width_of(&self.chunks[c].elems[..off]))
    }

    #[cfg(any(test, feature = "yrs"))]
    pub(crate) fn pos_at_width(&self, offset: u64) -> usize {
        let (c, rem) = self.widths.seek(offset);
        if c >= self.chunks.len() {
            return self.len;
        }
        let base = self.counts.prefix(c) as usize;
        let mut at = 0u64;
        for (k, e) in self.chunks[c].elems.iter().enumerate() {
            if at >= rem {
                return base + k;
            }
            at += u64::from(e.width());
        }
        base + self.chunks[c].elems.len()
    }

    pub(crate) fn insert(&mut self, pos: usize, elems: Vec<E>) {
        if elems.is_empty() {
            return;
        }
        if self.chunks.is_empty() {
            *self = Chunked::from_elems(elems);
            return;
        }
        let (c, off) = if pos >= self.len {
            let last = self.chunks.len() - 1;
            if self.chunks[last].elems.len() + elems.len() > MAX {
                self.append(elems);
                return;
            }
            (last, self.chunks[last].elems.len())
        } else {
            self.locate(pos)
        };
        let n = elems.len();
        let width = width_of(&elems);
        let key = self.chunks[c].key;
        for e in &elems {
            self.index.set(e.key(), key);
        }
        let chunk = &mut self.chunks[c];
        chunk.elems.splice(off..off, elems);
        chunk.width += width;
        self.len += n;
        if chunk.elems.len() <= MAX {
            self.counts.add(c, n as i64);
            if E::WIDE {
                self.widths.add(c, i64::from(width));
            }
            return;
        }
        let mut rest = chunk.elems.split_off(HALF);
        chunk.width = width_of(&chunk.elems);
        let mut pieces = Vec::new();
        while !rest.is_empty() {
            let tail = if rest.len() > HALF {
                rest.split_off(HALF)
            } else {
                Vec::new()
            };
            let key = self.new_key();
            for e in &rest {
                self.index.set(e.key(), key);
            }
            pieces.push(Chunk::new(key, rest));
            rest = tail;
        }
        self.chunks.splice(c + 1..c + 1, pieces);
        self.reindex();
    }

    fn append(&mut self, elems: Vec<E>) {
        self.len += elems.len();
        let mut elems = elems.into_iter().peekable();
        while elems.peek().is_some() {
            let part: Vec<E> = elems.by_ref().take(HALF).collect();
            let key = self.new_key();
            for e in &part {
                self.index.set(e.key(), key);
            }
            self.chunks.push(Chunk::new(key, part));
        }
        self.reindex();
    }

    pub(crate) fn remove(&mut self, range: Range<usize>) -> Vec<E> {
        let mut removed = Vec::with_capacity(range.len());
        if range.is_empty() {
            return removed;
        }
        let (mut c, mut off) = self.locate(range.start);
        let mut left = range.len();
        let mut emptied = false;
        while left > 0 {
            let chunk = &mut self.chunks[c];
            let take = left.min(chunk.elems.len() - off);
            let from = removed.len();
            removed.extend(chunk.elems.drain(off..off + take));
            let width = width_of(&removed[from..]);
            chunk.width -= width;
            emptied |= chunk.elems.is_empty();
            if !emptied {
                self.counts.add(c, -(take as i64));
                if E::WIDE {
                    self.widths.add(c, -i64::from(width));
                }
            }
            left -= take;
            c += 1;
            off = 0;
        }
        self.len -= range.len();
        for e in &removed {
            self.index.unset(&e.key());
        }
        if emptied {
            self.reindex();
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug)]
    struct Unit<const W: bool, I> {
        key: u64,
        width: u32,
        index: std::marker::PhantomData<I>,
    }

    impl<const W: bool, I> PartialEq for Unit<W, I> {
        fn eq(&self, other: &Self) -> bool {
            (self.key, self.width) == (other.key, other.width)
        }
    }

    impl<const W: bool, I: Index<u64> + Clone + Debug + Default> Item for Unit<W, I> {
        type Key = u64;
        type Index = I;
        const WIDE: bool = W;

        fn key(&self) -> u64 {
            self.key
        }

        fn width(&self) -> u32 {
            self.width
        }
    }

    fn unit<const W: bool, I>(key: u64) -> Unit<W, I> {
        Unit {
            key,
            width: if key % 7 == 3 { 2 } else { 1 },
            index: std::marker::PhantomData,
        }
    }

    fn splices_match_a_plain_vector<const W: bool, I>()
    where
        I: Index<u64> + Clone + Debug + Default,
    {
        let mut seq: Chunked<Unit<W, I>> = Chunked::default();
        let mut model: Vec<Unit<W, I>> = Vec::new();
        let mut next = 0u64;
        let mut state = 7u64;
        let mut rnd = |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) as usize) % n.max(1)
        };
        let at =
            |seq: &Chunked<Unit<W, I>>, key: u64| seq.find(&key, |e| e.key == key).map(|f| f.0);
        for step in 0..3000 {
            let len = model.len();
            if rnd(3) > 0 || len == 0 {
                let n = 1 + rnd(if step % 97 == 0 { 1500 } else { 20 });
                let pos = rnd(len + 1);
                let new: Vec<Unit<W, I>> = (next..next + n as u64).map(unit).collect();
                next += n as u64;
                seq.insert(pos, new.clone());
                model.splice(pos..pos, new);
            } else {
                let pos = rnd(len);
                let n = 1 + rnd((len - pos).min(if step % 89 == 0 { 2000 } else { 30 }));
                let gone = seq.remove(pos..pos + n);
                assert_eq!(gone, model.drain(pos..pos + n).collect::<Vec<_>>());
                for u in &gone {
                    assert_eq!(at(&seq, u.key), None, "a removed key is not found");
                }
            }
            assert_eq!(seq.len(), model.len());
            assert!(seq.iter().eq(model.iter()));
            let p = rnd(model.len() + 1);
            if W {
                let width: u64 = model[..p].iter().map(|u| u64::from(u.width)).sum();
                assert_eq!(seq.width_before(p), width);
                assert_eq!(seq.pos_at_width(width), p);
            }
            if p < model.len() {
                assert_eq!(seq.get(p), Some(&model[p]));
                assert_eq!(at(&seq, model[p].key), Some(p));
                let end = (p + 600).min(model.len());
                assert!(seq.range(p..end).eq(model[p..end].iter()));
            } else {
                assert!(seq.get(p).is_none());
                assert_eq!(seq.range(p..p + 5).count(), 0);
            }
        }
        let rebuilt = Chunked::from_elems(seq.iter().cloned().collect());
        assert!(rebuilt.iter().eq(seq.iter()));
    }

    #[test]
    fn splices_match_a_plain_vector_with_dense_keys() {
        splices_match_a_plain_vector::<false, Counters>();
    }

    #[test]
    fn splices_match_a_plain_vector_with_widths_and_hashed_keys() {
        splices_match_a_plain_vector::<true, HashMap<u64, u32>>();
    }

    #[test]
    fn a_change_in_place_touches_only_the_range() {
        let mut seq: Chunked<Unit<false, Counters>> =
            Chunked::from_elems((0..1000).map(unit).collect());
        for e in seq.range_mut(250..700) {
            e.width = 0;
        }
        let zeroed: Vec<usize> = seq
            .iter()
            .enumerate()
            .filter(|(_, e)| e.width == 0)
            .map(|(p, _)| p)
            .collect();
        assert_eq!(zeroed, (250..700).collect::<Vec<_>>());
        assert_eq!(
            seq.range_mut(990..2000).count(),
            10,
            "clamped to the length"
        );
    }
}
