//! Spans (what the renderer consumes) and the incremental span cache.
//!
//! The cache mirrors the store's text as a list of blocks, each
//! holding its text runs. Local edits mirror themselves into it as they
//! happen and merges feed it the store's patches (see `patches`); it is
//! rebuilt from the store's `spans` when a patch is not understood. Every read
//! API on [`Document`] that returns spans, block positions, text or
//! instance ranges is served from here.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::store::{MarkSet, ObjectId, Segment, Store};

use crate::model::blocks::{Block, PositionedBlock};
use crate::model::changes::Touches;
use crate::model::document::Document;
use crate::model::encoding::byte_offset;
use crate::model::error::{ModelError, Result};
use crate::model::instances::{InstanceId, InstanceKind, TokenRole};
use crate::model::marks::Mark;
use crate::model::range::Range;
use crate::model::repair::leading_text_block;
use crate::model::schema::{BlockContent, Schema};

/// A run of text with uniform formatting and instance coverage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRun {
    /// The text (never empty, never contains a block marker).
    pub text: String,
    /// Active formatting.
    pub formatting: BTreeSet<Mark>,
    /// The **instances** whose mark covers this run, with what each one
    /// covers ([`crate::model::instances`]): range annotations as
    /// [`InstanceKind::Range`], the inline atom whose
    /// sentinel this run is as [`InstanceKind::Atomic`], and the inline
    /// container whose open or close token this run is as
    /// [`InstanceKind::Token`].
    ///
    /// One map rather than a set per product concept, because the
    /// concepts are one shape and a reader that wants all of them —
    /// a renderer, the clipboard, the golden dump — should not have to
    /// know which sets exist. The kind is carried rather than looked up
    /// so nothing downstream of the cache needs the schema.
    ///
    /// A published run carries **at most one** atomic or token instance
    /// and is then *exactly* one [`crate::model::atoms::SENTINEL`]: the
    /// cache normalizes the runs to the claim `SpanCache::atom_ranges`
    /// resolved, because a mark boundary does not survive a concurrent
    /// insert at it and the stored mark may therefore cover the
    /// neighbors too (`SCHEMA.md` §10c). Range instances are published
    /// as stored.
    pub instances: BTreeMap<InstanceId, InstanceKind>,
}

impl TextRun {
    /// A plain run.
    pub fn plain(text: impl Into<String>) -> TextRun {
        TextRun {
            text: text.into(),
            formatting: BTreeSet::new(),
            instances: BTreeMap::new(),
        }
    }

    /// The atom this run is the sentinel of, when it is one. A published
    /// run carries at most one ([`Self::instances`]).
    pub fn atom(&self) -> Option<&InstanceId> {
        self.of_kind(InstanceKind::Atomic).next()
    }

    /// The inline container this run is a boundary token of, with the
    /// token's role, when it is one. A published run carries at most one
    /// ([`Self::instances`]). Whether the token pairs with its partner is
    /// the derived tree's answer ([`crate::model::inline`]), not the
    /// run's.
    pub fn token(&self) -> Option<(&InstanceId, TokenRole)> {
        self.instances
            .iter()
            .find_map(|(id, kind)| kind.token().map(|role| (id, role)))
    }

    /// The instances of one kind covering this run, in id order.
    pub fn of_kind(&self, kind: InstanceKind) -> impl Iterator<Item = &InstanceId> {
        self.instances
            .iter()
            .filter(move |(_, k)| **k == kind)
            .map(|(id, _)| id)
    }

    /// The range annotations covering this run, in id order: every
    /// instance that is not an atom.
    pub fn annotations(&self) -> impl Iterator<Item = &InstanceId> {
        self.of_kind(InstanceKind::Range)
    }

    /// True when nothing beside the text covers this run.
    pub fn has_instances(&self) -> bool {
        !self.instances.is_empty()
    }

    /// Length in code points.
    pub fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// True when the run holds no text.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn same_marks(&self, other: &TextRun) -> bool {
        self.formatting == other.formatting && self.instances == other.instances
    }

    pub(crate) fn from_markset(text: String, marks: &MarkSet, schema: &Schema) -> TextRun {
        let mut run = TextRun::plain(text);
        {
            for (name, value) in marks.iter() {
                if value.is_null() {
                    continue;
                }
                if let Some((family, id, kind)) = schema.instance_of_mark(name, value) {
                    run.instances
                        .insert(InstanceId::from_parts(family, id), kind);
                } else if let Some(mark) = Mark::decode(name, value, schema) {
                    run.formatting.insert(mark);
                }
            }
        }
        run
    }
}

/// One element of the flat span list: a block boundary or a text run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    /// A block marker (one position) carrying the block's type, parents
    /// and attributes.
    Block(Block),
    /// A run of text.
    Text(TextRun),
}

impl Span {
    /// A block marker; takes a [`Block`] or a [`crate::model::BlockType`].
    pub fn block(block: impl Into<Block>) -> Span {
        Span::Block(block.into())
    }

    /// A plain text run.
    pub fn text(s: &str) -> Span {
        Span::Text(TextRun::plain(s))
    }

    /// A text run with the given formatting.
    pub fn formatted(s: &str, formatting: &[Mark]) -> Span {
        let mut run = TextRun::plain(s);
        run.formatting = formatting.iter().cloned().collect();
        Span::Text(run)
    }

    /// Positions covered: 1 for a block marker, the code point count for text.
    pub fn len(&self) -> usize {
        match self {
            Span::Block(_) => 1,
            Span::Text(run) => run.len(),
        }
    }

    /// Never true: a span always covers at least one position.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug)]
pub(crate) struct Unsupported;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MarkSets {
    pub(crate) formatting: BTreeSet<Mark>,
    pub(crate) instances: BTreeMap<InstanceId, InstanceKind>,
}

impl TextRun {
    pub(crate) fn marks(&self) -> MarkSets {
        MarkSets {
            formatting: self.formatting.clone(),
            instances: self.instances.clone(),
        }
    }

    pub(crate) fn with_marks(text: String, marks: MarkSets) -> TextRun {
        TextRun {
            text,
            formatting: marks.formatting,
            instances: marks.instances,
        }
    }
}

fn push_normalized(out: &mut Vec<TextRun>, run: TextRun) {
    if run.text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(last) if last.same_marks(&run) => last.text.push_str(&run.text),
        _ => out.push(run),
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Piece {
    Block(usize),
    Text(TextRun),
}

pub(crate) enum MarkChange {
    Format(Mark),
    Unformat(String),
    AddInstance(InstanceId, InstanceKind),
    RemoveInstance(InstanceId),
}

static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

#[cfg(test)]
thread_local! {
    pub(crate) static REVISIONS_ISSUED: Cell<usize> = const { Cell::new(0) };
}

fn next_revision() -> u64 {
    #[cfg(test)]
    REVISIONS_ISSUED.with(|count| count.set(count.get() + 1));
    NEXT_REVISION.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug)]
struct CachedBlock {
    id: Option<ObjectId>,
    block: Block,
    runs: Vec<TextRun>,
    len: usize,
    revision: u64,
    memo: OnceLock<BlockMemo>,
    marks: OnceLock<Vec<(Mark, std::ops::Range<usize>)>>,
    ends: OnceLock<Vec<usize>>,
}

impl CachedBlock {
    fn empty(id: Option<ObjectId>, block: Block) -> CachedBlock {
        CachedBlock {
            id,
            block,
            runs: Vec::new(),
            len: 0,
            revision: next_revision(),
            memo: OnceLock::new(),
            marks: OnceLock::new(),
            ends: OnceLock::new(),
        }
    }

