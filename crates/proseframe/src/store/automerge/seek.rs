#[cfg(any(test, feature = "testing"))]
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use automerge::legacy::{self, ElementId as LegacyElement, Key, OpType};
use automerge::transaction::Transactable;
use automerge::{AutoCommit, ChangeHash, ObjId as ExId, Prop, ROOT, ReadDoc, ScalarValue};

static AUTOMERGE_UNCHECKED: AtomicBool = AtomicBool::new(false);

pub(super) fn set_automerge_unchecked(on: bool) {
    AUTOMERGE_UNCHECKED.store(on, Ordering::Relaxed);
}

pub(super) fn through_probe() -> bool {
    cfg!(debug_assertions) && !AUTOMERGE_UNCHECKED.load(Ordering::Relaxed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Where {
    Seq { parent: ExId, after: Option<ExId> },
    Key { parent: ExId, key: String },
}

#[derive(Debug)]
struct Run {
    ctrs: Range<u64>,
    actor: automerge::ActorId,
    kind: RunKind,
}

#[derive(Debug)]
enum RunKind {
    Elements {
        parent: ExId,
        first_after: Option<ExId>,
    },
    Object {
        parent: ExId,
        key: String,
    },
}

impl Run {
    fn place_of(&self, ctr: u64) -> Where {
        match &self.kind {
            RunKind::Elements {
                parent,
                first_after,
            } => Where::Seq {
                parent: parent.clone(),
                after: if ctr == self.ctrs.start {
                    first_after.clone()
                } else {
                    Some(ExId::Id(ctr - 1, self.actor.clone(), 0))
                },
            },
            RunKind::Object { parent, key } => Where::Key {
                parent: parent.clone(),
                key: key.clone(),
            },
        }
    }
}

pub(super) fn exid_of_object(obj: &legacy::ObjectId) -> ExId {
    match obj {
        legacy::ObjectId::Root => ExId::Root,
        legacy::ObjectId::Id(op) => exid_of_op(op),
    }
}

pub(super) fn exid_of_op(legacy::OpId(ctr, actor): &legacy::OpId) -> ExId {
    ExId::Id(*ctr, actor.clone(), 0)
}

pub(super) fn exid_after(at: &LegacyElement) -> Option<ExId> {
    match at {
        LegacyElement::Head => None,
        LegacyElement::Id(op) => Some(exid_of_op(op)),
    }
}

fn runs_of(change: &automerge::ExpandedChange) -> Vec<Run> {
    let actor = &change.actor_id;
    let mut runs: Vec<Run> = Vec::new();
    for (k, op) in change.operations.iter().enumerate() {
        let ctr = change.start_op.get() + k as u64;
        let parent = exid_of_object(&op.obj);
        match (&op.action, &op.key, op.insert) {
            (OpType::MarkBegin(_) | OpType::MarkEnd(_), _, _) => {}
            (_, Key::Seq(after), true) => {
                let after = exid_after(after);
                let follows = after
                    .as_ref()
                    .is_some_and(|a| *a == ExId::Id(ctr.wrapping_sub(1), actor.clone(), 0));
                if let Some(Run {
                    ctrs,
                    kind: RunKind::Elements { parent: p, .. },
                    ..
                }) = runs.last_mut()
                    && ctrs.end == ctr
                    && *p == parent
                    && follows
                {
                    ctrs.end += 1;
                    continue;
                }
                runs.push(Run {
                    ctrs: ctr..ctr + 1,
                    actor: actor.clone(),
                    kind: RunKind::Elements {
                        parent,
                        first_after: after,
                    },
                });
            }
            (OpType::Make(_), Key::Map(key), false) => runs.push(Run {
                ctrs: ctr..ctr + 1,
                actor: actor.clone(),
                kind: RunKind::Object {
                    parent,
                    key: key.to_string(),
                },
            }),
            _ => {}
        }
    }
    runs
}

#[derive(Clone, Default)]
pub(super) struct Made(Arc<Mutex<HashMap<ChangeHash, Arc<[Run]>>>>);

impl fmt::Debug for Made {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self.0.lock().map_or(0, |m| m.len());
        write!(f, "Made({n} changes)")
    }
}

impl Made {
    fn read(&self, doc: &AutoCommit, id: &ExId, keep: bool) -> Option<Where> {
        let ExId::Id(ctr, ..) = id else {
            return None;
        };
        let hash = doc.hash_for_opid(id)?;
        let kept = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&hash)
            .cloned();
        let runs = match kept {
            Some(runs) => runs,
            None => {
                decoded();
                let change = ReadDoc::get_change_by_hash(doc, &hash)?;
                let runs: Arc<[Run]> = runs_of(&change.decode()).into();
                if keep {
                    self.0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(hash, Arc::clone(&runs));
                }
                runs
            }
        };
        let at = runs.partition_point(|r| r.ctrs.end <= *ctr);
        let run = runs.get(at).filter(|r| r.ctrs.contains(ctr))?;
        Some(run.place_of(*ctr))
    }
}

#[derive(Default)]
pub(super) struct Places(Mutex<Option<Walked>>);

