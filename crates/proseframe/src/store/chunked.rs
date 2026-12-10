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

    #[cfg(feature = "yrs")]
    pub(crate) fn width_before(&self, pos: usize) -> u64 {
        if pos >= self.len {
            return self.widths.prefix(self.chunks.len());
        }
        let (c, off) = self.locate(pos);
        self.widths.prefix(c) + u64::from(width_of(&self.chunks[c].elems[..off]))
    }

    #[cfg(feature = "yrs")]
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