    fn run_ends(&self) -> &[usize] {
        self.ends.get_or_init(|| {
            runs_walked(self.runs.len());
            let mut end = 0;
            self.runs
                .iter()
                .map(|run| {
                    end += run.len();
                    end
                })
                .collect()
        })
    }

    fn mark_spans(&self) -> &[(Mark, std::ops::Range<usize>)] {
        self.marks.get_or_init(|| {
            runs_read(self.runs.len());
            let mut open: BTreeMap<&Mark, usize> = BTreeMap::new();
            let mut out = Vec::new();
            let mut off = 0;
            for run in &self.runs {
                open.retain(|mark, start| {
                    let keep = run.formatting.contains(*mark);
                    if !keep {
                        out.push(((*mark).clone(), *start..off));
                    }
                    keep
                });
                for mark in &run.formatting {
                    open.entry(mark).or_insert(off);
                }
                off += run.len();
            }
            out.extend(
                open.into_iter()
                    .map(|(mark, start)| (mark.clone(), start..off)),
            );
            out.sort_by(|a, b| (a.1.start, a.1.end, &a.0).cmp(&(b.1.start, b.1.end, &b.0)));
            out
        })
    }

    fn same_text(&self, other: &CachedBlock) -> bool {
        self.len == other.len
            && self
                .runs
                .iter()
                .flat_map(|run| run.text.chars())
                .eq(other.runs.iter().flat_map(|run| run.text.chars()))
    }

    #[cfg(any(test, feature = "internals"))]
    fn same_shape(&self, other: &CachedBlock) -> bool {
        self.block == other.block
            && self.runs == other.runs
            && self.len == other.len
            && self.id == other.id
    }

    fn push_run(&mut self, run: TextRun) {
        if run.text.is_empty() {
            return;
        }
        self.len += run.len();
        match self.runs.last_mut() {
            Some(last) if last.same_marks(&run) => last.text.push_str(&run.text),
            _ => self.runs.push(run),
        }
    }

    fn boundary(&mut self, cp: usize) -> usize {
        let mut acc = 0;
        for i in 0..self.runs.len() {
            if acc == cp {
                return i;
            }
            let n = self.runs[i].len();
            if cp < acc + n {
                let byte = byte_offset(&self.runs[i].text, cp - acc).expect("offset within run");
                let tail = self.runs[i].text.split_off(byte);
                let mut new = self.runs[i].clone();
                new.text = tail;
                self.runs.insert(i + 1, new);
                return i + 1;
            }
            acc += n;
        }
        self.runs.len()
    }

    fn normalize(&mut self) {
        let old = std::mem::take(&mut self.runs);
        for run in old {
            if run.text.is_empty() {
                continue;
            }
            match self.runs.last_mut() {
                Some(last) if last.same_marks(&run) => last.text.push_str(&run.text),
                _ => self.runs.push(run),
            }
        }
    }

    fn delete_local(&mut self, cp: usize, count: usize, instances: &mut Vec<InstanceId>) {
        let i = self.boundary(cp);
        let j = self.boundary(cp + count);
        for run in &self.runs[i..j] {
            instances.extend(run.instances.keys().cloned());
        }
        self.runs.drain(i..j);
        self.len -= count;
        self.normalize();
    }
}

type ClaimKey = (InstanceId, InstanceKind);

#[derive(Clone, Debug, Default)]
pub(crate) struct BlockClaims {
    by_off: BTreeMap<usize, ClaimKey>,
    tree: OnceLock<crate::model::inline::BlockTree>,
}

impl BlockClaims {
    pub(crate) fn by_offset(&self) -> &BTreeMap<usize, ClaimKey> {
        &self.by_off
    }
}

#[derive(Clone, Debug, Default)]
struct BlockMemo {
    candidates: BTreeMap<ClaimKey, Vec<usize>>,
    local: BlockClaims,
    stored: BTreeMap<InstanceId, (InstanceKind, Range)>,
}

fn resolve_claims(candidates: &BTreeMap<ClaimKey, Vec<usize>>) -> BTreeMap<usize, ClaimKey> {
    let mut order: Vec<&ClaimKey> = candidates.keys().collect();
    order.sort_by_key(|key| (candidates[*key].len(), &key.0, key.1));
    let mut by_pos: BTreeMap<usize, ClaimKey> = BTreeMap::new();
    for key in order {
        if let Some(&pos) = candidates[key].iter().find(|p| !by_pos.contains_key(p)) {
            by_pos.insert(pos, key.clone());
        }
    }
    by_pos
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AtomClaims<'a> {
    cache: &'a SpanCache,
    across: Option<&'a [BlockClaims]>,
}

impl<'a> AtomClaims<'a> {
    pub(crate) fn block(&self, b: usize) -> &'a BlockClaims {
        match self.across {
            Some(across) => &across[b],
            None => {
                &self.cache.blocks[b]
                    .memo
                    .get()
                    .expect("SpanCache::claims read every block")
                    .local
            }
        }
    }

    pub(crate) fn base(&self, b: usize) -> usize {
        self.cache.starts[b] + 1
    }

    pub(crate) fn block_count(&self) -> usize {
        self.cache.blocks.len()
    }

    fn locate_text(&self, pos: usize) -> Option<(usize, usize)> {
        let (b, off) = self.cache.locate(pos)?;
        (off > 0).then(|| (b, off - 1))
    }

    pub(crate) fn atoms(&self) -> impl Iterator<Item = (usize, &'a InstanceId)> + 'a {
        let claims = *self;
        (0..self.block_count()).flat_map(move |b| {
            let base = claims.base(b);
            claims
                .block(b)
                .by_off
                .iter()
                .filter(|(_, (_, kind))| kind.is_atomic())
                .map(move |(off, (id, _))| (base + off, id))
        })
    }

    pub(crate) fn at(&self, pos: usize) -> Option<&'a (InstanceId, InstanceKind)> {
        let (b, off) = self.locate_text(pos)?;
        self.block(b).by_off.get(&off)
    }