struct Walked {
    seq: ExId,
    at: HashMap<ExId, usize>,
}

impl Clone for Places {
    fn clone(&self) -> Places {
        Places::default()
    }
}

impl fmt::Debug for Places {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = self
            .0
            .lock()
            .map_or(0, |w| w.as_ref().map_or(0, |w| w.at.len()));
        write!(f, "Places({n} objects)")
    }
}

impl Places {
    fn find(&self, doc: &AutoCommit, id: &ExId) -> Option<(ExId, usize)> {
        let walked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let walked = walked.as_ref()?;
        let at = *walked.at.get(id)?;
        holds(doc, &walked.seq, at, id).then(|| (walked.seq.clone(), at))
    }

    fn index_of(&self, doc: &AutoCommit, seq: &ExId, id: &ExId) -> Option<usize> {
        let mut walked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let kept = walked
            .as_ref()
            .filter(|w| w.seq == *seq)
            .and_then(|w| w.at.get(id).copied());
        if let Some(at) = kept
            && holds(doc, seq, at, id)
        {
            return Some(at);
        }
        let fresh = walk(doc, seq);
        let at = fresh.at.get(id).copied();
        *walked = Some(fresh);
        at.filter(|&at| holds(doc, seq, at, id))
    }
}

fn holds(doc: &AutoCommit, seq: &ExId, at: usize, id: &ExId) -> bool {
    at < doc.length(seq) && matches!(doc.get(seq, at), Ok(Some((_, here))) if here == *id)
}

fn walk(doc: &AutoCommit, seq: &ExId) -> Walked {
    walked();
    let mut at = HashMap::new();
    let mut index = 0;
    for (value, id) in doc.values(seq) {
        if super::is_mark_op(&value) {
            continue;
        }
        if matches!(value, automerge::Value::Object(_)) {
            at.insert(id, index);
        }
        index += 1;
    }
    Walked {
        seq: seq.clone(),
        at,
    }
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    static SEQUENCE_WALKS: Cell<usize> = const { Cell::new(0) };
    static PROBE_READS: Cell<usize> = const { Cell::new(0) };
    static CHANGES_READ: Cell<usize> = const { Cell::new(0) };
    static MARK_READS: Cell<usize> = const { Cell::new(0) };
    static COPIES: Cell<usize> = const { Cell::new(0) };
}

#[cfg(any(test, feature = "testing"))]
pub(super) fn take_passes() -> [usize; 5] {
    [
        &SEQUENCE_WALKS,
        &PROBE_READS,
        &CHANGES_READ,
        &MARK_READS,
        &COPIES,
    ]
    .map(|counter| counter.replace(0))
}

#[cfg(any(test, feature = "testing"))]
pub(super) fn marks_read() {
    count(&MARK_READS);
}

#[cfg(any(test, feature = "testing"))]
fn count(counter: &'static std::thread::LocalKey<Cell<usize>>) {
    if crate::store::passes_counted() {
        counter.with(|n| n.set(n.get() + 1));
    }
}

#[cfg(not(any(test, feature = "testing")))]
pub(super) fn marks_read() {}

#[cfg(any(test, feature = "testing"))]
pub(super) fn copied() {
    count(&COPIES);
}

#[cfg(not(any(test, feature = "testing")))]
pub(super) fn copied() {}

#[cfg(any(test, feature = "testing"))]
pub(super) fn walked() {
    count(&SEQUENCE_WALKS);
}

#[cfg(not(any(test, feature = "testing")))]
pub(super) fn walked() {}

#[cfg(any(test, feature = "testing"))]
fn probed() {
    count(&PROBE_READS);
}

#[cfg(not(any(test, feature = "testing")))]
fn probed() {}

#[cfg(any(test, feature = "testing"))]
fn decoded() {
    count(&CHANGES_READ);
}

#[cfg(not(any(test, feature = "testing")))]
fn decoded() {}

pub(super) struct Probe {
    doc: AutoCommit,
    heads: Vec<ChangeHash>,
}

const PROBE_KEY: &str = "\u{0}proseframe-probe";

impl Probe {
    fn new(doc: &AutoCommit) -> Probe {
        let mut doc = doc.clone();
        let heads = doc.get_heads();
        let _ = doc.put(ROOT, PROBE_KEY, ScalarValue::Null);
        Probe { doc, heads }
    }

    fn position(&self, seq: &ExId, cursor: &automerge::Cursor) -> Option<usize> {
        probed();
        self.doc
            .get_cursor_position(seq, cursor, Some(&self.heads))
            .ok()
    }

    fn position_at(
        &self,
        seq: &ExId,
        cursor: &automerge::Cursor,
        heads: &[ChangeHash],
    ) -> Option<usize> {
        probed();
        self.doc.get_cursor_position(seq, cursor, Some(heads)).ok()
    }
}

fn after_cursor(id: &ExId) -> Option<automerge::Cursor> {
    let s = id.to_string();
    automerge::Cursor::try_from(s.as_str()).ok()
}

pub(super) struct Seek<'a> {
    doc: &'a AutoCommit,
    made: &'a Made,
    places: &'a Places,
    probe: Option<Probe>,
}