    pub(crate) fn tokens_in(
        &self,
        range: Range,
    ) -> impl Iterator<Item = (usize, &'a InstanceId, TokenRole)> + 'a {
        let claims = *self;
        let blocks = if range.is_empty() || self.block_count() == 0 {
            0..0
        } else {
            self.cache.block_index_at(range.start)..self.cache.block_index_at(range.end - 1) + 1
        };
        blocks.flat_map(move |b| {
            let base = claims.base(b);
            claims
                .block(b)
                .by_off
                .range(range.start.saturating_sub(base)..range.end.saturating_sub(base))
                .filter_map(move |(off, (id, kind))| {
                    kind.token().map(|role| (base + off, id, role))
                })
        })
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ClaimsById {
    pub(crate) atoms: BTreeMap<InstanceId, Range>,
    pub(crate) tokens: BTreeMap<InstanceId, crate::model::inline::Tokens>,
}

#[derive(Clone, Debug, Default)]
struct ClaimCounts {
    blocks: HashMap<ClaimKey, u32>,
    spanning: usize,
    stored: HashMap<InstanceId, u32>,
}

impl ClaimCounts {
    fn add(&mut self, memo: &BlockMemo) {
        for id in memo.stored.keys() {
            *self.stored.entry(id.clone()).or_default() += 1;
        }
        for key in memo.candidates.keys() {
            let n = self.blocks.entry(key.clone()).or_default();
            *n += 1;
            if *n == 2 {
                self.spanning += 1;
            }
        }
    }

    fn remove(&mut self, memo: &BlockMemo) {
        for id in memo.stored.keys() {
            if let Some(n) = self.stored.get_mut(id) {
                *n -= 1;
                if *n == 0 {
                    self.stored.remove(id);
                }
            }
        }
        for key in memo.candidates.keys() {
            if let Some(n) = self.blocks.get_mut(key) {
                *n -= 1;
                if *n == 1 {
                    self.spanning -= 1;
                } else if *n == 0 {
                    self.blocks.remove(key);
                }
            }
        }
    }
}

const SCANS_BEFORE_ID_INDEX: usize = 16;

#[derive(Clone, Debug, Default)]
struct IdIndex {
    scans: usize,
    map: Option<HashMap<ObjectId, usize>>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static BLOCKS_VISITED_BY_ID: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn visited_by_id(n: usize) {
    BLOCKS_VISITED_BY_ID.with(|count| count.set(count.get() + n));
}

#[cfg(not(test))]
fn visited_by_id(_: usize) {}

#[cfg(test)]
thread_local! {
    pub(crate) static RUNS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn runs_read(n: usize) {
    RUNS_READ.with(|count| count.set(count.get() + n));
}

#[cfg(not(test))]
fn runs_read(_: usize) {}

#[cfg(test)]
thread_local! {
    pub(crate) static RUNS_WALKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn runs_walked(n: usize) {
    RUNS_WALKED.with(|count| count.set(count.get() + n));
}

#[cfg(not(test))]
fn runs_walked(_: usize) {}

#[cfg(test)]
thread_local! {
    pub(crate) static INSTANCES_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn instances_read(n: usize) {
    INSTANCES_READ.with(|count| count.set(count.get() + n));
}

#[cfg(not(test))]
fn instances_read(_: usize) {}

#[derive(Debug)]
pub(crate) struct SpanCache {
    blocks: Vec<Arc<CachedBlock>>,
    starts: Vec<usize>,
    by_id: RefCell<IdIndex>,
    counts: RefCell<ClaimCounts>,
    unread_from: Cell<usize>,
    across: OnceCell<Vec<BlockClaims>>,
    by_instance: OnceCell<ClaimsById>,
    instances: RefCell<Option<Arc<InstanceRanges>>>,
    foreign_marks: bool,
    touches: Touches,
}

pub(crate) fn shown_exactly(name: &str, value: &crate::store::Scalar, schema: &Schema) -> bool {
    if value.is_null() {
        return true;
    }
    if schema.instance_id_of(name).is_some() {
        return schema
            .instance_of_mark(name, value)
            .is_some_and(|(_, _, kind)| *value == kind.stored_value());
    }
    Mark::decode(name, value, schema).is_some_and(|mark| mark.encode(schema) == *value)
}

pub(crate) type InstanceRanges = BTreeMap<InstanceId, (InstanceKind, Range)>;

impl Clone for SpanCache {
    /// A copy that shares every block with this cache until one of the
    /// two changes it. Every block's part of the claim is read first, so
    /// the blocks the two share carry it read and counted in both.
    fn clone(&self) -> SpanCache {
        self.read_unread_blocks();
        SpanCache {
            blocks: self.blocks.clone(),
            starts: self.starts.clone(),
            by_id: self.by_id.clone(),
            counts: self.counts.clone(),
            unread_from: self.unread_from.clone(),
            across: self.across.clone(),
            by_instance: self.by_instance.clone(),
            instances: self.instances.clone(),
            foreign_marks: self.foreign_marks,
            touches: Touches::default(),
        }
    }
}

impl SpanCache {
    pub(crate) fn rebuild(store: &dyn Store, schema: &Schema) -> Result<SpanCache> {
        let mut blocks: Vec<CachedBlock> = Vec::new();
        let mut foreign_marks = false;
        for span in store.spans() {
            match span {
                Segment::Block { id, map, .. } => {
                    let block = schema.read_block(Block::from_map(&map));
                    blocks.push(CachedBlock::empty(Some(id), block));
                }
                Segment::Text { text, marks } => {
                    if blocks.is_empty() {
                        let owed = Block::from_map(&leading_text_block(schema));
                        blocks.push(CachedBlock::empty(None, schema.read_block(owed)));
                    }
                    let block = blocks.last_mut().expect("a block was pushed above");
                    foreign_marks = foreign_marks
                        || marks
                            .iter()
                            .any(|(name, value)| !shown_exactly(name, value, schema));
                    block.push_run(TextRun::from_markset(text, &marks, schema));
                }
            }
        }
        if blocks.is_empty() {
            return Err(ModelError::Invariant("document has no block marker".into()));
        }
        let mut cache = SpanCache {
            blocks: blocks.into_iter().map(Arc::new).collect(),
            starts: Vec::new(),
            by_id: RefCell::default(),
            counts: RefCell::default(),
            unread_from: Cell::new(0),
            across: OnceCell::new(),
            by_instance: OnceCell::new(),
            instances: RefCell::new(None),
            foreign_marks,
            touches: Touches::default(),
        };
        cache.recompute_starts(0);
        Ok(cache)
    }

    pub(crate) fn has_foreign_marks(&self) -> bool {
        self.foreign_marks
    }

    pub(crate) fn note_foreign_mark(&mut self) {
        self.foreign_marks = true;
    }

    #[cfg(any(test, feature = "internals"))]
    pub(crate) fn same_shape(&self, other: &SpanCache) -> bool {
        self.starts == other.starts
            && self.blocks.len() == other.blocks.len()
            && self
                .blocks
                .iter()
                .zip(&other.blocks)
                .all(|(a, b)| a.same_shape(b))
    }

    fn recompute_starts(&mut self, from: usize) {
        self.starts.truncate(from);
        let mut pos = if from == 0 {
            0
        } else {
            self.starts[from - 1] + 1 + self.blocks[from - 1].len
        };
        for block in &self.blocks[from..] {
            self.starts.push(pos);
            pos += 1 + block.len;
        }
    }

    pub(crate) fn total_len(&self) -> usize {
        let last = self.blocks.len() - 1;
        self.starts[last] + 1 + self.blocks[last].len
    }

    pub(crate) fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub(crate) fn is_block_start(&self, pos: usize) -> bool {
        self.starts.binary_search(&pos).is_ok()
    }

    pub(crate) fn block_start(&self, index: usize) -> usize {
        self.starts[index]
    }

    pub(crate) fn block_index_at(&self, pos: usize) -> usize {
        self.starts.partition_point(|s| *s <= pos).saturating_sub(1)
    }

    pub(crate) fn block_info(&self, index: usize) -> PositionedBlock {
        let block = self.blocks[index].block.clone();
        PositionedBlock {
            index,
            range: Range::new(
                self.starts[index],
                self.starts[index] + 1 + self.blocks[index].len,
            ),
            block,
        }
    }

    pub(crate) fn text_bounds(&self, index: usize) -> (usize, usize) {
        let start = self.starts[index] + 1;
        (start, start + self.blocks[index].len)
    }

    pub(crate) fn block_parts(&self, index: usize) -> (&Block, usize) {
        let cached = &self.blocks[index];
        (&cached.block, cached.len)
    }

    pub(crate) fn runs(&self, index: usize) -> Option<Cow<'_, [TextRun]>> {
        (index < self.blocks.len()).then(|| self.published_runs(index))
    }

    pub(crate) fn is_atom(&self, index: usize, schema: &Schema) -> bool {
        self.blocks.get(index).is_some_and(|b| {
            schema
                .block(&b.block.type_name)
                .is_some_and(|spec| spec.content == BlockContent::Atom)
        })
    }

    pub(crate) fn set_block(&mut self, index: usize, block: Block) {
        self.forget_document_memos();
        Arc::make_mut(&mut self.blocks[index]).block = block;
    }

    fn locate(&self, pos: usize) -> Option<(usize, usize)> {
        if pos > self.total_len() {
            return None;
        }
        let b = self.block_index_at(pos);
        Some((b, pos - self.starts[b]))
    }

    pub(crate) fn spans(&self) -> Vec<Span> {
        let mut out = Vec::with_capacity(self.blocks.iter().map(|b| 1 + b.runs.len()).sum());
        for b in 0..self.blocks.len() {
            out.push(Span::Block(self.blocks[b].block.clone()));
            out.extend(self.published_runs(b).iter().cloned().map(Span::Text));
        }
        out
    }

    pub(crate) fn spans_in(&self, range: Range) -> Vec<Span> {
        let first = self.block_index_at(range.start);
        let last = if range.is_empty() {
            first
        } else {
            self.block_index_at(range.end - 1)
        };
        let mut out = Vec::new();
        for b in first..=last.max(first) {
            out.push(Span::Block(self.blocks[b].block.clone()));
            out.extend(self.published_runs(b).iter().cloned().map(Span::Text));
        }
        out
    }

    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        for block in &self.blocks {
            out.push('\u{fffc}');
            for run in &block.runs {
                out.push_str(&run.text);
            }
        }
        out
    }

    pub(crate) fn block_text(&self, index: usize) -> Option<String> {
        self.blocks
            .get(index)
            .map(|b| b.runs.iter().map(|r| r.text.as_str()).collect())
    }

    pub(crate) fn marks_at(&self, pos: usize) -> Option<MarkSets> {
        let mut marks = self.run_at(pos).map(TextRun::marks)?;
        if marks.instances.values().any(|k| k.is_claimed()) {
            marks.instances.retain(|_, k| k.is_range());
            if let Some((id, kind)) = self.claims().at(pos) {
                marks.instances.insert(id.clone(), *kind);
            }
        }
        Some(marks)
    }

    pub(crate) fn run_at(&self, pos: usize) -> Option<&TextRun> {
        let (b, off) = self.locate(pos)?;
        if off == 0 {
            return None;
        }
        let block = &self.blocks[b];
        let i = block.run_ends().partition_point(|end| *end < off);
        block.runs.get(i)
    }

    pub(crate) fn marks_at_pos(&self, pos: usize) -> BTreeSet<Mark> {
        self.run_at(pos)
            .map(|r| r.formatting.clone())
            .unwrap_or_default()
    }

    pub(crate) fn annotations_at(&self, pos: usize) -> Vec<InstanceId> {
        self.run_at(pos)
            .map(|r| r.annotations().cloned().collect())
            .unwrap_or_default()
    }

    pub(crate) fn atoms_at(&self, pos: usize) -> Vec<InstanceId> {
        self.claims()
            .at(pos)
            .filter(|(_, kind)| kind.is_atomic())
            .map(|(id, _)| id.clone())
            .into_iter()
            .collect()
    }

    pub(crate) fn atom_ranges(&self) -> BTreeMap<InstanceId, Range> {
        self.claims_by_id().atoms.clone()
    }

    pub(crate) fn atom_range(&self, id: &InstanceId) -> Option<Range> {
        self.claims_by_id().atoms.get(id).copied()
    }

    pub(crate) fn claims(&self) -> AtomClaims<'_> {
        self.read_unread_blocks();
        let across = (self.counts.borrow().spanning > 0).then(|| {
            self.across
                .get_or_init(|| self.resolve_across_blocks())
                .as_slice()
        });
        AtomClaims {
            cache: self,
            across,
        }
    }

    pub(crate) fn claims_by_id(&self) -> &ClaimsById {
        self.by_instance.get_or_init(|| {
            let claims = self.claims();
            let mut by_id = ClaimsById::default();
            for b in 0..self.blocks.len() {
                let base = claims.base(b);
                for (off, (id, kind)) in &claims.block(b).by_off {
                    let pos = base + off;
                    match kind.token() {
                        Some(role) => {
                            let tokens = by_id.tokens.entry(id.clone()).or_default();
                            match role {
                                TokenRole::Open => tokens.open = Some(pos),
                                TokenRole::Close => tokens.close = Some(pos),
                            }
                        }
                        None => {
                            by_id.atoms.insert(id.clone(), Range::new(pos, pos + 1));
                        }
                    }
                }
            }
            by_id
        })
    }

    fn read_unread_blocks(&self) {
        let from = self.unread_from.get();
        if from == usize::MAX {
            return;
        }
        let mut counts = self.counts.borrow_mut();
        for block in &self.blocks[from.min(self.blocks.len())..] {
            if block.memo.get().is_none() {
                let memo = Self::read_block_memo(block);
                counts.add(&memo);
                let _ = block.memo.set(memo);
            }
        }
        self.unread_from.set(usize::MAX);
    }

    fn read_block_memo(block: &CachedBlock) -> BlockMemo {
        let mut candidates: BTreeMap<ClaimKey, Vec<usize>> = BTreeMap::new();
        let mut stored: BTreeMap<InstanceId, (InstanceKind, Range)> = BTreeMap::new();
        let mut off = 0;
        runs_read(block.runs.len());
        for run in &block.runs {
            let n = run.len();
            for (id, kind) in &run.instances {
                match stored.get_mut(id) {
                    Some((_, range)) => range.end = off + n,
                    None => {
                        stored.insert(id.clone(), (*kind, Range::new(off, off + n)));
                    }
                }
            }
            if run.instances.values().any(|k| k.is_claimed()) {
                let here: Vec<usize> = run
                    .text
                    .chars()
                    .enumerate()
                    .filter(|(_, ch)| *ch == crate::model::atoms::SENTINEL)
                    .map(|(k, _)| off + k)
                    .collect();
                if !here.is_empty() {
                    for (id, kind) in &run.instances {
                        if kind.is_claimed() {
                            candidates
                                .entry((id.clone(), *kind))
                                .or_default()
                                .extend(&here);
                        }
                    }
                }
            }
            off += n;
        }
        let local = BlockClaims {
            by_off: resolve_claims(&candidates),
            tree: OnceLock::new(),
        };
        BlockMemo {
            candidates,
            local,
            stored,
        }
    }

    fn resolve_across_blocks(&self) -> Vec<BlockClaims> {
        let mut candidates: BTreeMap<ClaimKey, Vec<usize>> = BTreeMap::new();
        for (b, block) in self.blocks.iter().enumerate() {
            let base = self.starts[b] + 1;
            let memo = block.memo.get().expect("every block's part is read");
            for (key, offs) in &memo.candidates {
                candidates
                    .entry(key.clone())
                    .or_default()
                    .extend(offs.iter().map(|off| base + off));
            }
        }
        let mut out: Vec<BlockClaims> = vec![BlockClaims::default(); self.blocks.len()];
        for (pos, key) in resolve_claims(&candidates) {
            let b = self.block_index_at(pos);
            out[b].by_off.insert(pos - self.starts[b] - 1, key);
        }
        out
    }

    fn touch_block(&mut self, b: usize) -> &mut CachedBlock {
        self.mark_unread(b);
        self.forget_document_memos();
        let shared = &mut self.blocks[b];
        if let Some(memo) = shared.memo.get() {
            self.counts.get_mut().remove(memo);
        }
        if Arc::get_mut(shared).is_none() {
            *shared = Arc::new(CachedBlock {
                id: shared.id.clone(),
                block: shared.block.clone(),
                runs: shared.runs.clone(),
                len: shared.len,
                revision: shared.revision,
                memo: OnceLock::new(),
                marks: OnceLock::new(),
                ends: OnceLock::new(),
            });
        }
        let block = Arc::get_mut(shared).expect("copied when shared");
        block.memo.take();
        block.marks.take();
        block.ends.take();
        block
    }

    fn touch_text(&mut self, b: usize) -> &mut CachedBlock {
        if let Some(id) = &self.blocks[b].id {
            self.touches.text.push(id.clone());
        }
        let block = self.touch_block(b);
        block.revision = next_revision();
        block
    }

    pub(crate) fn take_touches(&mut self) -> Touches {
        std::mem::take(&mut self.touches)
    }

    pub(crate) fn touches_since(&self, old: &SpanCache) -> Touches {
        let before: HashMap<&ObjectId, (usize, &CachedBlock)> = old
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, block)| block.id.as_ref().map(|id| (id, (i, &**block))))
            .collect();
        let mut touches = Touches::default();
        let mut kept = std::collections::HashSet::with_capacity(self.blocks.len());
        let mut last = None;
        for block in &self.blocks {
            let Some(id) = &block.id else {
                continue;
            };
            kept.insert(id);
            let Some(&(index, prev)) = before.get(id) else {
                touches.added.push(id.clone());
                continue;
            };
            touches.order |= last.is_some_and(|last| index < last);
            last = Some(index);
            if prev.revision != block.revision {
                touches.text.push(id.clone());
            } else if prev.block != block.block || prev.runs != block.runs {
                touches.formatting.push(id.clone());
            }
            if prev.runs != block.runs {
                for run in prev.runs.iter().chain(&block.runs) {
                    touches.annotations.extend(run.instances.keys().cloned());
                }
            }
        }
        for block in &old.blocks {
            if let Some(id) = &block.id
                && !kept.contains(id)
            {
                touches.removed.push(id.clone());
                for run in &block.runs {
                    touches.annotations.extend(run.instances.keys().cloned());
                }
            }
        }
        touches
    }

    pub(crate) fn revision(&self, index: usize) -> u64 {
        self.blocks[index].revision
    }

    pub(crate) fn keep_revisions(&mut self, old: &SpanCache) {
        let by_id: HashMap<&ObjectId, &CachedBlock> = old
            .blocks
            .iter()
            .filter_map(|block| block.id.as_ref().map(|id| (id, &**block)))
            .collect();
        for shared in &mut self.blocks {
            let Some(before) = shared.id.as_ref().and_then(|id| by_id.get(id)) else {
                continue;
            };
            if before.same_text(shared) {
                Arc::make_mut(shared).revision = before.revision;
            }
        }
    }

    fn forget_block(&mut self, block: &CachedBlock) {
        if let Some(memo) = block.memo.get() {
            self.counts.get_mut().remove(memo);
        }
        self.forget_document_memos();
    }

    fn mark_unread(&mut self, b: usize) {
        let from = self.unread_from.get_mut();
        *from = (*from).min(b);
    }

    fn forget_document_memos(&mut self) {
        self.across.take();
        self.by_instance.take();
        *self.instances.get_mut() = None;
    }

    pub(crate) fn inline_trees(&self) -> crate::model::inline::InlineTrees<'_> {
        crate::model::inline::InlineTrees::new(self.claims(), self)
    }

    pub(crate) fn block_tree<'a>(
        claims: &AtomClaims<'a>,
        b: usize,
    ) -> &'a crate::model::inline::BlockTree {
        let part = claims.block(b);
        part.tree
            .get_or_init(|| crate::model::inline::BlockTree::derive(&part.by_off))
    }

    fn published_runs(&self, b: usize) -> Cow<'_, [TextRun]> {
        let runs = &self.blocks[b].runs;
        if !runs
            .iter()
            .any(|run| run.instances.values().any(|k| k.is_claimed()))
        {
            return Cow::Borrowed(runs);
        }
        let claims = self.claims();
        let claimed = claims.block(b).by_offset();
        let mut out: Vec<TextRun> = Vec::with_capacity(runs.len() + 2);
        let mut off = 0;
        for run in runs {
            if !run.instances.values().any(|k| k.is_claimed()) {
                push_normalized(&mut out, run.clone());
                off += run.len();
                continue;
            }
            for (k, ch) in run.text.chars().enumerate() {
                let mut piece = run.clone();
                piece.text = ch.to_string();
                piece.instances.retain(|_, kind| kind.is_range());
                if let Some((id, kind)) = claimed.get(&(off + k)) {
                    piece.instances.insert(id.clone(), *kind);
                }
                push_normalized(&mut out, piece);
            }
            off += run.len();
        }
        Cow::Owned(out)
    }

    pub(crate) fn stored_extent(&self, name: &str, schema: &Schema) -> Option<Range> {
        let instance = schema.instance_id_of(name)?;
        if !self.stores(&instance) {
            return None;
        }
        self.stored_hull(&instance, |_| true)
    }

    fn stored_hull(
        &self,
        instance: &InstanceId,
        keep: impl Fn(InstanceKind) -> bool,
    ) -> Option<Range> {
        let mut hull: Option<Range> = None;
        for (b, block) in self.blocks.iter().enumerate() {
            let Some((kind, range)) = block.memo.get().and_then(|memo| memo.stored.get(instance))
            else {
                continue;
            };
            if !keep(*kind) {
                continue;
            }
            let base = self.starts[b] + 1;
            let (start, end) = (base + range.start, base + range.end);
            hull = Some(match hull {
                None => Range::new(start, end),
                Some(r) => Range::new(r.start.min(start), r.end.max(end)),
            });
        }
        hull
    }

    pub(crate) fn stores_name(&self, name: &str, schema: &Schema) -> bool {
        schema
            .instance_id_of(name)
            .is_some_and(|instance| self.stores(&instance))
    }

    fn stores(&self, instance: &InstanceId) -> bool {
        self.read_unread_blocks();
        self.counts.borrow().stored.contains_key(instance)
    }

    pub(crate) fn instance_ranges(&self) -> Arc<InstanceRanges> {
        if let Some(ranges) = self.instances.borrow().as_ref() {
            return ranges.clone();
        }
        let ranges = Arc::new(self.read_instance_ranges());
        *self.instances.borrow_mut() = Some(ranges.clone());
        ranges
    }

    pub(crate) fn range_instance(&self, id: &InstanceId) -> Option<Range> {
        if let Some(ranges) = self.instances.borrow().as_ref() {
            return ranges
                .get(id)
                .filter(|(kind, _)| kind.is_range())
                .map(|(_, range)| *range);
        }
        if !self.stores(id) {
            return None;
        }
        self.stored_hull(id, InstanceKind::is_range)
    }

    pub(crate) fn mark_ranges_of(&self, names: &BTreeSet<String>) -> Vec<(Mark, Range)> {
        let mut out = Vec::new();
        if names.is_empty() {
            return out;
        }
        for (b, block) in self.blocks.iter().enumerate() {
            let base = self.starts[b] + 1;
            out.extend(
                block
                    .mark_spans()
                    .iter()
                    .filter(|(mark, _)| names.contains(&mark.name))
                    .map(|(mark, span)| {
                        (mark.clone(), Range::new(base + span.start, base + span.end))
                    }),
            );
        }
        out
    }

    pub(crate) fn range_instances_of_families(
        &self,
        families: &BTreeSet<String>,
    ) -> BTreeMap<InstanceId, Range> {
        self.read_unread_blocks();
        let firsts: Vec<InstanceId> = families
            .iter()
            .map(|family| InstanceId::from_parts(family.as_str(), ""))
            .collect();
        let mut out: BTreeMap<InstanceId, Range> = BTreeMap::new();
        for (b, block) in self.blocks.iter().enumerate() {
            let base = self.starts[b] + 1;
            let memo = block
                .memo
                .get()
                .expect("read_unread_blocks read every block");
            for first in &firsts {
                let of_family = memo
                    .stored
                    .range(first..)
                    .take_while(|(id, _)| id.family() == first.family())
                    .filter(|(_, (kind, _))| kind.is_range())
                    .inspect(|_| instances_read(1));
                for (id, (_, range)) in of_family {
                    let (start, end) = (base + range.start, base + range.end);
                    match out.get_mut(id) {
                        Some(hull) => {
                            hull.start = hull.start.min(start);
                            hull.end = hull.end.max(end);
                        }
                        None => {
                            out.insert(id.clone(), Range::new(start, end));
                        }
                    }
                }
            }
        }
        out
    }

    fn read_instance_ranges(&self) -> InstanceRanges {
        let claims = self.claims();
        let mut ranges = InstanceRanges::new();
        for (b, block) in self.blocks.iter().enumerate() {
            let base = claims.base(b);
            let memo = block
                .memo
                .get()
                .expect("SpanCache::claims read every block");
            let stored = memo
                .stored
                .iter()
                .filter(|(_, (kind, _))| kind.is_range())
                .map(|(id, (kind, range))| (id, *kind, base + range.start, base + range.end));
            let claimed = claims
                .block(b)
                .by_off
                .iter()
                .map(|(off, (id, kind))| (id, *kind, base + off, base + off + 1));
            for (id, kind, start, end) in stored.chain(claimed) {
                match ranges.get_mut(id) {
                    Some((_, hull)) => {
                        hull.start = hull.start.min(start);
                        hull.end = hull.end.max(end);
                    }
                    None => {
                        ranges.insert(id.clone(), (kind, Range::new(start, end)));
                    }
                }
            }
        }
        ranges
    }

    pub(crate) fn block_by_id(&self, id: &ObjectId) -> Option<usize> {
        let mut index = self.by_id.borrow_mut();
        if index.map.is_none() {
            if index.scans < SCANS_BEFORE_ID_INDEX {
                index.scans += 1;
                let found = self.blocks.iter().position(|b| b.id.as_ref() == Some(id));
                visited_by_id(found.map_or(self.blocks.len(), |b| b + 1));
                return found;
            }
            index.map = Some(self.id_map());
            visited_by_id(self.blocks.len());
        }
        index.map.as_ref().and_then(|map| map.get(id).copied())
    }

    fn id_map(&self) -> HashMap<ObjectId, usize> {
        let mut map = HashMap::with_capacity(self.blocks.len());
        for (b, block) in self.blocks.iter().enumerate() {
            if let Some(id) = &block.id {
                map.entry(id.clone()).or_insert(b);
            }
        }
        map
    }

    fn blocks_moved(&mut self) {
        let index = self.by_id.get_mut();
        index.scans = 0;
        index.map = None;
    }

    pub(crate) fn block_id(&self, index: usize) -> Option<&ObjectId> {
        self.blocks.get(index).and_then(|b| b.id.as_ref())
    }

    pub(crate) fn claims_within(&self, b: usize, offsets: std::ops::Range<usize>) -> bool {
        self.claims()
            .block(b)
            .by_off
            .range(offsets)
            .next()
            .is_some()
    }

    pub(crate) fn slice(&self, range: Range) -> Vec<Piece> {
        let mut out = Vec::new();
        if range.is_empty() || range.start >= self.total_len() {
            return out;
        }
        let end = range.end.min(self.total_len());
        let mut b = self.block_index_at(range.start);
        while b < self.blocks.len() && self.starts[b] < end {
            let marker = self.starts[b];
            if marker >= range.start {
                out.push(Piece::Block(b));
            }
            let mut pos = marker + 1;
            let runs = self.published_runs(b);
            runs_walked(runs.len());
            for run in runs.iter() {
                let n = run.len();
                let lo = range.start.max(pos);
                let hi = end.min(pos + n);
                if lo < hi {
                    let a = byte_offset(&run.text, lo - pos).expect("within run");
                    let z = byte_offset(&run.text, hi - pos).expect("within run");
                    let mut piece = run.clone();
                    piece.text = run.text[a..z].to_owned();
                    out.push(Piece::Text(piece));
                }
                pos += n;
            }
            b += 1;
        }
        out
    }

    pub(crate) fn insert_text(
        &mut self,
        pos: usize,
        run: TextRun,
    ) -> std::result::Result<usize, Unsupported> {
        let (mut b, mut off) = self.locate(pos).ok_or(Unsupported)?;
        if off == 0 {
            if b == 0 {
                return Err(Unsupported);
            }
            b -= 1;
            off = self.blocks[b].len + 1;
        }
        let n = run.len();
        let block = self.touch_text(b);
        let i = block.boundary(off - 1);
        block.runs.insert(i, run);
        block.len += n;
        block.normalize();
        self.recompute_starts(b + 1);
        Ok(b)
    }

    pub(crate) fn delete(
        &mut self,
        pos: usize,
        len: usize,
    ) -> std::result::Result<(usize, bool), Unsupported> {
        if pos + len > self.total_len() {
            return Err(Unsupported);
        }
        let (mut b, mut off) = self.locate(pos).ok_or(Unsupported)?;
        let first = b;
        let mut lowest = b;
        let mut remaining = len;
        let mut removed = false;
        while remaining > 0 {
            if off == 0 {
                if b == 0 {
                    return Err(Unsupported);
                }
                let block = self.blocks.remove(b);
                self.forget_block(&block);
                self.blocks_moved();
                if let Some(id) = &block.id {
                    self.touches.removed.push(id.clone());
                }
                removed = true;
                if block.len < remaining {
                    for run in &block.runs {
                        self.touches
                            .annotations
                            .extend(run.instances.keys().cloned());
                    }
                    self.touch_block(b - 1);
                    lowest = lowest.min(b - 1);
                    remaining -= 1 + block.len;
                    continue;
                }
                let runs =
                    Arc::try_unwrap(block).map_or_else(|shared| shared.runs.clone(), |b| b.runs);
                let prev = if runs.is_empty() {
                    self.touch_block(b - 1)
                } else {
                    self.touch_text(b - 1)
                };
                let prev_len = prev.len;
                for run in runs {
                    prev.push_run(run);
                }
                remaining -= 1;
                b -= 1;
                off = prev_len + 1;
            } else {
                let local = off - 1;
                let take = remaining.min(self.blocks[b].len - local);
                if take > 0 {
                    let mut instances = std::mem::take(&mut self.touches.annotations);
                    self.touch_text(b).delete_local(local, take, &mut instances);
                    self.touches.annotations = instances;
                    remaining -= take;
                }
                if remaining > 0 {
                    b += 1;
                    off = 0;
                }
            }
        }
        let first = first.min(b).min(lowest);
        self.recompute_starts(first + 1);
        Ok((first, removed))
    }

    pub(crate) fn insert_block(
        &mut self,
        pos: usize,
        id: ObjectId,
        block: Block,
    ) -> std::result::Result<(usize, usize), Unsupported> {
        self.forget_document_memos();
        self.blocks_moved();
        let total = self.total_len();
        if pos > total {
            return Err(Unsupported);
        }
        if pos == total {
            self.blocks
                .push(Arc::new(CachedBlock::empty(Some(id), block)));
            let last = self.blocks.len() - 1;
            self.mark_unread(last);
            self.recompute_starts(last);
            return Ok((last - 1, last));
        }
        let (b, off) = self.locate(pos).ok_or(Unsupported)?;
        if off == 0 {
            self.blocks
                .insert(b, Arc::new(CachedBlock::empty(Some(id), block)));
            self.mark_unread(b);
            self.recompute_starts(b);
            Ok((b, b + 1))
        } else {
            let local = off - 1;
            let split = if local < self.blocks[b].len {
                self.touch_text(b)
            } else {
                self.touch_block(b)
            };
            let i = split.boundary(local);
            let tail = split.runs.split_off(i);
            let tail_len = split.len - local;
            split.len = local;
            self.blocks.insert(
                b + 1,
                Arc::new(CachedBlock {
                    id: Some(id),
                    block,
                    runs: tail,
                    len: tail_len,
                    revision: next_revision(),
                    memo: OnceLock::new(),
                    marks: OnceLock::new(),
                    ends: OnceLock::new(),
                }),
            );
            self.recompute_starts(b + 1);
            Ok((b, b + 1))
        }
    }

    pub(crate) fn change_marks(
        &mut self,
        range: Range,
        change: &MarkChange,
    ) -> Option<(usize, usize)> {
        self.forget_document_memos();
        if range.is_empty() {
            return None;
        }
        let mut touched: Option<(usize, usize)> = None;
        let mut b = self.block_index_at(range.start);
        while b < self.blocks.len() && self.starts[b] < range.end {
            let text_start = self.starts[b] + 1;
            let text_end = text_start + self.blocks[b].len;
            let lo = range.start.max(text_start);
            let hi = range.end.min(text_end);
            if lo < hi {
                let block = self.touch_block(b);
                let i = block.boundary(lo - text_start);
                let j = block.boundary(hi - text_start);
                for run in &mut block.runs[i..j] {
                    match change {
                        MarkChange::Format(mark) => {
                            run.formatting.retain(|m| m.name != mark.name);
                            run.formatting.insert(mark.clone());
                        }
                        MarkChange::Unformat(name) => {
                            run.formatting.retain(|m| &m.name != name);
                        }
                        MarkChange::AddInstance(id, kind) => {
                            run.instances.insert(id.clone(), *kind);
                        }
                        MarkChange::RemoveInstance(id) => {
                            run.instances.remove(id);
                        }
                    }
                }
                block.normalize();
                touched = Some(match touched {
                    None => (b, b),
                    Some((lo, _)) => (lo, b),
                });
            }
            b += 1;
        }
        touched
    }
}

impl Document {
    /// The whole document as spans, from the cache.
    pub fn spans(&self) -> Vec<Span> {
        self.cache.spans()
    }

    /// The spans of every block that intersects `range` (whole blocks, block
    /// marker first). An empty range selects the block containing its position.
    pub fn spans_in(&self, range: impl Into<Range>) -> Vec<Span> {
        self.cache.spans_in(range.into())
    }

    /// A fresh span list read from the store, bypassing the cache. Slow on
    /// large documents; exists for verification.
    ///
    /// # Errors
    ///
    /// The store's error when it cannot be read.
    #[cfg(any(test, feature = "internals"))]
    #[cfg(any(test, feature = "internals"))]
    pub fn spans_uncached(&self) -> Result<Vec<Span>> {
        Ok(SpanCache::rebuild(self.store.as_ref(), &self.schema)?.spans())
    }

    /// Check the cache (including what the public spans do not show: block
    /// positions and ids) against a fresh read from the store. Slow; exists
    /// for tests.
    ///
    /// # Errors
    ///
    /// [`ModelError::Invariant`] naming the first difference.
    #[cfg(any(test, feature = "internals"))]
    #[cfg(any(test, feature = "internals"))]
    pub fn verify_cache(&self) -> Result<()> {
        let fresh = SpanCache::rebuild(self.store.as_ref(), &self.schema)?;
        if self.cache.same_shape(&fresh) {
            Ok(())
        } else {
            Err(ModelError::Invariant(format!(
                "span cache out of sync:\n cached: {:?}\n fresh:  {:?}",
                self.cache, fresh
            )))
        }
    }