impl<'a> Seek<'a> {
    pub(super) fn new(doc: &'a AutoCommit, made: &'a Made, places: &'a Places) -> Seek<'a> {
        Seek {
            doc,
            made,
            places,
            probe: None,
        }
    }

    fn probe(&mut self) -> &Probe {
        self.probe.get_or_insert_with(|| Probe::new(self.doc))
    }

    fn place_of(&mut self, id: &ExId) -> Option<Where> {
        if let Some(found) = self.made.read(self.doc, id, true) {
            return Some(found);
        }
        if self.doc.hash_for_opid(id).is_some() {
            return None;
        }
        let made = self.made.clone();
        made.read(&self.probe().doc, id, false)
    }

    fn is_element_of(&mut self, seq: &ExId, id: &ExId) -> bool {
        if !through_probe() && self.doc.hash_for_opid(id).is_none() {
            return true;
        }
        matches!(self.place_of(id), Some(Where::Seq { parent, .. }) if parent == *seq)
    }

    pub(super) fn position(
        &mut self,
        seq: &ExId,
        id: &ExId,
        cursor: &automerge::Cursor,
        before: bool,
        len: usize,
    ) -> Option<usize> {
        if !self.is_element_of(seq, id) {
            return None;
        }
        self.read_position(seq, id, cursor, before, len)
    }

    pub(super) fn position_of_unsaved(
        &mut self,
        seq: &ExId,
        id: &ExId,
        cursor: &automerge::Cursor,
        before: bool,
        len: usize,
    ) -> Option<usize> {
        if !matches!(self.place_of(id), Some(Where::Seq { parent, .. }) if parent == *seq) {
            return None;
        }
        self.read_position(seq, id, cursor, before, len)
    }

    fn read_position(
        &mut self,
        seq: &ExId,
        id: &ExId,
        cursor: &automerge::Cursor,
        before: bool,
        len: usize,
    ) -> Option<usize> {
        if !through_probe() {
            return self.doc.get_cursor_position(seq, cursor, None).ok();
        }
        if let Some(at) = self.probe().position(seq, cursor) {
            return Some(at);
        }
        Some(if before {
            self.before_deleted_tail(seq, id)
        } else {
            len
        })
    }

    fn before_deleted_tail(&mut self, seq: &ExId, id: &ExId) -> usize {
        let mut cur = id.clone();
        loop {
            let Some(Where::Seq { after, .. }) = self.place_of(&cur) else {
                return 0;
            };
            let Some(prev) = after else {
                return 0;
            };
            if let Some(at) = self.visible_index(seq, &prev) {
                return at;
            }
            cur = prev;
        }
    }

    fn visible_index(&mut self, seq: &ExId, id: &ExId) -> Option<usize> {
        let cursor = after_cursor(id)?;
        let at = if through_probe() {
            self.probe().position(seq, &cursor)?
        } else {
            self.doc.get_cursor_position(seq, &cursor, None).ok()?
        };
        let doc = match &self.probe {
            Some(probe) => &probe.doc,
            None => self.doc,
        };
        match doc.get(seq, at) {
            Ok(Some((_, here))) if here == *id => Some(at),
            _ => None,
        }
    }

    pub(super) fn position_at(
        &mut self,
        seq: &ExId,
        id: &ExId,
        cursor: &automerge::Cursor,
        heads: &[ChangeHash],
        len_then: usize,
    ) -> Option<usize> {
        if !self.is_element_of(seq, id) {
            return None;
        }
        let read = if through_probe() {
            self.probe().position_at(seq, cursor, heads)
        } else {
            self.doc.get_cursor_position(seq, cursor, Some(heads)).ok()
        };
        if read.is_some() {
            return read;
        }
        self.existed_at(id, heads).then_some(len_then)
    }

    fn existed_at(&self, id: &ExId, heads: &[ChangeHash]) -> bool {
        let Some(made_in) = self.doc.hash_for_opid(id) else {
            return false;
        };
        let mut copy = self.doc.clone();
        !copy
            .get_changes_meta(heads)
            .iter()
            .any(|c| c.hash == made_in)
    }

    pub(super) fn path(&mut self, id: &ExId) -> Option<Vec<(ExId, Prop)>> {
        if !through_probe() {
            return self.doc.parents(id).ok()?.visible_path();
        }
        let mut chain = Vec::new();
        let mut cur = id.clone();
        while cur != ROOT {
            if let Some((seq, at)) = self.places.find(self.doc, &cur) {
                chain.push((seq.clone(), Prop::Seq(at)));
                cur = seq;
                continue;
            }
            let (parent, prop) = match self.place_of(&cur)? {
                Where::Key { parent, key } => {
                    match self.doc.get(&parent, key.as_str()) {
                        Ok(Some((_, winner))) if winner == cur => {}
                        _ => return None,
                    }
                    (parent, Prop::Map(key))
                }
                Where::Seq { parent, .. } => {
                    let at = self.places.index_of(self.doc, &parent, &cur)?;
                    (parent, Prop::Seq(at))
                }
            };
            chain.push((parent.clone(), prop));
            cur = parent;
        }
        chain.reverse();
        Some(chain)
    }
}