    /// The full content with block markers rendered as U+FFFC.
    ///
    /// An inline atom's sentinel is *also* U+FFFC ([`crate::model::atoms::SENTINEL`]), so this flat
    /// form does not tell the two apart. Nothing needs it to: a block marker is asked for with
    /// [`Contents::is_block`](crate::model::Contents::is_block) and an atom with
    /// [`Contents::is_atom_at`](crate::model::Contents::is_atom_at), and
    /// [`Contents::block_text`](crate::model::Contents::block_text) — which is what movement,
    /// segmentation and the view use — holds a block's text without its marker, so the only U+FFFC
    /// in it is an atom.
    pub fn text(&self) -> String {
        self.cache.text()
    }

    /// The text of a range, block markers rendered as U+FFFC.
    ///
    /// Read from the blocks the range touches, so it costs the range,
    /// not the document.
    pub fn text_range(&self, range: impl Into<Range>) -> String {
        let mut out = String::new();
        for piece in self.cache.slice(range.into()) {
            match piece {
                Piece::Block(_) => out.push('\u{fffc}'),
                Piece::Text(run) => out.push_str(&run.text),
            }
        }
        out
    }

    /// The text of one block without its marker.
    pub fn block_text(&self, index: usize) -> Option<String> {
        self.cache.block_text(index)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::{Span, SpanCache};
    use crate::model::blocks::BlockType;
    use crate::model::{Annotation, InstanceId, MarkSpec, Payload, Range, Schema};

    #[test]
    fn a_claimant_with_candidates_in_two_blocks_is_claimed_across_them() {
        for _ in 0..8 {
            let mut schema = Schema::builtin();
            schema.add_mark(MarkSpec::flag("ref").atomic()).unwrap();
            let mut d = crate::model::testing::fresh_with_schema(schema);
            let a = d.insert_atom(1, "ref", &Payload::new()).unwrap();
            let b = d.insert_atom(2, "ref", &Payload::new()).unwrap();
            let name = a.stored_name();
            d.record(|d| d.p_mark(Range::new(1, 3), &name, Some(true.into())))
                .unwrap();
            d.split_block(2, BlockType::Paragraph).unwrap();
            assert_eq!(d.cache.counts.borrow().spanning, 0, "read lazily");
            let claims = d.cache.claims();
            assert!(claims.across.is_some(), "a claimant spans two blocks");
            assert_eq!(d.cache.atom_range(&a), Some(Range::new(1, 2)));
            assert_eq!(d.cache.atom_range(&b), Some(Range::new(3, 4)));

            d.insert(4, "x").unwrap();
            assert!(d.cache.claims().across.is_some());
            assert_eq!(d.cache.atom_range(&b), Some(Range::new(3, 4)));
            let fresh = SpanCache::rebuild(d.store.as_ref(), &d.schema).unwrap();
            assert_eq!(d.cache.atom_ranges(), fresh.atom_ranges());
            assert_eq!(d.spans(), d.spans_uncached().unwrap());

            d.delete(2..3).unwrap();
            assert!(d.cache.claims().across.is_none());
            assert_eq!(d.cache.atom_range(&a), Some(Range::new(1, 2)));
            assert_eq!(d.cache.atom_range(&b), Some(Range::new(2, 3)));
            assert_eq!(d.spans(), d.spans_uncached().unwrap());
        }
    }

    #[test]
    fn an_edit_re_reads_the_claim_of_the_block_it_touched_alone() {
        let mut schema = Schema::builtin();
        schema.add_mark(MarkSpec::flag("ref").atomic()).unwrap();
        let mut d = crate::model::testing::fresh_with_schema(schema);
        for k in 0..20 {
            if k > 0 {
                let end = d.len();
                d.split_block(end, BlockType::Paragraph).unwrap();
            }
            let end = d.len();
            d.insert_atom(end, "ref", &Payload::new()).unwrap();
        }
        let _ = d.cache.claims();
        let read = |d: &crate::model::Document| {
            d.cache
                .blocks
                .iter()
                .filter(|block| block.memo.get().is_some())
                .count()
        };
        assert_eq!(read(&d), 20);
        let copy = d.cache.clone();
        assert!(
            d.cache
                .blocks
                .iter()
                .zip(&copy.blocks)
                .all(|(a, b)| std::sync::Arc::ptr_eq(a, b))
        );
        let middle = d.block(10).unwrap().range.start + 1;
        d.insert(middle, "x").unwrap();
        assert_eq!(read(&d), 19, "the edited block alone is unread");
        let fresh = SpanCache::rebuild(d.store.as_ref(), &d.schema).unwrap();
        assert_eq!(d.cache.atom_ranges(), fresh.atom_ranges());
        assert_eq!(read(&d), 20);
    }

    #[test]
    fn typing_a_letter_re_reads_the_runs_of_its_block_alone() {
        let mut schema = Schema::builtin();
        schema.add_mark(MarkSpec::flag("note").annotated()).unwrap();
        schema.add_mark(MarkSpec::flag("omit").annotated()).unwrap();
        let mut d = crate::model::testing::fresh_with_schema(schema);
        for k in 0..20 {
            if k > 0 {
                let end = d.len();
                d.split_block(end, BlockType::Paragraph).unwrap();
            }
            let start = d.len();
            d.insert(start, "alpha beta gamma").unwrap();
            d.annotate(start + 6..start + 10, &Annotation::of_kind("note"))
                .unwrap();
            d.annotate(start + 11..start + 16, &Annotation::of_kind("omit"))
                .unwrap();
        }
        let from = d.block(9).unwrap().range.start + 3;
        let to = d.block(11).unwrap().range.start + 3;
        let across = d.annotate(from..to, &Annotation::of_kind("note")).unwrap();
        let omit: BTreeSet<String> = ["omit".to_owned()].into();
        let _ = (d.annotation_ranges(), d.annotation_ranges_of(&omit));

        super::RUNS_READ.with(|n| n.set(0));
        let middle = d.block(10).unwrap().range.start + 2;
        d.insert(middle, "x").unwrap();
        let ranges = d.annotation_ranges();
        let hidden = d.annotation_ranges_of(&omit);
        let spanning = d.annotation(&across).unwrap().range;
        assert_eq!(
            super::RUNS_READ.with(|n| n.get()),
            d.cache.blocks[10].runs.len()
        );

        let read = hulls_of(&d.spans_uncached().unwrap());
        assert_eq!(ranges, read);
        assert_eq!(spanning, Some(Range::new(from, to + 1)));
        let read_omit: Vec<_> = read
            .into_iter()
            .filter(|(id, _)| id.family() == "omit")
            .collect();
        assert_eq!(hidden, read_omit);
    }

    fn hulls_of(spans: &[Span]) -> Vec<(InstanceId, Range)> {
        let mut hulls: BTreeMap<InstanceId, Range> = BTreeMap::new();
        let mut pos = 0;
        for span in spans {
            if let Span::Text(run) = span {
                for id in run.annotations() {
                    let hull = hulls
                        .entry(id.clone())
                        .or_insert(Range::new(pos, pos + run.len()));
                    hull.end = pos + run.len();
                }
            }
            pos += span.len();
        }
        let mut out: Vec<_> = hulls.into_iter().collect();
        out.sort_by_key(|(id, range)| (range.start, id.clone()));
        out
    }

    #[test]
    fn verify_cache_catches_a_block_id_that_drifted() {
        let mut d = crate::model::testing::fresh();
        d.insert(1, "one").unwrap();
        d.split_block(4, BlockType::Paragraph).unwrap();
        d.insert(5, "two").unwrap();
        d.verify_cache().unwrap();

        let first = d.cache.blocks[0].id.clone();
        std::sync::Arc::make_mut(&mut d.cache.blocks[1]).id = first;
        assert_eq!(d.text(), "\u{fffc}one\u{fffc}two");
        assert_eq!(d.spans(), d.spans_uncached().unwrap());
        assert!(
            d.verify_cache().is_err(),
            "a drifted marker id is out of sync even though the text reads right"
        );
    }
}
