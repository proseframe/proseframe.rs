//! Editing primitives, the undo journal, and selective undo by element
//! identity.
//!
//! # Why not a heads diff
//!
//! The spike derived the inverse of an edit from `diff(heads_after,
//! heads_before)` and restored marks from `marks_at(heads_before)`. Both are
//! whole-document scans against a clock: 30-40 ms each on a 200k-character
//! document, before a single element is touched. They cannot meet the
//! "undo in under 30 ms" budget however cleverly cursors are batched.
//!
//! # The journal
//!
//! Every mutation, whether a user edit or an undo, goes through the
//! primitives in this module (`p_insert_text`, `p_delete`, `p_split_block`,
//! `p_mark`, `p_put`, `p_put_object`, `p_delete_key`). Each primitive
//!
//! 1. captures what its inverse will need, by *element identity* (the op
//!    ids of inserted elements, the content and marks of deleted elements
//!    and the element that followed them, old attribute values);
//! 2. performs the store operation;
//! 3. mirrors the operation into the span cache, so the cache is exact even
//!    in the middle of a multi-step transaction;
//! 4. appends a `Step` to the in-flight journal.
//!
//! The journal of one edit becomes one Undo entry.
//! Undo applies the entry's steps' inverses in reverse order, through the
//! same primitives, so the journal that produces becomes the redo entry.
//! Redo is undo of that entry. No clocks and no history scans are involved:
//! the cost of an undo is proportional to the size of the edit.
//!
//! # Concurrency
//!
//! Undo is *selective*: the inverse is applied as a fresh change on top of
//! whatever the document holds now, so edits merged from other replicas
//! survive. Three rules from the spike (findings 1, 2 and 4) carry over:
//!
//! 1. Deletions check the identity of every element before removing it, so
//!    an element deleted concurrently is skipped rather than taking a
//!    neighbor with it. A cursor resolved to a position cannot tell
//!    "deleted" from "moved", so the op id at the resolved position is
//!    compared.
//! 2. Elements re-inserted by an undo get new op ids; an *alias map* from
//!    the original id to the fresh one keeps older entries (and redo)
//!    pointing at the right elements, including block markers and
//!    side objects.
//! 3. Re-inserted text gets exactly the marks it had, from the capture.
//!
//! Positions of insertions are resolved through the element that followed
//! the deleted run: deleted text returns in front of that element's current
//! position (or its next surviving neighbor). Letters another replica typed
//! inside the run, once merged here, stay where they stood among the deleted
//! elements: the run returns in pieces, each in front of the survivor that
//! follows its deleted elements now. The undo cannot place letters it has
//! not yet merged: a new element never takes a deleted one's place in
//! either store, so such letters land beside the whole restored run.
//!
//! # Grouping
//!
//! A direct port of prosemirror-history's event grouping
//! (`src/history.ts`, `applyTransaction` and `isAdjacentTo`). What the
//! reference calls a *transaction* is here one edit made outside any
//! group, or everything recorded inside the outermost group (a command
//! of several steps, an [`crate::document::Edit`] of several writes).
//! When a transaction has been recorded it **joins the newest undo entry**
//! (the reference's *event*) when
//!
//! - the history is not closed (nothing has been undone or redone since
//!   that entry, and no edit asked for an entry of its own,
//!   [`crate::document::Edit::start_undo_entry`]: the reference's
//!   `prevTime == 0`);
//! - it began no more than the new-group delay after the last transaction
//!   (`newGroupDelay`, 500 ms, on the session's clock,
//!   [`crate::document::Session`]); and
//! - its **first step touches the range the last transaction's last
//!   position-changing step left** (`isAdjacentTo(tr, prevRanges)`, with
//!   `prevRanges` from `rangesFor(tr.mapping.maps)`).
//!
//! Otherwise it starts an entry of its own, which remembers the selection
//! before it. What the change *is* -- typing, a deletion, Enter, a paste, a
//! mark, a command -- does not enter into it.
//!
//! Each primitive leaves a *step map* (`Touched`) beside its journal step:
//! the range it replaced and the range the replacement occupies, in
//! positions. Text inserted, text or markers deleted and a marker inserted
//! map as a `ReplaceStep` does. A mark maps nothing, as an `AddMarkStep`
//! does. A write to a block marker at `m` replaces the textblock's own
//! opening token when it changes the block's type or attributes
//! (`[m, m + 1]`, what `setBlockType` touches), and the wrapper tokens in
//! front of it when it changes what the block is inside -- its container
//! chain, the list item its type stands for (`li(p(..))` there), its
//! cell's attributes (`[m, m]`, what `wrap`, `lift` and a wrapper's
//! `setNodeMarkup` touch, not the block's text). A write to a side object
//! (a table's row order, an annotation's payload) is no step of the
//! reference's at all and maps nothing, and neither is a write to a marker
//! the same transaction inserted (a node arrives with its attributes).
//! Where the flat model needs several primitives for what the reference
//! does in one `ReplaceStep` -- a table is a marker per cell -- consecutive
//! replacements that meet are merged into one map by that step's own rule
//! (`ReplaceStep.merge`).
//!
//! A **field**'s splice (`crate::model::fields`) maps in the field's own
//! positions, tagged with the field: it touches the last transaction's
//! range only when that was left by a splice of the same field, by the
//! same half-position test; it never touches a range the body or another
//! field left, and the body never touches one it left. So typing in a
//! field groups as typing anywhere, and a new entry starts when the caret
//! jumps, or when the edit moves between the field and the body. This
//! departs from the reference, where a field kept as a node's attribute
//! maps nothing and so never groups (`AttrStep`); a footnote's text there
//! groups only because it is flow content.
//!
//! The previous transaction's range is kept in the positions of the
//! document as it left it. The reference maps it through every change that
//! comes after (`mapRanges`); here a transaction only joins an entry whose
//! heads are still the document's heads, so nothing can have come after
//! and the mapping is the identity. A change merged from another replica
//! in between therefore starts a new entry, where the reference would map
//! the range over it and might join.
//!
//! An IME composition is one group, so all of it is one transaction and
//! one entry, whatever time passes inside it: the reference's
//! `prevComposition` rule, that transactions of one composition always
//! group together. The composition's first change groups with what came
//! before it by the ordinary rule, as it does there.
//!
//! The history keeps at most 100 entries, dropping the oldest once there
//! are more than twenty too many (`depth`, `DEPTH_OVERFLOW`). A document
//! whose edits belong to another document's history (a field,
//! [`crate::document::Field`]) keeps none.
//!
//! # Groups
//!
//! Every entry recorded inside one group folds into the first one, so
//! several writes (a paste of many blocks, an input method's composition,
//! a split followed by a block-type change, the writes of one
//! [`crate::Document::edit`]) are one transaction. A group that fails, an
//! edit whose closure fails among them, is rolled back instead, leaving no
//! entry and nothing to redo. [`crate::document::Edit::start_undo_entry`]
//! (`closeHistory`) makes what comes next start an entry of its own.
//!
//! Groups nest, and each level takes a *savepoint*: how far the group's
//! entry had got when the level opened. A cancel at a nested level
//! inverts only the steps recorded since its savepoint and leaves the
//! group open, so a command that fails or refuses inside another
//! command's group cannot quietly discard what that command had already
//! done. Only the outermost cancel takes the whole group back and removes
//! its entry. A cancel that leaves the group's entry with no steps at all
//! removes it too, rather than leaving a phantom entry that undoes to
//! nothing while swallowing a press of Undo.
//!
//! The history (entries, alias map) lives in memory only.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::store::{
    At, Cursor, ElementId, Entry, Map, ObjectId, Patch, PatchAction, PathKey, Scalar, Side, Value,
};

use crate::model::atoms::SENTINEL;
use crate::model::blocks::Block;
use crate::model::cursor::{KeptSelection, LiveAnchors, SelectionBookmark};
use crate::model::document::{Document, Typed};
use crate::model::error::{ModelError, Result};
use crate::model::marks::Expansion;
use crate::model::patches::CacheOp;
use crate::model::range::Range;
use crate::model::ranges::{StandsFor, cursor_ids, is_saved_range_key};
use crate::model::spans::{MarkSets, Piece, TextRun};

const LIVE_SCAN_THRESHOLD: usize = 32;

#[derive(Clone, Debug)]
pub(crate) enum Captured {
    Block {
        marker: Map,
        objects: Vec<(String, ObjectId)>,
    },
    Text {
        text: String,
        marks: Vec<(String, Scalar)>,
    },
}

#[derive(Clone, Debug)]
pub(crate) enum Step {
    InsertText {
        ids: Vec<ElementId>,
    },
    Delete {
        before: Option<ElementId>,
        after: Option<ElementId>,
        content: Vec<Captured>,
        ids: Vec<ElementId>,
    },
    SplitBlock {
        marker: ObjectId,
    },
    Mark {
        name: String,
        old: Vec<(Vec<ElementId>, Option<Scalar>)>,
        whole: bool,
        since: u64,
    },
    Put {
        obj: ObjectId,
        key: String,
        old: Option<Value>,
        old_ids: Option<IdTree>,
        wrote: Option<Entry>,
        tree: Option<Value>,
        unmarked: bool,
        since: u64,
    },
    DeleteKey {
        obj: ObjectId,
        key: String,
        old: Value,
        old_ids: Option<IdTree>,
        since: u64,
    },
    HandOn {
        from: ObjectId,
        to: ObjectId,
        objects: Vec<(String, ObjectId)>,
        wrote: Option<usize>,
    },
    Respell {
        pairs: Vec<(ElementId, ElementId)>,
    },
    Moved {
        pairs: Vec<(ElementId, ElementId)>,
        first: Option<ElementId>,
        kept: Option<ElementId>,
        kept_is_copy: bool,
        end: Option<ElementId>,
        parents: Vec<(ElementId, Option<Value>)>,
        since: u64,
    },
    Replaced {
        gone: Vec<ElementId>,
        written: Vec<ElementId>,
        after: Option<ElementId>,
    },
    ListInsert {
        obj: ObjectId,
        id: ElementId,
    },
    ListDelete {
        obj: ObjectId,
        after: Option<ElementId>,
        before: Option<ElementId>,
        id: ElementId,
        value: Scalar,
    },
    TextInsert {
        text: ObjectId,
        ids: Vec<ElementId>,
    },
    TextDelete {
        text: ObjectId,
        before: Option<ElementId>,
        after: Option<ElementId>,
        deleted: String,
        ids: Vec<ElementId>,
    },
}

fn between(preceded: usize, was: Option<usize>, followed: usize) -> usize {
    match was {
        Some(was) if preceded <= followed => was.clamp(preceded, followed),
        _ => followed,
    }
}

fn block_elements(content: &[Captured], ids: &[ElementId]) -> Vec<ElementId> {
    let mut out = Vec::new();
    let mut at = 0;
    for piece in content {
        match piece {
            Captured::Block { .. } => {
                out.extend(ids.get(at).cloned());
                at += 1;
            }
            Captured::Text { text, .. } => at += text.chars().count(),
        }
    }
    out
}

fn one_by_one(content: &[Captured]) -> Vec<Captured> {
    let mut out = Vec::new();
    for piece in content {
        match piece {
            Captured::Block { .. } => out.push(piece.clone()),
            Captured::Text { text, marks } => out.extend(text.chars().map(|c| Captured::Text {
                text: c.to_string(),
                marks: marks.clone(),
            })),
        }
    }
    out
}

fn push_piece(out: &mut Vec<Captured>, piece: &Captured) {
    if let (
        Some(Captured::Text { text, marks }),
        Captured::Text {
            text: more,
            marks: same,
        },
    ) = (out.last_mut(), piece)
        && marks == same
    {
        text.push_str(more);
        return;
    }
    out.push(piece.clone());
}

fn moved_back_content(
    ids: &[ElementId],
    content: &[Captured],
    plans: &HashMap<usize, MoveBack>,
) -> Option<(Vec<Captured>, Vec<Source>)> {
    let plan_of = |id: &ElementId| plans.values().find(|plan| plan.originals.contains(id));
    if !ids.iter().any(|id| plan_of(id).is_some()) {
        return None;
    }
    let pieces = one_by_one(content);
    if pieces.len() != ids.len() {
        return None;
    }
    let mut out = Vec::new();
    let mut sources = Vec::new();
    for (id, piece) in ids.iter().zip(&pieces) {
        let Some(plan) = plan_of(id) else {
            push_piece(&mut out, piece);
            sources.push(Source::Kept(id.clone()));
            continue;
        };
        let Some(range) = plan.owned.get(id) else {
            continue;
        };
        for (now, piece) in &plan.elements[range.clone()] {
            push_piece(&mut out, piece);
            sources.push(Source::Moved {
                now: now.clone(),
                original: (plan.paired.get(now) == Some(id)).then(|| id.clone()),
            });
        }
    }
    Some((out, sources))
}

type Respelled<'a> = (&'a [(ElementId, ElementId)], &'a [Captured]);

fn respelled_at(steps: &[Step], k: usize) -> Option<Respelled<'_>> {
    let Step::Respell { pairs } = &steps[k] else {
        return None;
    };
    if matches!(steps.get(k + 1), Some(Step::Replaced { .. })) {
        return None;
    }
    let (Some(Step::Delete { content, ids, .. }), Some(Step::InsertText { ids: written })) =
        (steps.get(k.checked_sub(2)?), steps.get(k - 1))
    else {
        return None;
    };
    let same = pairs.len() == ids.len()
        && pairs.len() == written.len()
        && pairs
            .iter()
            .zip(ids.iter().zip(written))
            .all(|((old, new), (id, w))| old == id && new == w);
    same.then_some((pairs.as_slice(), content.as_slice()))
}

type ReplacedStep<'a> = (
    &'a Vec<ElementId>,
    &'a Vec<ElementId>,
    &'a Option<ElementId>,
);

struct HandedOn<'a> {
    writes: &'a [Step],
    was: &'a Map,
    objects: &'a [(String, ObjectId)],
}

struct StandIns<'a> {
    pairs: &'a [(ElementId, ElementId)],
    replaced: Option<ReplacedStep<'a>>,
}

#[derive(Default)]
struct MoveBack {
    first: Option<ElementId>,
    kept: Option<ElementId>,
    kept_is_copy: bool,
    originals: HashSet<ElementId>,
    elements: Vec<(ElementId, Captured)>,
    owned: HashMap<ElementId, std::ops::Range<usize>>,
    paired: HashMap<ElementId, ElementId>,
    parents_now: HashMap<ElementId, Option<Value>>,
    unowned: bool,
}

enum Source {
    Kept(ElementId),
    Moved {
        now: ElementId,
        original: Option<ElementId>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct IdTree {
    id: ObjectId,
    elements: Vec<ElementId>,
    children: Vec<(PathKey, IdTree)>,
}

#[derive(Clone, Debug)]
pub(crate) struct RestoredAxis {
    pub(crate) list: ObjectId,
    pub(crate) element: ElementId,
    pub(crate) value: String,
    pub(crate) attr: &'static str,
    pub(crate) cells: Vec<ObjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Touched {
    pub(crate) old: (usize, usize),
    pub(crate) new: (usize, usize),
    pub(crate) replace: bool,
    pub(crate) outside: bool,
    pub(crate) field: u32,
}

pub(crate) type StepMap = Option<Touched>;

#[derive(Clone, Debug)]
pub(crate) struct Prev {
    range: Option<(usize, usize)>,
    outside: bool,
    field: u32,
    time: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Transaction {
    writes_before: u64,
    time: u64,
    maps: Vec<StepMap>,
    last_time: u64,
}

const DEPTH_OVERFLOW: usize = 20;

#[derive(Clone, Debug)]
pub(crate) struct UndoEntry {
    writes_after: u64,
    selection_before: KeptSelection,
    steps: Vec<Step>,
    merges: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Savepoint {
    steps: usize,
    selection: KeptSelection,
}

#[derive(Clone, Debug)]
pub(crate) struct Group {
    start: usize,
    savepoints: Vec<Savepoint>,
    reopened: bool,
}

#[derive(Clone, Default, Debug)]
pub(crate) struct UndoState {
    undo: Vec<UndoEntry>,
    redo: Vec<UndoEntry>,
    group: Option<Group>,
    prev: Option<Prev>,
    tx: Option<Transaction>,
    pub(crate) merges: u64,
    last_tx: Option<usize>,
    aliases: HashMap<String, String>,
    alias_log: Vec<(String, Option<String>)>,
    pub(crate) restored_axes: Vec<RestoredAxis>,
    restoring: Vec<RestoredAxis>,
    pub(crate) whole_cells: bool,
    prune_aliases_at: usize,
    recent_aliases: Vec<String>,
    replacing: Option<(usize, Vec<ElementId>)>,
    landings: HashMap<String, Option<String>>,
    landing_log: Vec<(String, Option<Option<String>>)>,
    pub(crate) saved_ranges: HashMap<String, StandsFor>,
    pub(crate) anchors: LiveAnchors,
    field_tags: Vec<ObjectId>,
    pub(crate) off: bool,
    unrecorded: bool,
    unrecorded_log: Option<(KeptSelection, Vec<Step>)>,
    pub(crate) written: WrittenSince,
    pub(crate) taking_in: bool,
    pub(crate) writes: u64,
    committed_writes: u64,
    #[cfg(test)]
    fail_inversion: bool,
}

impl UndoState {
    pub(crate) fn wrote_characters_again(&self) -> bool {
        !self.alias_log.is_empty() || !self.landing_log.is_empty()
    }

    fn written_again(&self) -> impl Iterator<Item = &str> {
        self.alias_log
            .iter()
            .map(|(key, _)| key.as_str())
            .chain(self.landing_log.iter().map(|(key, _)| key.as_str()))
    }

    pub(crate) fn keep_new_aliases(&mut self) {
        self.alias_log.clear();
        self.landing_log.clear();
    }

    pub(crate) fn field_tag(&mut self, text: &ObjectId) -> u32 {
        let k = match self.field_tags.iter().position(|t| t == text) {
            Some(k) => k,
            None => {
                self.field_tags.push(text.clone());
                self.field_tags.len() - 1
            }
        };
        u32::try_from(k + 1).unwrap_or(u32::MAX)
    }
}

const ALIAS_PRUNE_MIN: usize = 4096;

const WRITTEN_PRUNE_MIN: usize = 1024;

#[derive(Clone, Default, Debug)]
pub(crate) struct WrittenSince {
    epoch: u64,
    keys: HashMap<(ObjectId, String), u64>,
    inside: HashMap<ObjectId, u64>,
    extents: HashMap<String, u64>,
    arrived_marked: HashMap<String, Vec<(u64, ElementId)>>,
    everything: u64,
    prune_at: usize,
}

impl WrittenSince {
    fn key(&self, obj: &ObjectId, key: &str, since: u64) -> bool {
        self.everything > since
            || self
                .keys
                .get(&(obj.clone(), key.to_owned()))
                .is_some_and(|&at| at > since)
    }

    fn inside(&self, obj: &ObjectId, since: u64) -> bool {
        self.everything > since || self.inside.get(obj).is_some_and(|&at| at > since)
    }

    fn extent(&self, name: &str, since: u64) -> bool {
        self.everything > since || self.extents.get(name).is_some_and(|&at| at > since)
    }

    fn arrived_marked_since<'a>(
        &'a self,
        name: &str,
        since: u64,
    ) -> impl Iterator<Item = &'a ElementId> + 'a {
        self.arrived_marked
            .get(name)
            .into_iter()
            .flatten()
            .filter(move |(at, _)| *at > since)
            .map(|(_, id)| id)
    }

    fn held(&self) -> usize {
        self.keys.len()
            + self.inside.len()
            + self.extents.len()
            + self.arrived_marked.values().map(Vec::len).sum::<usize>()
    }

    fn carry_to_copy(&mut self, original: &str, copy: &str) {
        let original = ObjectId::from(original);
        let Some(&at) = self.inside.get(&original) else {
            return;
        };
        let copy = ObjectId::from(copy);
        let slot = self.inside.entry(copy.clone()).or_default();
        *slot = (*slot).max(at);
        let keys: Vec<(String, u64)> = self
            .keys
            .iter()
            .filter(|((obj, _), _)| *obj == original)
            .map(|((_, key), &at)| (key.clone(), at))
            .collect();
        for (key, at) in keys {
            let slot = self.keys.entry((copy.clone(), key)).or_default();
            *slot = (*slot).max(at);
        }
    }
}

impl Step {
    fn named_ids(&self, out: &mut HashSet<String>) {
        let mut name = |id: &str| {
            out.insert(id.to_owned());
        };
        match self {
            Step::InsertText { ids } => ids.iter().for_each(|id| name(id.as_str())),
            Step::Delete {
                before,
                after,
                content,
                ids,
            } => {
                before.iter().chain(after).for_each(|id| name(id.as_str()));
                ids.iter().for_each(|id| name(id.as_str()));
                for piece in content {
                    if let Captured::Block { objects, .. } = piece {
                        objects.iter().for_each(|(_, id)| name(id.as_str()));
                    }
                }
            }
            Step::SplitBlock { marker } => name(marker.as_str()),
            Step::Mark { old, .. } => {
                for (ids, _) in old {
                    ids.iter().for_each(|id| name(id.as_str()));
                }
            }
            Step::Put {
                obj,
                key,
                old,
                wrote,
                ..
            } => {
                name(obj.as_str());
                if is_saved_range_key(key) {
                    let old = match old {
                        Some(Value::Scalar(Scalar::Str(s))) => Some(s),
                        _ => None,
                    };
                    let wrote = match wrote {
                        Some(Entry::Scalar(Scalar::Str(s))) => Some(s),
                        _ => None,
                    };
                    for value in old.into_iter().chain(wrote) {
                        cursor_ids(value).for_each(|id| name(&id));
                    }
                }
            }
            Step::DeleteKey { obj, key, old, .. } => {
                name(obj.as_str());
                if let (true, Value::Scalar(Scalar::Str(s))) = (is_saved_range_key(key), old) {
                    cursor_ids(s).for_each(|id| name(&id));
                }
            }
            Step::HandOn {
                from, to, objects, ..
            } => {
                name(from.as_str());
                name(to.as_str());
                objects.iter().for_each(|(_, id)| name(id.as_str()));
            }
            Step::Respell { pairs } => {
                for (old, new) in pairs {
                    name(old.as_str());
                    name(new.as_str());
                }
            }
            Step::Moved {
                pairs,
                first,
                kept,
                end,
                parents,
                ..
            } => {
                for (old, new) in pairs {
                    name(old.as_str());
                    name(new.as_str());
                }
                first
                    .iter()
                    .chain(kept)
                    .chain(end)
                    .for_each(|id| name(id.as_str()));
                parents.iter().for_each(|(id, _)| name(id.as_str()));
            }
            Step::Replaced {
                gone,
                written,
                after,
            } => gone
                .iter()
                .chain(written)
                .chain(after)
                .for_each(|id| name(id.as_str())),
            Step::ListInsert { obj, id } => {
                name(obj.as_str());
                name(id.as_str());
            }
            Step::ListDelete {
                obj,
                after,
                before,
                id,
                ..
            } => {
                name(obj.as_str());
                name(id.as_str());
                after.iter().chain(before).for_each(|id| name(id.as_str()));
            }
            Step::TextInsert { text, ids } => {
                name(text.as_str());
                ids.iter().for_each(|id| name(id.as_str()));
            }
            Step::TextDelete {
                text,
                before,
                after,
                ids,
                ..
            } => {
                name(text.as_str());
                before
                    .iter()
                    .chain(after)
                    .chain(ids)
                    .for_each(|id| name(id.as_str()));
            }
        }
    }
}

fn bookmark_ids(bookmark: Option<&SelectionBookmark>, out: &mut HashSet<String>) {
    match bookmark {
        Some(SelectionBookmark::Text { anchor, head }) => {
            out.insert(anchor.to_string());
            out.insert(head.to_string());
        }
        Some(SelectionBookmark::Node { pos, .. } | SelectionBookmark::Gap { pos, .. }) => {
            out.insert(pos.to_string());
        }
        Some(SelectionBookmark::Cells { .. } | SelectionBookmark::All) | None => {}
    }
}

fn is_adjacent_to(first: Option<StepMap>, prev: &Prev) -> bool {
    let (Some(Some(touched)), Some(range)) = (first, prev.range) else {
        return false;
    };
    if touched.field != prev.field {
        return false;
    }
    let half = |(from, to): (usize, usize), outside: bool| {
        let shift = usize::from(outside);
        (2 * from + shift, 2 * to + shift)
    };
    let (start, end) = half(touched.old, touched.outside);
    let (from, to) = half(range, prev.outside);
    start <= to && end >= from
}

fn merge_replacements(a: Touched, b: Touched) -> Option<Touched> {
    if !(a.replace && b.replace) || a.outside != b.outside || a.field != b.field {
        return None;
    }
    if b.old.0 == a.new.1 {
        return Some(Touched {
            old: (a.old.0, a.old.1 + (b.old.1 - b.old.0)),
            new: (a.new.0, b.new.1),
            replace: true,
            outside: a.outside,
            field: a.field,
        });
    }
    if b.old.1 == a.new.0 {
        return Some(Touched {
            old: (b.old.0, a.old.1),
            new: (b.new.0, a.new.1 + b.new.1 - b.old.1),
            replace: true,
            outside: a.outside,
            field: a.field,
        });
    }
    None
}

fn cut_off_events(stack: &mut Vec<UndoEntry>, depth: usize) {
    let overflow = stack.len().saturating_sub(depth);
    if overflow > DEPTH_OVERFLOW {
        stack.drain(..overflow);
    }
}

impl Document {
    pub(crate) fn keep_new_aliases(&mut self) {
        self.move_anchors_on(self.undo.written_again());
        self.undo.keep_new_aliases();
    }

    pub(crate) fn record<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.give_waiting_text_its_block()?;
        let writes_before = self.undo.writes;
        let selection_before = self.selection.clone();
        if self.undo.tx.is_none() {
            self.new_markers.clear();
        }
        self.journal.clear();
        self.step_maps.clear();
        self.begin_edit();
        let out = edit(self);
        if self.undo.group.is_none() {
            self.undo.replacing = None;
        }
        let out = match out.and_then(|v| self.keep_saved_ranges_current().map(|()| v)) {
            Ok(v) => v,
            Err(e) => {
                self.abandon_transaction();
                return Err(e);
            }
        };
        let writes_after = self.commit_writes();
        self.commit_edit();
        let steps = std::mem::take(&mut self.journal);
        let maps = std::mem::take(&mut self.step_maps);
        if self.undo.unrecorded {
            if writes_after != writes_before {
                if let Some((_, log)) = &mut self.undo.unrecorded_log {
                    log.extend(steps.iter().cloned());
                }
                self.undo.prev = None;
                self.undo.last_tx = None;
                self.undo.merges += 1;
                self.note_unrecorded_writes(&steps);
            }
            return Ok(out);
        }
        if writes_after != writes_before && !steps.is_empty() {
            self.undo.undo.push(UndoEntry {
                writes_after,
                selection_before,
                steps,
                merges: self.undo.merges,
            });
            self.undo.redo.clear();
            self.note_transaction(writes_before, &maps);
            self.fold_into_group();
            if self.undo.group.is_none() {
                self.settle_transaction(None);
            }
        }
        Ok(out)
    }

    fn note_transaction(&mut self, writes_before: u64, maps: &[StepMap]) {
        let now = self.now_ms;
        let tx = self.undo.tx.get_or_insert_with(|| Transaction {
            writes_before,
            time: now,
            maps: Vec::new(),
            last_time: now,
        });
        tx.last_time = now;
        for map in maps {
            if let (Some(Some(last)), Some(next)) = (tx.maps.last_mut(), map)
                && let Some(merged) = merge_replacements(*last, *next)
            {
                *last = merged;
                continue;
            }
            tx.maps.push(*map);
        }
    }

    fn settle_transaction(&mut self, reopened: Option<usize>) {
        let Some(tx) = self.undo.tx.take() else {
            return;
        };
        let n = self.undo.undo.len();
        if n == 0 {
            return;
        }
        let join = reopened.is_none()
            && n >= 2
            && self.undo.undo[n - 2].writes_after == tx.writes_before
            && self.undo.prev.as_ref().is_some_and(|prev| {
                tx.time.saturating_sub(prev.time) <= self.group_window_ms
                    && is_adjacent_to(tx.maps.first().copied(), prev)
            });
        self.undo.last_tx = Some(if join {
            let last = self.undo.undo.pop().expect("n >= 2");
            let event = self.undo.undo.last_mut().expect("n >= 2");
            let from = event.steps.len();
            event.writes_after = last.writes_after;
            event.steps.extend(last.steps);
            from
        } else {
            reopened.unwrap_or(0)
        });
        let last = tx.maps.iter().rev().flatten().next();
        self.undo.prev = Some(Prev {
            range: last.map(|t| t.new),
            outside: last.is_some_and(|t| t.outside),
            field: last.map_or(0, |t| t.field),
            time: tx.last_time,
        });
        cut_off_events(&mut self.undo.undo, self.history_depth);
        if self.undo.off {
            self.forget_history();
        }
    }

    fn forget_history(&mut self) {
        let n = self.undo.undo.len();
        if n > 1 {
            self.undo.undo.drain(..n - 1);
        }
        self.undo.redo.clear();
        self.undo.prev = None;
    }

    pub_for_internals_item! {
        /// Turn the undo history off (`false`) or back on. Off, the document
        /// records no undo entry: [`Self::undo_depth`] is 0, [`Self::undo`]
        /// and [`Self::redo`] find nothing, and what is recorded is forgotten
        /// once its transaction settles. Groups still roll a failed edit back
        /// ([`Self::cancel_undo_group`]), and an input rule can still be taken
        /// back by the next command ([`Self::invert_last_transaction`]).
        ///
        /// For a document whose edits belong to another document's history: a
        /// bound field's editor (`crate::engine::Editor::bind`), whose edits
        /// land in the outer document's history, which undoes them. Not the
        /// same as [`Self::set_history_depth`]`(0)`, which, as
        /// prosemirror-history's `depth`, still keeps twenty entries past it.
        /// Turning it off forgets the history there was.
        fn set_history_enabled(&mut self, on: bool) {
            let was_off = self.undo.off;
            self.undo.off = !on;
            if !on && self.undo.group.is_none() {
                self.forget_history();
                self.undo.last_tx = None;
            }
            if on && was_off && self.undo.group.is_none() {
                self.undo.undo.clear();
                self.undo.redo.clear();
                self.undo.prev = None;
                self.undo.last_tx = None;
            }
        }
    }

    /// Whether the undo history is on (`Self::set_history_enabled`).
    pub fn history_enabled(&self) -> bool {
        !self.undo.off
    }

    fn fold_into_group(&mut self) {
        let Some(group) = &self.undo.group else {
            return;
        };
        if self.undo.undo.len() <= group.start + 1 {
            return;
        }
        let last = self.undo.undo.pop().expect("checked above");
        let first = self.undo.undo.last_mut().expect("checked above");
        first.writes_after = last.writes_after;
        first.steps.extend(last.steps);
    }

    pub_for_internals_item! {
        /// Run `edit` as a change the undo history does not record, keeping
        /// the history: text the application changes for a reason of its own
        /// (a presentation it derives from the text, say), which the reader
        /// never did and must not undo. The reader's undo and redo apply over
        /// it by element identity, as over a change merged from another
        /// replica, and the redo stack is kept. The next edit starts an undo
        /// entry of its own.
        ///
        /// Inside an undo group the edit is the group's, recorded with it.
        ///
        /// # Errors
        ///
        /// `edit`'s error.
        fn unrecorded<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
            if self.undo.group.is_some() {
                return edit(self);
            }
            let was = std::mem::replace(&mut self.undo.unrecorded, true);
            let out = edit(self);
            self.undo.unrecorded = was;
            out
        }
    }

    pub(crate) fn begin_unrecorded(&mut self, beside_group: bool) -> Option<bool> {
        if !beside_group && self.undo.group.is_some() {
            return None;
        }
        Some(std::mem::replace(&mut self.undo.unrecorded, true))
    }

    pub(crate) fn begin_unrecorded_log(&mut self) {
        self.undo.unrecorded_log = Some((self.selection.clone(), Vec::new()));
    }

    pub(crate) fn end_unrecorded_log(&mut self) {
        self.undo.unrecorded_log = None;
    }

    pub(crate) fn roll_back_unrecorded_log(&mut self, error: ModelError) -> ModelError {
        let Some((selection_before, steps)) = self.undo.unrecorded_log.take() else {
            return error;
        };
        if steps.is_empty() {
            return error;
        }
        let entry = UndoEntry {
            writes_after: self.undo.writes,
            selection_before,
            steps,
            merges: self.undo.merges,
        };
        match self.invert_entry(&entry) {
            Ok(_) => error,
            Err(rollback) => rollback,
        }
    }

    pub(crate) fn end_unrecorded(&mut self, was: Option<bool>) {
        if let Some(was) = was {
            self.undo.unrecorded = was;
        }
    }

    pub_for_internals_item! {
        /// Replace the characters of `range` with those of `s`, one for one (a
        /// case change, a spelling). Each new character keeps every mark of
        /// the one it replaces, formatting and annotations alike, so a bold
        /// word stays bold and a comment over it, or one that starts or ends
        /// inside it, keeps its extent. Each new character also stands for the
        /// one it replaces wherever the undo history names that one, so an
        /// edit undone or redone beside it lands beside it, as beside a
        /// character an undo put back. One change, recorded as
        /// [`Self::replace`] is.
        ///
        /// Undo and redo write back the characters still there with the marks
        /// they hold then, so formatting or annotations another replica
        /// changed on them since stay as that replica left them.
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidRange`] for a range [`Self::replace`] refuses,
        /// one holding a block marker, or `s` not as long as `range`; else as
        /// [`Self::replace`].
        fn respell(&mut self, range: impl Into<Range>, s: &str) -> Result<()> {
            let range = range.into();
            self.check_range(&range)?;
            if s.chars().count() != range.len() || (range.start..range.end).any(|p| self.is_block(p)) {
                return Err(ModelError::InvalidRange(range));
            }
            if range.is_empty() {
                return Ok(());
            }
            self.check_text_allowed(range.start.saturating_sub(1))?;
            self.check_text_edit(range, s)?;
            self.record(|d| d.respell_in_place(range.start, s))
        }
    }

    fn respell_in_place(&mut self, start: usize, text: &str) -> Result<()> {
        self.ensure_mirrored();
        let n = text.chars().count();
        let marks: Vec<Vec<(String, Scalar)>> =
            (start..start + n).map(|pos| self.marks_now(pos)).collect();
        let old = self.element_ids(start..start + n);
        self.p_delete(start, n)?;
        self.p_insert_text(start, text)?;
        if let Some(Step::InsertText { ids }) = self.journal.last() {
            let pairs = old.into_iter().zip(ids.clone()).collect();
            self.stand_in(pairs);
        }
        self.settle_cache();
        let (steps, maps) = (self.journal.len(), self.step_maps.len());
        let mut from = 0;
        for to in 1..=n {
            if to == n || marks[to] != marks[from] {
                self.restore_marks(Range::new(start + from, start + to), &marks[from])?;
                from = to;
            }
        }
        self.journal.truncate(steps);
        self.step_maps.truncate(maps);
        Ok(())
    }

    pub(crate) fn stand_in(&mut self, pairs: Vec<(ElementId, ElementId)>) {
        for (old, fresh) in &pairs {
            self.alias(old.as_str(), fresh.as_str());
        }
        self.journal.push(Step::Respell { pairs });
    }

    pub(crate) fn text_elements(&mut self, range: Range) -> Vec<ElementId> {
        if range.is_empty() {
            return Vec::new();
        }
        self.ensure_mirrored();
        let ids = self.element_ids(range.start..range.end);
        let mut out = Vec::new();
        let mut k = 0;
        for piece in self.cache.slice(range) {
            let Piece::Text(run) = piece else {
                k += 1;
                continue;
            };
            let n = run.len();
            if run.atom().is_none() && run.token().is_none() {
                out.extend(ids[k..k + n].iter().cloned());
            }
            k += n;
        }
        out
    }

    pub(crate) fn expect_replacement(&mut self, pos: usize, gone: Vec<ElementId>) {
        self.undo.replacing = (!gone.is_empty()).then_some((pos, gone));
    }

    fn replaced(&mut self, gone: Vec<ElementId>, written: &[ElementId], pos: usize) {
        let (Some(first), Some(fresh)) = (gone.first(), written.first()) else {
            return;
        };
        self.stand_in(vec![(first.clone(), fresh.clone())]);
        let after = self.element_at(pos + written.len());
        let (gone, written) = (gone[1..].to_vec(), written[1..].to_vec());
        self.land(&gone, after.as_ref());
        self.journal.push(Step::Replaced {
            gone,
            written,
            after,
        });
    }

    fn land(&mut self, gone: &[ElementId], after: Option<&ElementId>) {
        let Some(first) = gone.first() else {
            return;
        };
        let target = match after {
            Some(after) => self.position(&Cursor::after(after)).ok(),
            None => Some(self.store.len()),
        };
        if self.store.position(&Cursor::after(first)).ok() == target {
            return;
        }
        let after = after.map(|id| id.as_str().to_owned());
        for id in gone {
            let key = id.as_str().to_owned();
            let before = self.undo.landings.insert(key.clone(), after.clone());
            self.undo.landing_log.push((key.clone(), before));
            self.undo.recent_aliases.push(key);
        }
    }

    pub(crate) fn landing(&self, cursor: &Cursor) -> Option<Cursor> {
        let Cursor::At(id, Side::After) = cursor else {
            return None;
        };
        Some(match self.undo.landings.get(id.as_str())? {
            Some(after) => Cursor::after(&ElementId::from(after.clone())),
            None => Cursor::End,
        })
    }

    pub(crate) fn landed(&self, cursor: Cursor) -> Cursor {
        let mut cursor = cursor;
        for _ in 0..=self.undo.landings.len() {
            match self.landing(&cursor) {
                Some(next) => cursor = self.cursor_now(&next),
                None => break,
            }
        }
        cursor
    }

    pub(crate) fn landings_len(&self) -> usize {
        self.undo.landings.len()
    }

    pub_for_internals_item! {
        /// `closeHistory`: whatever is recorded next starts an undo entry of
        /// its own, however soon and wherever it comes.
        fn close_history(&mut self) {
            self.undo.prev = None;
        }
    }

    pub_for_internals_item! {
        /// Apply the inverse of the **most recent transaction** as a new
        /// change, recorded as a transaction of its own and grouped by the
        /// usual rule. Answers whether there was one to invert.
        ///
        /// This is what prosemirror-inputrules' `undoInputRule` does with the
        /// rule's transform (`tr.step(steps[j].invert(docs[j]))`, newest
        /// first): the rule's change is taken back by a change, not by
        /// popping the history, so it stays undoable with the typing it
        /// joined. Refuses when anything has changed the document since that
        /// transaction, when it was undone or redone, and inside a group that
        /// has already recorded something.
        ///
        /// # Errors
        ///
        /// The store's error.
        fn invert_last_transaction(&mut self) -> Result<bool> {
            let Some(from) = self.undo.last_tx else {
                return Ok(false);
            };
            if self
                .undo
                .group
                .as_ref()
                .is_some_and(|g| self.undo.undo.len() > g.start)
            {
                return Ok(false);
            }
            let Some(entry) = self.undo.undo.last() else {
                return Ok(false);
            };
            if entry.writes_after != self.undo.writes || from >= entry.steps.len() {
                return Ok(false);
            }
            let tail = entry.steps[from..].to_vec();
            self.record(|d| d.invert_steps(&tail))?;
            Ok(true)
        }
    }

    pub(crate) fn abandon_transaction(&mut self) {
        let wrote = !self.journal.is_empty();
        for (key, before) in std::mem::take(&mut self.undo.alias_log).into_iter().rev() {
            match before {
                Some(fresh) => self.undo.aliases.insert(key, fresh),
                None => self.undo.aliases.remove(&key),
            };
        }
        for (key, before) in std::mem::take(&mut self.undo.landing_log).into_iter().rev() {
            match before {
                Some(after) => self.undo.landings.insert(key, after),
                None => self.undo.landings.remove(&key),
            };
        }
        let mut put_back = Vec::new();
        for replaced in self.store.abandon() {
            let (old, new) = replaced.as_strs();
            self.undo.aliases.insert(old.to_owned(), new.to_owned());
            self.undo.recent_aliases.push(old.to_owned());
            put_back.push(old.to_owned());
        }
        self.undo.writes = self.undo.committed_writes;
        self.repaired = None;
        self.journal.clear();
        self.step_maps.clear();
        self.undo.restoring.clear();
        self.snapshot = None;
        self.queued.clear();
        self.inserted = false;
        self.discard_pending();
        if let Some(log) = &mut self.splices {
            log.edits.truncate(log.mark);
        }
        if wrote {
            self.reread_after_abandon();
        }
        self.move_anchors_on(put_back.iter().map(String::as_str));
    }

    /// True when there is something to undo.
    pub fn can_undo(&self) -> bool {
        self.undo_depth() > 0
    }

    /// True when there is something to redo.
    pub fn can_redo(&self) -> bool {
        !self.undo.redo.is_empty()
    }

    /// Number of undoable entries: prosemirror-history's `undoDepth`, the
    /// count of events however many changes each grouped. Always 0 with
    /// the history off (`Self::set_history_enabled`).
    pub fn undo_depth(&self) -> usize {
        if self.undo.off {
            return 0;
        }
        self.undo.undo.len()
    }

    /// Number of redoable entries (`redoDepth`).
    pub fn redo_depth(&self) -> usize {
        self.undo.redo.len()
    }

    pub_for_internals_item! {
        /// Undo the most recent local edit. Returns `false` if there was nothing
        /// to undo. An error while an undo group is open.
        ///
        /// # Errors
        ///
        /// [`ModelError::Invariant`] while an undo group is open, and the store's error.
        fn undo(&mut self) -> Result<bool> {
            self.check_no_group("undo")?;
            if self.undo.off {
                return Ok(false);
            }
            self.undo.recent_aliases.clear();
            self.undo.replacing = None;
            let Some(entry) = self.undo.undo.pop() else {
                return Ok(false);
            };
            let inverse = match self.invert_entry(&entry) {
                Ok(inverse) => inverse,
                Err(e) => {
                    self.undo.undo.push(entry);
                    return Err(e);
                }
            };
            self.undo.redo.push(inverse);
            cut_off_events(&mut self.undo.redo, self.history_depth);
            self.after_history_move();
            Ok(true)
        }
    }

    pub_for_internals_item! {
        /// Redo the most recently undone edit. Returns `false` if there was
        /// nothing to redo. An error while an undo group is open.
        ///
        /// # Errors
        ///
        /// [`ModelError::Invariant`] while an undo group is open, and the store's error.
        fn redo(&mut self) -> Result<bool> {
            self.check_no_group("redo")?;
            if self.undo.off {
                return Ok(false);
            }
            self.undo.recent_aliases.clear();
            self.undo.replacing = None;
            let Some(entry) = self.undo.redo.pop() else {
                return Ok(false);
            };
            let inverse = match self.invert_entry(&entry) {
                Ok(inverse) => inverse,
                Err(e) => {
                    self.undo.redo.push(entry);
                    return Err(e);
                }
            };
            self.undo.undo.push(inverse);
            cut_off_events(&mut self.undo.undo, self.history_depth);
            self.after_history_move();
            Ok(true)
        }
    }

    fn after_history_move(&mut self) {
        self.undo.prev = None;
        self.undo.tx = None;
        self.undo.last_tx = None;
        self.separate_restored_copies();
        self.maybe_prune_aliases();
    }

    fn check_no_group(&self, what: &str) -> Result<()> {
        if self.undo.group.is_some() {
            return Err(crate::model::error::ModelError::Invariant(format!(
                "{what} called while an undo group is open"
            )));
        }
        Ok(())
    }

    pub_for_internals_item! {
        /// Open an undo group: every entry recorded until the matching
        /// [`Self::end_undo_group`] folds into one. Groups nest; only the
        /// outermost `end` closes the group.
        ///
        /// Each level takes a *savepoint* — how far the group's entry had got
        /// — so that a [`Self::cancel_undo_group`] at that level rolls back
        /// only what happened inside it.
        fn begin_undo_group(&mut self) {
            let start = match &self.undo.group {
                Some(g) => g.start,
                None => self.undo.undo.len(),
            };
            let savepoint = Savepoint {
                steps: self
                    .undo
                    .undo
                    .get(start)
                    .map_or(0, |entry| entry.steps.len()),
                selection: self.selection.clone(),
            };
            match &mut self.undo.group {
                Some(g) => g.savepoints.push(savepoint),
                None => {
                    self.undo.group = Some(Group {
                        start,
                        savepoints: vec![savepoint],
                        reopened: false,
                    })
                }
            }
        }
    }

    pub_for_internals_item! {
        /// Re-open the group that produced the **newest** undo entry, so
        /// that what is recorded before the matching [`Self::end_undo_group`]
        /// folds into that entry instead of becoming one of its own.
        /// Answers whether there was an entry to join.
        ///
        /// [`Self::begin_undo_group`] always starts a *new* entry. This is
        /// for the case where an edit turns out to belong with the one just
        /// recorded and the caller only learns so afterwards — a platform
        /// that phrases one composition as a session which closes and a
        /// commit which follows it, where the two are one thing the user
        /// did and must be one press of Undo.
        ///
        /// [`Self::cancel_undo_group`] at this level takes back only what was
        /// recorded after the re-open, and leaves the entry it joined as it
        /// was.
        ///
        /// Refuses while a group is open (there is nothing to re-open) and
        /// when there is no entry at all. A caller that means "join *that*
        /// entry" rather than "join whatever is newest" must check
        /// [`Self::undo_depth`] itself: this method cannot tell which edit
        /// the top of the stack came from.
        fn reopen_undo_group(&mut self) -> bool {
            if self.undo.group.is_some() || self.undo.undo.is_empty() {
                return false;
            }
            let start = self.undo.undo.len() - 1;
            let savepoint = Savepoint {
                steps: self.undo.undo[start].steps.len(),
                selection: self.selection.clone(),
            };
            self.undo.group = Some(Group {
                start,
                savepoints: vec![savepoint],
                reopened: true,
            });
            true
        }
    }

    pub_for_internals_item! {
        /// Close the innermost `begin_undo_group`. Returns `true` when this
        /// closed the outermost group and the group recorded an entry.
        ///
        /// Closing the outermost group ends its transaction, which is then
        /// grouped as one (see the module docs): it may join the entry before
        /// it, in which case [`Self::undo_depth`] does not grow.
        ///
        /// A group whose entry a nested [`Self::cancel_undo_group`] emptied
        /// leaves no entry at all: an entry with no steps would undo to
        /// nothing while still swallowing one press of Undo.
        fn end_undo_group(&mut self) -> bool {
            let Some(g) = &mut self.undo.group else {
                return false;
            };
            let savepoint = g.savepoints.pop();
            if !g.savepoints.is_empty() {
                return false;
            }
            let start = g.start;
            let reopened = g.reopened.then(|| savepoint.map_or(0, |s| s.steps));
            self.undo.group = None;
            self.undo.replacing = None;
            self.drop_empty_group_entry(start);
            let recorded = self.undo.undo.len() > start;
            if recorded {
                self.settle_transaction(reopened);
            } else {
                self.undo.tx = None;
            }
            recorded
        }
    }

    fn drop_empty_group_entry(&mut self, start: usize) {
        if self.undo.undo.len() > start && self.undo.undo[start].steps.is_empty() {
            self.undo.undo.truncate(start);
            self.undo.tx = None;
        }
    }

    pub_for_internals_item! {
        /// Close the innermost `begin_undo_group` and roll back everything
        /// recorded **inside it**, as one fresh change with no undo entry and
        /// nothing to redo. Returns `true` when there was something to roll
        /// back.
        ///
        /// The outermost cancel takes the whole group back and leaves no
        /// entry, restoring the selection recorded before it — which is what
        /// a failed multi-step command wants. A cancel at a deeper level
        /// takes back only the steps since that level began, restores the
        /// selection as it stood then, and leaves the group open with
        /// everything the levels below it did intact: a nested command that
        /// fails or refuses must not quietly discard its caller's earlier
        /// edits. The outermost level of a group [`Self::reopen_undo_group`]
        /// opened is canceled the same way: what was recorded since the
        /// re-open goes, and the entry it continued stays as it was.
        ///
        /// The level closes even when the rollback fails (the store refused
        /// a write of it), so no failure leaves a group open behind it. The
        /// rollback then changed nothing, and what the level recorded stays
        /// as a closed group would leave it: at the outermost level as an
        /// undo entry of its own, which Undo takes back once the store
        /// writes again; deeper, as part of the group's entry. The error is
        /// returned.
        ///
        /// # Errors
        ///
        /// The store's error when the rollback fails; the group is closed either way.
        #[cfg_attr(
            feature = "internals",
            expect(
                clippy::missing_panics_doc,
                reason = "the expects state invariants of the undo stack; no argument reaches them"
            )
        )]
        fn cancel_undo_group(&mut self) -> Result<bool> {
            let Some(g) = self.undo.group.as_mut() else {
                return Ok(false);
            };
            self.undo.recent_aliases.clear();
            self.undo.replacing = None;
            let savepoint = g.savepoints.pop();
            let start = g.start;
            let outermost = g.savepoints.is_empty();
            let reopened = g.reopened;
            if outermost {
                self.undo.group = None;
                self.undo.tx = None;
                self.undo.last_tx = None;
            }
            if self.undo.undo.len() <= start {
                return Ok(false);
            }
            if outermost && !reopened {
                let entry = self.undo.undo.pop().expect("checked above");
                if let Err(e) = self.invert_entry(&entry) {
                    self.undo.undo.push(entry);
                    self.close_history();
                    return Err(e);
                }
                self.maybe_prune_aliases();
                return Ok(true);
            }
            let Some(savepoint) = savepoint else {
                return Ok(false);
            };
            let entry = self.undo.undo.last_mut().expect("checked above");
            if entry.steps.len() <= savepoint.steps {
                return Ok(false);
            }
            let tail = entry.steps.split_off(savepoint.steps);
            let partial = UndoEntry {
                writes_after: entry.writes_after,
                selection_before: savepoint.selection.clone(),
                steps: tail,
                merges: entry.merges,
            };
            if let Err(e) = self.invert_entry(&partial) {
                let entry = self.undo.undo.last_mut().expect("checked above");
                entry.steps.extend(partial.steps);
                if outermost {
                    self.close_history();
                }
                return Err(e);
            }
            if self.undo.undo[start].steps.is_empty() {
                self.drop_empty_group_entry(start);
                return Ok(true);
            }
            let writes = self.undo.writes;
            let entry = self.undo.undo.last_mut().expect("checked above");
            entry.writes_after = writes;
            Ok(true)
        }
    }

    pub_for_internals_item! {
        /// Run `edit` as one undo group: everything it records folds into
        /// one entry ([`Self::begin_undo_group`]), and when it fails, what it
        /// did is rolled back ([`Self::cancel_undo_group`]) and its error
        /// returned. Groups nest, so a failure inside takes back only what
        /// `edit` did.
        ///
        /// When the rollback fails too, what `edit` did stays, closed as
        /// [`Self::cancel_undo_group`] closes it, and the rollback's error is
        /// returned in place of `edit`'s: the document has changed, and the
        /// caller should not take the edit's refusal as saying it did not.
        ///
        /// A level `edit` opens and leaves open closes with the group: ended
        /// with it when `edit` succeeds, rolled back with it when it fails.
        ///
        /// # Errors
        ///
        /// Whatever `edit` answers, after its changes were rolled back.
        fn grouped<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
            let depth = self.undo_group_depth();
            self.begin_undo_group();
            match edit(self) {
                Ok(value) => {
                    self.end_groups_to(depth);
                    Ok(value)
                }
                Err(error) => Err(self.roll_back_to(depth, error)),
            }
        }
    }

    pub(crate) fn end_groups_to(&mut self, depth: usize) {
        while self.undo_group_depth() > depth {
            self.end_undo_group();
        }
    }

    pub(crate) fn cancel_groups_to(&mut self, depth: usize) -> Result<()> {
        let mut out = Ok(());
        while self.undo_group_depth() > depth {
            if let Err(e) = self.cancel_undo_group()
                && out.is_ok()
            {
                out = Err(e);
            }
        }
        out
    }

    pub(crate) fn roll_back_to(&mut self, depth: usize, error: ModelError) -> ModelError {
        match self.cancel_groups_to(depth) {
            Ok(()) => error,
            Err(rollback) => rollback,
        }
    }

    pub(crate) fn roll_back_group(&mut self, error: ModelError) -> ModelError {
        let depth = self.undo_group_depth().saturating_sub(1);
        self.roll_back_to(depth, error)
    }

    /// True while an undo group is open.
    pub fn in_undo_group(&self) -> bool {
        self.undo.group.is_some()
    }

    /// How many `begin_undo_group` calls are open (0 when none).
    ///
    /// A caller that opens groups inside someone else's — a command whose
    /// handler runs other commands — reads this on entry and cancels back
    /// down to it on failure, so it never rolls back a group it did not
    /// open.
    pub fn undo_group_depth(&self) -> usize {
        self.undo.group.as_ref().map_or(0, |g| g.savepoints.len())
    }

    fn invert_entry(&mut self, entry: &UndoEntry) -> Result<UndoEntry> {
        self.give_waiting_text_its_block()?;
        self.journal.clear();
        self.step_maps.clear();
        self.undo.restoring.clear();
        self.begin_edit();
        let merged = self.undo.merges != entry.merges;
        if let Err(e) = self
            .invert_steps(&entry.steps)
            .and_then(|()| {
                if merged {
                    self.repair_structure()
                } else {
                    Ok(())
                }
            })
            .and_then(|()| self.keep_saved_ranges_current())
        {
            self.abandon_transaction();
            return Err(e);
        }
        let writes_after = self.commit_writes();
        self.commit_edit();
        let steps = std::mem::take(&mut self.journal);
        self.step_maps.clear();
        self.note_restored_axes(&steps);
        let selection_at_inversion = self.selection.clone();
        self.selection = entry.selection_before.clone();
        Ok(UndoEntry {
            writes_after,
            selection_before: selection_at_inversion,
            steps,
            merges: self.undo.merges,
        })
    }

    fn note_restored_axes(&mut self, steps: &[Step]) {
        let mut restored = std::mem::take(&mut self.undo.restoring);
        if restored.is_empty() {
            return;
        }
        let markers: Vec<ObjectId> = steps
            .iter()
            .filter_map(|step| match step {
                Step::SplitBlock { marker } => Some(marker.clone()),
                Step::Put { obj, .. } => self
                    .store
                    .path_of(obj)?
                    .last()
                    .map(|(marker, _)| marker.clone()),
                _ => None,
            })
            .collect();
        for axis in &mut restored {
            axis.cells = markers
                .iter()
                .filter(|marker| self.cell_attr(marker, axis.attr).as_ref() == Some(&axis.value))
                .cloned()
                .collect();
        }
        self.undo.restored_axes.extend(restored);
    }

    fn alias_target(&self, key: &str) -> Option<String> {
        self.alias_chain(key).pop()
    }

    pub(crate) fn alias_chain(&self, key: &str) -> Vec<String> {
        let mut chain: Vec<String> = Vec::new();
        let mut current = key;
        while let Some(next) = self.undo.aliases.get(current) {
            chain.push(next.clone());
            if chain.len() > self.undo.aliases.len() {
                break;
            }
            current = next;
        }
        chain
    }

    pub(crate) fn aliased(&self, id: &ElementId) -> ElementId {
        self.alias_target(id.as_str())
            .map(ElementId::from)
            .unwrap_or_else(|| id.clone())
    }

    pub(crate) fn aliased_object(&self, id: &ObjectId) -> ObjectId {
        self.alias_target(id.as_str())
            .map(ObjectId::from)
            .unwrap_or_else(|| id.clone())
    }

    fn maybe_prune_aliases(&mut self) {
        let bound = self.undo.prune_aliases_at.max(ALIAS_PRUNE_MIN);
        let held = self.undo.aliases.len() + self.undo.landings.len();
        if held < bound || !self.undo.alias_log.is_empty() || !self.undo.landing_log.is_empty() {
            return;
        }
        self.prune_aliases();
        self.undo.prune_aliases_at = 2 * (self.undo.aliases.len() + self.undo.landings.len());
    }

    fn prune_aliases(&mut self) {
        let mut named = HashSet::new();
        for entry in self.undo.undo.iter().chain(&self.undo.redo) {
            for step in &entry.steps {
                step.named_ids(&mut named);
            }
            bookmark_ids(entry.selection_before.bookmark.as_ref(), &mut named);
        }
        if let Some(group) = &self.undo.group {
            for savepoint in &group.savepoints {
                bookmark_ids(savepoint.selection.bookmark.as_ref(), &mut named);
            }
        }
        bookmark_ids(self.selection.bookmark.as_ref(), &mut named);
        named.extend(self.undo.recent_aliases.iter().cloned());
        named.extend(self.ids_live_anchors_follow());
        for stands_for in self.undo.saved_ranges.values() {
            for cursor in stands_for.cursors() {
                if let Cursor::At(id, _) = cursor {
                    named.insert(id.as_str().to_owned());
                }
            }
        }
        for axis in &self.undo.restored_axes {
            named.insert(axis.list.as_str().to_owned());
            named.insert(axis.element.as_str().to_owned());
            named.extend(axis.cells.iter().map(|cell| cell.as_str().to_owned()));
        }
        self.undo.landings.retain(|key, _| named.contains(key));
        let aliases = named
            .into_iter()
            .filter_map(|key| {
                let target = self.alias_target(&key)?;
                Some((key, target))
            })
            .collect();
        self.undo.aliases = aliases;
    }

    pub(crate) fn alias(&mut self, original: &str, fresh: &str) {
        self.undo.written.carry_to_copy(original, fresh);
        let before = self
            .undo
            .aliases
            .insert(original.to_owned(), fresh.to_owned());
        self.undo.alias_log.push((original.to_owned(), before));
        self.undo.recent_aliases.push(original.to_owned());
    }

    fn element_ids(&self, range: std::ops::Range<usize>) -> Vec<ElementId> {
        self.store.element_ids(range)
    }

    fn element_at(&self, pos: usize) -> Option<ElementId> {
        self.store.element_at(pos).map(|(_, id)| id)
    }

    fn live_position(&self, target: &ElementId) -> Result<Option<usize>> {
        let pos = self.store.position(&Cursor::after(target))?;
        let live = self
            .store
            .element_at(pos)
            .is_some_and(|(_, at)| at == *target);
        Ok(live.then_some(pos))
    }

    fn live_positions(&self, ids: &[ElementId]) -> Result<Vec<usize>> {
        Ok(self
            .live_indexed(ids)?
            .into_iter()
            .map(|(pos, _)| pos)
            .collect())
    }

    fn live_indexed(&self, ids: &[ElementId]) -> Result<Vec<(usize, usize)>> {
        let targets: Vec<ElementId> = ids.iter().map(|id| self.aliased(id)).collect();
        let mut positions = Vec::with_capacity(targets.len());
        if targets.len() <= LIVE_SCAN_THRESHOLD {
            for (i, target) in targets.iter().enumerate() {
                if let Some(pos) = self.live_position(target)? {
                    positions.push((pos, i));
                }
            }
        } else {
            let wanted: HashMap<&ElementId, usize> =
                targets.iter().enumerate().map(|(i, id)| (id, i)).collect();
            let len = self.store.len();
            let (first, last) = (&targets[0], &targets[targets.len() - 1]);
            let lo = self.store.position(&Cursor::after(first)).unwrap_or(0);
            let hi = self
                .store
                .position(&Cursor::after(last))
                .map_or(len, |p| (p + 1).min(len));
            for (k, id) in self.element_ids(lo..hi).iter().enumerate() {
                if let Some(&i) = wanted.get(id) {
                    positions.push((lo + k, i));
                    if positions.len() == wanted.len() {
                        break;
                    }
                }
            }
        }
        positions.sort_unstable();
        Ok(positions)
    }

    fn resolve(&self, id: Option<&ElementId>) -> Result<usize> {
        match id {
            None => Ok(self.store.len()),
            Some(id) => self.position(&Cursor::after(id)),
        }
    }

    pub(crate) fn note_store_write(&mut self) {
        self.undo.writes += 1;
    }

    pub(crate) fn note_store_commit(&mut self) {
        self.undo.committed_writes = self.undo.writes;
    }

    fn commit_writes(&mut self) -> u64 {
        self.store.commit();
        self.note_store_commit();
        self.undo.writes
    }

    pub(crate) fn p_insert_text(&mut self, pos: usize, text: &str) -> Result<()> {
        let n = text.chars().count();
        if n == 0 {
            return Ok(());
        }
        self.activate_log();
        self.ensure_mirrored();
        let marks = self.inherited_marks(pos);
        let ids = self.store.insert_text(pos, text)?;
        self.note_store_write();
        if let (Some(first), Some(last)) = (ids.first(), ids.last()) {
            self.typed.push(Typed {
                first: first.clone(),
                last: last.clone(),
                at: pos,
                len: ids.len(),
            });
        }
        self.note_splice(pos, 0, text);
        let run = TextRun::with_marks(text.to_owned(), marks);
        self.mirror(CacheOp::InsertText { pos, run });
        match self.undo.replacing.take() {
            Some((at, gone)) if at == pos && !text.starts_with(SENTINEL) => {
                self.journal.push(Step::InsertText { ids: ids.clone() });
                self.replaced(gone, &ids, pos);
            }
            _ => self.journal.push(Step::InsertText { ids }),
        }
        self.step_maps.push(Some(Touched {
            old: (pos, pos),
            new: (pos, pos + n),
            replace: true,
            outside: false,
            field: 0,
        }));
        Ok(())
    }

    pub(crate) fn p_delete(&mut self, pos: usize, len: usize) -> Result<()> {
        if len == 0 {
            return Ok(());
        }
        self.undo.replacing = None;
        self.ensure_mirrored();
        let content = self.capture(pos, len)?;
        let ids = self.element_ids(pos..pos + len);
        let before = pos.checked_sub(1).and_then(|prev| self.element_at(prev));
        self.store.delete(pos, len)?;
        self.note_store_write();
        self.note_splice(pos, len, "");
        let after = self.element_at(pos);
        self.mirror(CacheOp::Delete { pos, len });
        self.journal.push(Step::Delete {
            before,
            after,
            content,
            ids,
        });
        self.step_maps.push(Some(Touched {
            old: (pos, pos + len),
            new: (pos, pos),
            replace: true,
            outside: self.undo.whole_cells,
            field: 0,
        }));
        Ok(())
    }

    pub(crate) fn p_split_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)> {
        self.undo.replacing = None;
        self.ensure_mirrored();
        if self.schema.has_inlines() {
            let cut = self.cache.inline_trees().around(pos);
            self.inline_splits
                .extend(cut.into_iter().map(|node| node.id));
        }
        let (marker, objects) = self.store.insert_block(pos, map)?;
        self.note_store_write();
        self.note_splice(pos, 0, "\n");
        self.mirror(CacheOp::InsertBlock {
            pos,
            id: marker.clone(),
            block: self.schema.read_block(Block::from_map(map)),
        });
        self.journal.push(Step::SplitBlock {
            marker: marker.clone(),
        });
        self.step_maps.push(Some(Touched {
            old: (pos, pos),
            new: (pos, pos + 1),
            replace: true,
            outside: self.undo.whole_cells,
            field: 0,
        }));
        self.new_markers.insert(marker.clone());
        Ok((marker, objects))
    }

    fn is_instance_mark_name(&self, name: &str) -> bool {
        name.contains(':')
            && self
                .schema
                .mark_for_stored_name(name)
                .is_some_and(|spec| spec.instanced)
    }

    pub(crate) fn p_mark(&mut self, range: Range, name: &str, value: Option<Scalar>) -> Result<()> {
        self.p_mark_with(range, name, value, false)
    }

    pub(crate) fn p_clear_stored_mark(&mut self, range: Range, name: &str) -> Result<()> {
        self.p_mark_with(range, name, None, true)
    }

    fn p_mark_with(
        &mut self,
        range: Range,
        name: &str,
        value: Option<Scalar>,
        always: bool,
    ) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        self.ensure_mirrored();
        if self.element_at(range.start).is_none() {
            return Ok(());
        }
        let old = self.mark_segments(range, name, value.as_ref());
        if !always && old.is_empty() {
            return Ok(());
        }
        let whole = value.is_some()
            && self.is_instance_mark_name(name)
            && !self.cache.stores_name(name, &self.schema)
            && !self.has_object(name);
        let expand = self.expand_for(name);
        self.store
            .mark(range.start..range.end, name, value.clone(), expand)?;
        self.note_store_write();
        self.mirror(CacheOp::Mark {
            range,
            name: name.to_owned(),
            value,
        });
        self.journal.push(Step::Mark {
            name: name.to_owned(),
            old,
            whole,
            since: self.undo.written.epoch,
        });
        self.step_maps.push(None);
        Ok(())
    }

    pub(crate) fn p_put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        self.note_marker_map(obj, key);
        let (old, old_ids) = self.old_value(obj, key)?;
        let held = matches!(&old, Some(Value::Scalar(held)) if *held == value)
            && self.store.get_all(obj, At::Key(key)).len() == 1;
        self.store.put(obj, key, value)?;
        if !held {
            self.note_store_write();
        }
        self.mirror_map(obj, key);
        self.journal.push(Step::Put {
            obj: obj.clone(),
            key: key.to_owned(),
            old,
            old_ids,
            wrote: self.store.get(obj, At::Key(key)),
            tree: None,
            unmarked: false,
            since: self.undo.written.epoch,
        });
        Ok(())
    }

    pub(crate) fn p_put_object(
        &mut self,
        obj: &ObjectId,
        key: &str,
        value: &Value,
    ) -> Result<ObjectId> {
        self.note_marker_map(obj, key);
        let (old, old_ids) = self.old_value(obj, key)?;
        let new_id = self.store.put_tree(obj, key, value)?;
        self.note_store_write();
        self.mirror_map(obj, key);
        let tree = self.is_instance_mark_name(key).then(|| value.clone());
        let unmarked = tree.is_some() && !self.cache.stores_name(key, &self.schema);
        self.journal.push(Step::Put {
            obj: obj.clone(),
            key: key.to_owned(),
            old,
            old_ids,
            wrote: self.store.get(obj, At::Key(key)),
            tree,
            unmarked,
            since: self.undo.written.epoch,
        });
        Ok(new_id)
    }

    pub(crate) fn p_list_insert(
        &mut self,
        obj: &ObjectId,
        index: usize,
        value: Scalar,
    ) -> Result<()> {
        self.note_marker_map(obj, "");
        let id = self.store.list_insert(obj, index, value)?;
        self.note_store_write();
        self.mirror_map(obj, "");
        self.journal.push(Step::ListInsert {
            obj: obj.clone(),
            id,
        });
        Ok(())
    }

    pub(crate) fn p_list_delete(&mut self, obj: &ObjectId, index: usize) -> Result<bool> {
        let ids = self.store.list_ids(obj);
        let (Some(entry), Some(id)) = (
            self.store.get(obj, At::Index(index)),
            ids.get(index).cloned(),
        ) else {
            return Ok(false);
        };
        let Entry::Scalar(value) = entry else {
            return Err(ModelError::Invariant(
                "a side object's list holds scalars only".into(),
            ));
        };
        self.note_marker_map(obj, "");
        let after = ids.get(index + 1).cloned();
        let before = index
            .checked_sub(1)
            .and_then(|previous| ids.get(previous).cloned());
        self.store.delete_key(obj, At::Index(index))?;
        self.note_store_write();
        self.mirror_map(obj, "");
        self.journal.push(Step::ListDelete {
            obj: obj.clone(),
            after,
            before,
            id,
            value,
        });
        Ok(true)
    }

    fn list_place(&self, obj: &ObjectId, id: &ElementId) -> Option<(usize, bool)> {
        let id = self.aliased(id);
        let at = self.store.list_position(obj, &Cursor::after(&id)).ok()?;
        let live = self.store.list_ids(obj).get(at) == Some(&id);
        Some((at, live))
    }

    pub(crate) fn list_index_of(&self, obj: &ObjectId, id: &ElementId) -> Result<Option<usize>> {
        let wanted = self.aliased(id);
        Ok(self
            .store
            .list_ids(obj)
            .into_iter()
            .position(|element| element == wanted))
    }

    pub(crate) fn p_delete_key(&mut self, obj: &ObjectId, key: &str) -> Result<()> {
        let (Some(old), old_ids) = self.old_value(obj, key)? else {
            return Ok(());
        };
        self.note_marker_map(obj, key);
        self.store.delete_key(obj, At::Key(key))?;
        self.note_store_write();
        self.mirror_map(obj, key);
        self.journal.push(Step::DeleteKey {
            obj: obj.clone(),
            key: key.to_owned(),
            old,
            old_ids,
            since: self.undo.written.epoch,
        });
        Ok(())
    }

    fn note_marker_map(&mut self, obj: &ObjectId, key: &str) {
        let Some(path) = self.store.path_of(obj) else {
            return;
        };
        let Some((parent, prop)) = path.last() else {
            return;
        };
        let (at, chain, marker) = if *parent == self.content {
            (prop, key == "parents", obj.clone())
        } else {
            let Some((grandparent, above)) = path.len().checked_sub(2).map(|i| &path[i]) else {
                return;
            };
            if *grandparent != self.content {
                return;
            }
            let chain = matches!(prop, PathKey::Key(k) if k == "parents");
            (above, chain, parent.clone())
        };
        let PathKey::Index(m) = *at else {
            return;
        };
        if self.new_markers.contains(&marker) {
            return;
        }
        let range = if chain { (m, m) } else { (m, m + 1) };
        self.step_maps.push(Some(Touched {
            old: range,
            new: range,
            replace: false,
            outside: false,
            field: 0,
        }));
    }

    fn old_value(&self, obj: &ObjectId, key: &str) -> Result<(Option<Value>, Option<IdTree>)> {
        Ok(match self.store.get(obj, At::Key(key)) {
            None => (None, None),
            Some(Entry::Scalar(s)) => (Some(Value::Scalar(s)), None),
            Some(Entry::Object(id, _)) => {
                let value = self.store.hydrate(&id)?;
                let ids = self.id_tree(id, &value);
                (Some(value), Some(ids))
            }
        })
    }

    fn hand_on_first_marker(&mut self) -> Result<()> {
        self.ensure_mirrored();
        let (Some(first), Some(second)) = (
            self.cache.block_id(0).cloned(),
            self.cache.block_id(1).cloned(),
        ) else {
            return Ok(());
        };
        let Value::Map(current) = self.store.hydrate(&first)? else {
            return Err(ModelError::NotABlock(0));
        };
        let (map, objects) = self.block_marker(1)?;
        let start = self.journal.len();
        for key in current.keys().filter(|key| !map.contains_key(*key)) {
            self.p_delete_key(&first, key)?;
        }
        for (key, value) in &map {
            match value {
                Value::Scalar(s) if current.get(key) != Some(value) => {
                    self.p_put(&first, key, s.clone())?;
                }
                Value::Scalar(_) => {}
                other => {
                    self.p_put_object(&first, key, other)?;
                }
            }
        }
        let wrote = self.journal.len() - start;
        let pos = self.cache.block_info(1).range.start;
        self.p_delete(pos, 1)?;
        self.alias(second.as_str(), first.as_str());
        self.alias_handed_on_objects(&objects, &first);
        self.journal.push(Step::HandOn {
            from: second,
            to: first,
            objects,
            wrote: Some(wrote),
        });
        Ok(())
    }

    fn hand_back(&mut self, to: &ObjectId, hand_on: &HandedOn<'_>) -> Result<Captured> {
        let HandedOn {
            writes,
            was,
            objects,
        } = hand_on;
        let to = self.aliased_object(to);
        let Value::Map(now) = self.store.hydrate(&to)? else {
            return Err(ModelError::NotABlock(0));
        };
        let mut carried = objects.to_vec();
        for key in now.keys() {
            if let Some(Entry::Object(id, _)) = self.store.get(&to, At::Key(key)) {
                carried.push((key.clone(), id));
            }
        }
        let rewritten: HashSet<&str> = writes
            .iter()
            .filter_map(|step| match step {
                Step::Put { key, .. } | Step::DeleteKey { key, .. } => Some(key.as_str()),
                _ => None,
            })
            .collect();
        let left_alone: BTreeSet<&String> = was
            .keys()
            .chain(now.keys())
            .filter(|key| !rewritten.contains(key.as_str()))
            .collect();
        for key in left_alone {
            match was.get(key) {
                Some(value) if now.get(key) == Some(value) => {}
                None => self.p_delete_key(&to, key)?,
                Some(Value::Scalar(s)) => self.p_put(&to, key, s.clone())?,
                Some(value) => {
                    self.p_put_object(&to, key, value)?;
                }
            }
        }
        Ok(Captured::Block {
            marker: now,
            objects: carried,
        })
    }

    fn alias_handed_on_objects(&mut self, objects: &[(String, ObjectId)], to: &ObjectId) {
        for (key, old) in objects {
            if let Some(Entry::Object(now, _)) = self.store.get(to, At::Key(key)) {
                let old = self.aliased_object(old);
                if old != now {
                    self.alias(old.as_str(), now.as_str());
                }
            }
        }
    }

    fn id_tree(&self, id: ObjectId, value: &Value) -> IdTree {
        let mut children = Vec::new();
        let mut elements = Vec::new();
        match value {
            Value::Map(map) => {
                for (key, child) in map.iter() {
                    if !matches!(child, Value::Scalar(_))
                        && let Some(Entry::Object(child_id, _)) = self.store.get(&id, At::Key(key))
                    {
                        children.push((PathKey::Key(key.clone()), self.id_tree(child_id, child)));
                    }
                }
            }
            Value::List(items) => {
                elements = self.store.list_ids(&id);
                for (index, child) in items.iter().enumerate() {
                    if !matches!(child, Value::Scalar(_))
                        && let Some(Entry::Object(child_id, _)) =
                            self.store.get(&id, At::Index(index))
                    {
                        children.push((PathKey::Index(index), self.id_tree(child_id, child)));
                    }
                }
            }
            Value::Text(text) => {
                elements = self.store.text_object_ids(&id, 0..text.chars().count());
            }
            Value::Scalar(_) => {}
        }
        IdTree {
            id,
            elements,
            children,
        }
    }

    fn alias_tree(&mut self, old: &IdTree, copy: &ObjectId) {
        self.alias(old.id.as_str(), copy.as_str());
        if !old.elements.is_empty() {
            let fresh = match self.store.object_kind(copy) {
                Some(crate::store::Kind::Text) => {
                    self.store.text_object_ids(copy, 0..old.elements.len())
                }
                _ => self.store.list_ids(copy),
            };
            for (original, fresh) in old.elements.iter().zip(fresh) {
                self.alias(original.as_str(), fresh.as_str());
            }
        }
        for (at, child) in &old.children {
            let fresh = match self.store.get(copy, at.at()) {
                Some(Entry::Object(id, _)) => Some(id),
                _ => None,
            };
            if let Some(fresh) = fresh {
                self.alias_tree(child, &fresh);
            }
        }
    }

    pub(crate) fn capture(&self, pos: usize, len: usize) -> Result<Vec<Captured>> {
        let stored = self.cache.has_foreign_marks();
        let mut content = Vec::new();
        let mut at = pos;
        for piece in self.cache.slice(Range::new(pos, pos + len)) {
            match piece {
                Piece::Block(index) => {
                    let (marker, objects) = self.block_marker(index)?;
                    content.push(Captured::Block { marker, objects });
                    at += 1;
                }
                Piece::Text(run) if stored => {
                    let n = run.len();
                    content.extend(self.stored_runs(at, &run.text));
                    at += n;
                }
                Piece::Text(run) => {
                    at += run.len();
                    content.push(Captured::Text {
                        marks: self.marks_of(&run.marks()),
                        text: run.text,
                    });
                }
            }
        }
        Ok(content)
    }

    pub(crate) fn reinsert(&mut self, pos: usize, content: &[Captured]) -> Result<Vec<ElementId>> {
        let mut pos = pos;
        let mut fresh: Vec<ElementId> = Vec::with_capacity(content.len());
        let mut restores: Vec<(Range, &[(String, Scalar)])> = Vec::new();
        let mut pending_text = String::new();
        let flush = |d: &mut Self,
                     pos: &mut usize,
                     text: &mut String,
                     fresh: &mut Vec<ElementId>|
         -> Result<()> {
            if !text.is_empty() {
                d.p_insert_text(*pos, text)?;
                if let Some(Step::InsertText { ids }) = d.journal.last() {
                    fresh.extend(ids.iter().cloned());
                }
                *pos += text.chars().count();
                text.clear();
            }
            Ok(())
        };
        let mut cursor = pos;
        for piece in content {
            match piece {
                Captured::Block {
                    marker: map,
                    objects,
                } => {
                    flush(self, &mut pos, &mut pending_text, &mut fresh)?;
                    let (marker, created) = self.p_split_block(pos, map)?;
                    for (key, old_id) in objects {
                        if let Some((_, new_id)) = created.iter().find(|(k, _)| k == key) {
                            self.alias(old_id.as_str(), new_id.as_str());
                        }
                    }
                    fresh.push(marker.as_element());
                    pos += 1;
                    cursor += 1;
                }
                Captured::Text { text, marks } => {
                    let n = text.chars().count();
                    pending_text.push_str(text);
                    restores.push((Range::new(cursor, cursor + n), marks));
                    cursor += n;
                }
            }
        }
        flush(self, &mut pos, &mut pending_text, &mut fresh)?;
        self.settle_cache();
        for (range, marks) in restores {
            self.restore_marks(range, marks)?;
        }
        Ok(fresh)
    }

    pub(crate) fn copy_blocks_to(
        &mut self,
        blocks: std::ops::Range<usize>,
        to: usize,
        keeps_first: bool,
        parents: impl Fn(&Block) -> Vec<String>,
    ) -> Result<()> {
        let count = self.block_count();
        if blocks.is_empty() || blocks.end > count || to > count {
            return Err(ModelError::UnknownBlock(blocks.end.max(to)));
        }
        let first = self
            .block(blocks.start)
            .ok_or(ModelError::UnknownBlock(blocks.start))?;
        let last = self
            .block(blocks.end - 1)
            .ok_or(ModelError::UnknownBlock(blocks.end - 1))?;
        let (from, len) = (first.range.start, last.range.end - first.range.start);
        let at = self.block(to).map_or(self.len(), |info| info.range.start);
        self.ensure_mirrored();
        let mut content = self.capture(from, len)?;
        let parents_before: Vec<Option<Value>> = content
            .iter()
            .filter_map(|piece| match piece {
                Captured::Block { marker, .. } => Some(marker.get("parents").cloned()),
                Captured::Text { .. } => None,
            })
            .collect();
        for piece in &mut content {
            if let Captured::Block { marker, .. } = piece {
                let mut block = self.schema.read_block(Block::from_map(marker));
                block.parents = parents(&block);
                self.validate_block(&block)?;
                let mut wanted = block.to_map();
                for key in ["parents", "attrs"] {
                    if let Some(value) = wanted.remove(key) {
                        marker.insert(key.to_owned(), value);
                    }
                }
            }
        }
        let mut originals = self.element_ids(from..from + len);
        let skip = usize::from(from == 0 || keeps_first);
        let mut kept = None;
        if skip == 1 {
            kept = Some(originals.remove(0));
            if let Some(Captured::Block { objects, .. }) = content.first_mut() {
                objects.clear();
            }
        }
        self.record(|d| {
            let copies = d.reinsert(at, &content)?;
            let end = d.element_at(at + copies.len());
            let markers = block_elements(&content, &copies);
            let parents = markers.into_iter().zip(parents_before).skip(skip).collect();
            let pairs: Vec<(ElementId, ElementId)> = originals
                .into_iter()
                .zip(copies.iter().skip(skip).cloned())
                .collect();
            for (original, copy) in &pairs {
                d.alias(original.as_str(), copy.as_str());
            }
            d.journal.push(Step::Moved {
                pairs,
                first: copies.first().cloned(),
                kept,
                kept_is_copy: false,
                end,
                parents,
                since: d.undo.written.epoch,
            });
            Ok(())
        })
    }

    fn block_marker(&self, index: usize) -> Result<(Map, Vec<(String, ObjectId)>)> {
        let fallback = || Block::new(self.schema.default_block_name()).to_map();
        let Some(marker) = self.cache.block_id(index) else {
            return Ok((fallback(), Vec::new()));
        };
        let Value::Map(map) = self.store.hydrate(marker)? else {
            return Ok((fallback(), Vec::new()));
        };
        let mut objects = Vec::new();
        for (key, value) in map.iter() {
            if !matches!(value, Value::Scalar(_))
                && let Some(Entry::Object(id, _)) = self.store.get(marker, At::Key(key))
            {
                objects.push((key.clone(), id));
            }
        }
        Ok((map, objects))
    }

    pub(crate) fn inherited_marks(&self, pos: usize) -> MarkSets {
        let left = pos
            .checked_sub(1)
            .and_then(|p| self.cache.marks_at(p))
            .unwrap_or_default();
        let right = self.cache.marks_at(pos).unwrap_or_default();
        let mut out = MarkSets::default();
        let mut names: Vec<&str> = left
            .formatting
            .iter()
            .chain(&right.formatting)
            .map(|mark| mark.name.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            let l = left.formatting.iter().find(|m| m.name == name);
            let r = right.formatting.iter().find(|m| m.name == name);
            let expansion = self.expansion_for(name);
            let chosen = match (l, r) {
                (Some(l), Some(r)) if l == r => Some(l),
                (Some(l), Some(r)) => match expansion {
                    Expansion::After => Some(l),
                    Expansion::Before | Expansion::Both => Some(r),
                    Expansion::None => None,
                },
                (Some(l), None) => {
                    matches!(expansion, Expansion::After | Expansion::Both).then_some(l)
                }
                (None, Some(r)) => {
                    matches!(expansion, Expansion::Before | Expansion::Both).then_some(r)
                }
                (None, None) => None,
            };
            if let Some(key) = chosen {
                out.formatting.insert(key.clone());
            }
        }
        for (id, kind) in &left.instances {
            if right.instances.get(id) == Some(kind) {
                out.instances.insert(id.clone(), *kind);
            }
        }
        out
    }

    fn stored_runs(&self, at: usize, text: &str) -> Vec<Captured> {
        let mut out: Vec<Captured> = Vec::new();
        for (k, c) in text.chars().enumerate() {
            let marks: Vec<(String, Scalar)> = self.store.marks_at(at + k).into_iter().collect();
            match out.last_mut() {
                Some(Captured::Text { text, marks: last }) if *last == marks => text.push(c),
                _ => out.push(Captured::Text {
                    text: c.to_string(),
                    marks,
                }),
            }
        }
        out
    }

    fn marks_of(&self, marks: &MarkSets) -> Vec<(String, Scalar)> {
        let mut out: Vec<(String, Scalar)> = marks
            .formatting
            .iter()
            .map(|mark| (mark.name.clone(), mark.encode(&self.schema)))
            .collect();
        for (id, kind) in &marks.instances {
            out.push((id.stored_name(), kind.stored_value()));
        }
        out
    }

    fn mark_segments(
        &self,
        range: Range,
        name: &str,
        value: Option<&Scalar>,
    ) -> Vec<(Vec<ElementId>, Option<Scalar>)> {
        let mut out: Vec<(usize, usize, Option<Scalar>)> = Vec::new();
        let mut leading = 0;
        for piece in self.cache.slice(range) {
            let run = match piece {
                Piece::Block(_) => {
                    match out.last_mut() {
                        Some((_, len, _)) => *len += 1,
                        None => leading += 1,
                    }
                    continue;
                }
                Piece::Text(run) => run,
            };
            let n = run.len();
            let value = self
                .marks_of(&run.marks())
                .into_iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v);
            match out.last_mut() {
                Some((_, len, last)) if *last == value => *len += n,
                Some((offset, len, _)) => {
                    let at = *offset + *len;
                    out.push((at, n, value));
                }
                None => out.push((0, leading + n, value)),
            }
        }
        if out.is_empty() && leading > 0 {
            out.push((0, leading, None));
        }
        out.retain(|(_, _, old)| old.as_ref() != value);
        if out.is_empty() {
            return Vec::new();
        }
        let ids = self.element_ids(range.start..range.end);
        out.into_iter()
            .map(|(offset, len, old)| {
                let end = (offset + len).min(ids.len());
                (ids[offset.min(end)..end].to_vec(), old)
            })
            .collect()
    }

    fn invert_steps(&mut self, steps: &[Step]) -> Result<()> {
        #[cfg(test)]
        {
            if std::mem::take(&mut self.undo.fail_inversion) {
                return Err(ModelError::Invariant(
                    "inversion refused (test hook)".into(),
                ));
            }
        }
        let respelled: HashMap<usize, Respelled<'_>> = (0..steps.len())
            .filter_map(|k| Some((k, respelled_at(steps, k)?)))
            .collect();
        let moves: Vec<(usize, HashSet<&ElementId>)> = steps
            .iter()
            .enumerate()
            .filter_map(|(k, step)| match step {
                Step::Moved { pairs, .. } => Some((k, pairs.iter().map(|(old, _)| old).collect())),
                _ => None,
            })
            .collect();
        let copy_heads: HashSet<&ElementId> = steps
            .iter()
            .filter_map(|step| match step {
                Step::Moved {
                    kept: Some(kept),
                    kept_is_copy: true,
                    ..
                } => Some(kept),
                _ => None,
            })
            .collect();
        let mut plans: HashMap<usize, MoveBack> = HashMap::new();
        let mut moved_back: HashMap<ElementId, ElementId> = HashMap::new();
        let mut typed_over: HashMap<usize, Option<ElementId>> = HashMap::new();
        let built_on = self.creations_built_on(steps);
        let built_payloads: HashSet<ObjectId> = steps
            .iter()
            .filter_map(|step| match step {
                Step::Put {
                    obj,
                    key,
                    old: None,
                    wrote: Some(Entry::Object(payload, _)),
                    ..
                } if built_on.contains(&(obj.clone(), key.clone())) => {
                    Some(self.aliased_object(payload))
                }
                _ => None,
            })
            .collect();
        let mut stand_ins: Vec<StandIns<'_>> = Vec::new();
        let stands_in = steps
            .iter()
            .any(|step| matches!(step, Step::Respell { .. } | Step::Moved { .. }));
        let hand_ons: HashMap<usize, HandedOn<'_>> = steps
            .iter()
            .enumerate()
            .filter_map(|(k, step)| {
                let Step::HandOn {
                    from,
                    wrote: Some(wrote),
                    ..
                } = step
                else {
                    return None;
                };
                let delete = k.checked_sub(1)?;
                let Step::Delete { ids, content, .. } = &steps[delete] else {
                    return None;
                };
                let [Captured::Block { marker, objects }] = content.as_slice() else {
                    return None;
                };
                if *ids != [from.as_element()] {
                    return None;
                }
                let writes = &steps[delete.checked_sub(*wrote)?..delete];
                Some((
                    k,
                    HandedOn {
                        writes,
                        was: marker,
                        objects,
                    },
                ))
            })
            .collect();
        let handed_back_writes: HashSet<usize> = hand_ons
            .iter()
            .flat_map(|(k, hand_on)| k - 1 - hand_on.writes.len()..k - 1)
            .collect();
        let mut kinds: HashMap<ObjectId, Vec<usize>> = HashMap::new();
        let mut kind_of: HashMap<usize, ObjectId> = HashMap::new();
        for (k, step) in steps.iter().enumerate() {
            let (Step::Put { obj, key, .. } | Step::DeleteKey { obj, key, .. }) = step else {
                continue;
            };
            if handed_back_writes.contains(&k) {
                continue;
            }
            if let Some(marker) = self.kind_marker(&self.aliased_object(obj), key) {
                kinds.entry(marker.clone()).or_default().push(k);
                kind_of.insert(k, marker);
            }
        }
        let mut kind_holds: HashMap<ObjectId, bool> = HashMap::new();
        let mut handed_back: HashMap<usize, Vec<Captured>> = HashMap::new();
        let mut taken: HashSet<ElementId> = HashSet::new();
        for (k, step) in steps.iter().enumerate().rev() {
            for (m, originals) in &moves {
                let puts_back = |ids: &[ElementId]| ids.iter().any(|id| originals.contains(id));
                let due =
                    *m == k || *m < k && matches!(step, Step::Delete { ids, .. } if puts_back(ids));
                if due && !plans.contains_key(m) {
                    let plan = self.plan_move_back(&steps[*m])?;
                    plans.insert(*m, plan);
                }
            }
            if let Some(&(pairs, had)) = respelled.get(&k) {
                self.respell_back(pairs, had)?;
                continue;
            }
            if respelled.contains_key(&(k + 1)) || respelled.contains_key(&(k + 2)) {
                continue;
            }
            match step {
                Step::InsertText { ids } => {
                    if stands_in {
                        taken.extend(ids.iter().map(|id| self.aliased(id)));
                    }
                    let positions = self.live_positions(ids)?;
                    if let (Some(j), Some(last)) = (k.checked_sub(1), positions.last())
                        && matches!(steps[j], Step::Delete { .. })
                    {
                        typed_over.insert(j, self.element_at(last + 1));
                    }
                    self.delete_runs(&positions)?;
                }
                Step::Moved { .. } => {
                    if let Some(plan) = plans.get(&k) {
                        self.move_back_done(plan, &moved_back)?;
                    }
                }
                Step::Delete {
                    before,
                    after,
                    content,
                    ids,
                } => {
                    let handed = handed_back.remove(&k);
                    let content = handed.as_ref().unwrap_or(content);
                    let followed = self.resolve(after.as_ref())?;
                    let preceded = match before {
                        Some(before) => self.position(&Cursor::after(before)).ok().map(|at| {
                            at + usize::from(self.element_at(at) == Some(self.aliased(before)))
                        }),
                        None => Some(0),
                    };
                    let was = match typed_over.get(&k) {
                        Some(Some(next)) => self.live_position(next)?,
                        Some(None) => Some(self.store.len()),
                        None => None,
                    }
                    .or_else(|| {
                        ids.last()
                            .and_then(|last| self.store.position(&Cursor::after(last)).ok())
                    });
                    let pos =
                        preceded.map_or(followed, |preceded| between(preceded, was, followed));
                    let Some((content, sources)) = moved_back_content(ids, content, &plans) else {
                        let fresh = match (content.first(), ids.first()) {
                            (Some(Captured::Block { .. }), Some(head))
                                if copy_heads.contains(head) =>
                            {
                                let pos = self.block_boundary_from(pos);
                                self.reinsert(pos, content)?
                            }
                            _ => match preceded {
                                Some(start) if start < followed => self.reinsert_around_survivors(
                                    ids,
                                    content,
                                    start..=followed,
                                    pos,
                                )?,
                                _ => self.reinsert(pos, content)?,
                            },
                        };
                        for (original, fresh) in ids.iter().zip(fresh) {
                            self.alias(original.as_str(), fresh.as_str());
                        }
                        continue;
                    };
                    let pos = match (content.first(), preceded) {
                        (Some(Captured::Block { .. }), Some(start))
                            if matches!(content.last(), Some(Captured::Block { .. }))
                                && self.opens_a_block(start, before.as_ref()) =>
                        {
                            start
                        }
                        (Some(Captured::Block { .. }), _) => self.block_boundary_from(pos),
                        (Some(Captured::Text { .. }), Some(start))
                            if self.opens_a_block(start, before.as_ref())
                                && content.iter().any(|c| matches!(c, Captured::Block { .. })) =>
                        {
                            start
                        }
                        _ => pos,
                    };
                    let fresh = self.reinsert(pos, &content)?;
                    for (source, fresh) in sources.into_iter().zip(fresh) {
                        match source {
                            Source::Kept(original) => self.alias(original.as_str(), fresh.as_str()),
                            Source::Moved { now, original } => {
                                if let Some(original) = original {
                                    self.alias(original.as_str(), fresh.as_str());
                                }
                                moved_back.insert(now, fresh);
                            }
                        }
                    }
                }
                Step::SplitBlock { marker } => {
                    let marker = self.aliased(&marker.as_element());
                    match self.live_position(&marker)? {
                        Some(0) => self.hand_on_first_marker()?,
                        Some(pos) => {
                            self.p_delete(pos, 1)?;
                            taken.insert(marker);
                        }
                        None => {
                            taken.insert(marker);
                        }
                    }
                }
                Step::Mark {
                    name,
                    old,
                    whole,
                    since,
                } => {
                    if built_on.iter().any(|(_, key)| key == name)
                        || self.is_instance_mark_name(name)
                            && self.undo.written.extent(name, *since)
                    {
                        continue;
                    }
                    if *whole {
                        self.ensure_mirrored();
                        if let Some(extent) = self.cache.stored_extent(name, &self.schema) {
                            self.p_mark(extent, name, None)?;
                        }
                        continue;
                    }
                    for (ids, old_value) in old {
                        let positions = self.live_positions(ids)?;
                        let mut begin = 0;
                        while begin < positions.len() {
                            let mut end = begin + 1;
                            while end < positions.len() && positions[end] == positions[end - 1] + 1
                            {
                                end += 1;
                            }
                            let range = Range::new(positions[begin], positions[end - 1] + 1);
                            self.p_mark(range, name, old_value.clone())?;
                            begin = end;
                        }
                    }
                }
                Step::Put {
                    obj,
                    key,
                    old,
                    old_ids,
                    wrote,
                    since,
                    unmarked,
                    ..
                } => {
                    if built_on.contains(&(obj.clone(), key.clone())) {
                        continue;
                    }
                    let obj = self.aliased_object(obj);
                    if self.is_inside(&obj, &built_payloads) {
                        continue;
                    }
                    if old.is_none() && self.creates_annotation(&obj, key) {
                        let made_its_mark = *unmarked
                            || steps.iter().any(|step| {
                                matches!(step, Step::Mark { name, whole: true, .. } if name == key)
                            });
                        self.remove_created_annotation(&obj, key, made_its_mark)?;
                        continue;
                    }
                    if handed_back_writes.contains(&k) {
                        self.put_back_key(&obj, key, old.as_ref(), old_ids.as_ref())?;
                        continue;
                    }
                    if let Some(marker) = kind_of.get(&k) {
                        if self.kind_still_holds(marker, &kinds[marker], steps, &mut kind_holds) {
                            self.put_back_key(&obj, key, old.as_ref(), old_ids.as_ref())?;
                        }
                        continue;
                    }
                    let at = (wrote.as_ref(), *since);
                    self.restore_key(&obj, key, at, old.as_ref(), old_ids.as_ref())?;
                }
                Step::HandOn {
                    from, to, objects, ..
                } => {
                    if let Some(hand_on) = hand_ons.get(&k) {
                        let marker = self.hand_back(to, hand_on)?;
                        handed_back.insert(k - 1, vec![marker]);
                    }
                    let gone = self.aliased(&from.as_element());
                    if self.live_position(&gone)?.is_none() {
                        let to = self.aliased_object(to);
                        self.alias(gone.as_str(), to.as_str());
                        self.alias_handed_on_objects(objects, &to);
                    }
                    self.journal.push(Step::HandOn {
                        from: from.clone(),
                        to: to.clone(),
                        objects: objects.clone(),
                        wrote: None,
                    });
                }
                Step::Respell { pairs } => stand_ins.push(StandIns {
                    pairs,
                    replaced: match steps.get(k + 1) {
                        Some(Step::Replaced {
                            gone,
                            written,
                            after,
                        }) => Some((gone, written, after)),
                        _ => None,
                    },
                }),
                Step::Replaced {
                    gone,
                    written,
                    after,
                } => {
                    let follows_respell = k
                        .checked_sub(1)
                        .is_some_and(|j| matches!(steps[j], Step::Respell { .. }));
                    if !follows_respell {
                        stand_ins.push(StandIns {
                            pairs: &[],
                            replaced: Some((gone, written, after)),
                        });
                    }
                }
                Step::ListInsert { obj, id } => {
                    let obj = self.aliased_object(obj);
                    if let Some(index) = self.list_index_of(&obj, id)? {
                        self.p_list_delete(&obj, index)?;
                    }
                }
                Step::ListDelete {
                    obj,
                    after,
                    before,
                    id,
                    value,
                } => {
                    let obj = self.aliased_object(obj);
                    let preceded = match before {
                        Some(before) => self
                            .list_place(&obj, before)
                            .map(|(at, live)| at + usize::from(live)),
                        None => Some(0),
                    };
                    let followed = match after {
                        Some(after) => self.list_place(&obj, after).map(|(at, _)| at),
                        None => Some(self.store.list_ids(&obj).len()),
                    };
                    let was = self.store.list_position(&obj, &Cursor::after(id)).ok();
                    let index = match (preceded, followed) {
                        (Some(preceded), Some(followed)) => between(preceded, was, followed),
                        (_, Some(at)) | (Some(at), None) => at,
                        (None, None) => self.store.list_ids(&obj).len(),
                    };
                    self.p_list_insert(&obj, index, value.clone())?;
                    if let Some(Step::ListInsert { id: fresh, .. }) = self.journal.last() {
                        let fresh = fresh.clone();
                        self.alias(id.as_str(), fresh.as_str());
                        if let (Some(attr), Scalar::Str(value)) = (self.axis_attr(&obj), value) {
                            self.undo.restoring.push(RestoredAxis {
                                list: obj.clone(),
                                element: fresh,
                                value: value.clone(),
                                attr,
                                cells: Vec::new(),
                            });
                        }
                    }
                }
                Step::DeleteKey {
                    obj,
                    key,
                    old,
                    old_ids,
                    since,
                } => {
                    let obj = self.aliased_object(obj);
                    if self.is_inside(&obj, &built_payloads) {
                        continue;
                    }
                    if handed_back_writes.contains(&k) {
                        self.put_back_key(&obj, key, Some(old), old_ids.as_ref())?;
                        continue;
                    }
                    if let Some(marker) = kind_of.get(&k) {
                        if self.kind_still_holds(marker, &kinds[marker], steps, &mut kind_holds) {
                            self.put_back_key(&obj, key, Some(old), old_ids.as_ref())?;
                        }
                        continue;
                    }
                    self.restore_key(&obj, key, (None, *since), Some(old), old_ids.as_ref())?;
                }
                Step::TextInsert { text, ids } => {
                    let text = self.aliased_object(text);
                    if self.store.path_of(&text).is_none() {
                        continue;
                    }
                    let mut positions = Vec::with_capacity(ids.len());
                    for id in ids {
                        let id = self.aliased(id);
                        if let Some(at) = self.field_position(&text, &id)?
                            && self.store.text_object_ids(&text, at..at + 1) == [id]
                        {
                            positions.push(at);
                        }
                    }
                    positions.sort_unstable();
                    let mut end = positions.len();
                    while end > 0 {
                        let mut begin = end - 1;
                        while begin > 0 && positions[begin - 1] + 1 == positions[begin] {
                            begin -= 1;
                        }
                        self.p_text_splice(&text, positions[begin], end - begin, "")?;
                        end = begin;
                    }
                }
                Step::TextDelete {
                    text,
                    before,
                    after,
                    deleted,
                    ids,
                } => {
                    let text = self.aliased_object(text);
                    if self.store.path_of(&text).is_none() {
                        continue;
                    }
                    let len = self.store.text_object_read(&text)?.chars().count();
                    let at = match after {
                        Some(after) => self.field_position(&text, after)?.unwrap_or(len),
                        None => len,
                    };
                    let preceded = match before {
                        Some(before) => self.field_position(&text, before)?.map(|at| {
                            let here = self.store.text_object_ids(&text, at..at + 1);
                            at + usize::from(here == [self.aliased(before)])
                        }),
                        None => Some(0),
                    };
                    let was = ids.last().and_then(|last| {
                        self.store
                            .text_object_position(&text, &Cursor::after(last))
                            .ok()
                    });
                    let at = preceded.map_or(at, |preceded| between(preceded, was, at));
                    self.p_text_splice(&text, at, 0, deleted)?;
                    if let Some(Step::TextInsert { ids: fresh, .. }) = self.journal.last() {
                        let fresh = fresh.clone();
                        for (original, fresh) in ids.iter().zip(fresh) {
                            self.alias(original.as_str(), fresh.as_str());
                        }
                    }
                }
            }
        }
        for (now, fresh) in &moved_back {
            if taken.contains(now) || self.live_position(now)?.is_none() {
                self.alias(now.as_str(), fresh.as_str());
            }
        }
        let mut respelled: Vec<Vec<(ElementId, ElementId)>> = Vec::with_capacity(stand_ins.len());
        for stand_in in &stand_ins {
            let mut pairs = Vec::with_capacity(stand_in.pairs.len());
            for (old, new) in stand_in.pairs {
                let (gone, back) = (self.aliased(new), self.aliased(old));
                if gone != back && (taken.contains(&gone) || self.live_position(&gone)?.is_none()) {
                    pairs.push((gone, back));
                }
            }
            respelled.push(pairs);
        }
        for (gone, back) in respelled.iter().flatten() {
            self.alias(gone.as_str(), back.as_str());
        }
        for (stand_in, pairs) in stand_ins.into_iter().zip(respelled) {
            if !pairs.is_empty() {
                self.journal.push(Step::Respell { pairs });
            }
            let Some((gone, written, after)) = stand_in.replaced else {
                continue;
            };
            let back: Vec<ElementId> = gone.iter().map(|id| self.aliased(id)).collect();
            let taken: Vec<ElementId> = written.iter().map(|id| self.aliased(id)).collect();
            let after = after.as_ref().map(|id| self.aliased(id));
            self.land(&taken, after.as_ref());
            self.journal.push(Step::Replaced {
                gone: taken,
                written: back,
                after,
            });
        }
        Ok(())
    }

    fn marks_now(&self, pos: usize) -> Vec<(String, Scalar)> {
        if self.cache.has_foreign_marks() {
            return self.store.marks_at(pos).into_iter().collect();
        }
        self.cache
            .marks_at(pos)
            .map(|marks| self.marks_of(&marks))
            .unwrap_or_default()
    }

    fn respell_back(&mut self, pairs: &[(ElementId, ElementId)], had: &[Captured]) -> Result<()> {
        let mut letters: Vec<char> = Vec::with_capacity(pairs.len());
        for piece in had {
            let Captured::Text { text, .. } = piece else {
                return Err(ModelError::Invariant("a respelling held a block".into()));
            };
            letters.extend(text.chars());
        }
        if letters.len() != pairs.len() {
            return Err(ModelError::Invariant(
                "a respelling lost count of its letters".into(),
            ));
        }
        let stand_ins: Vec<ElementId> = pairs.iter().map(|(_, new)| new.clone()).collect();
        let live = self.live_indexed(&stand_ins)?;
        let mut begin = 0;
        while begin < live.len() {
            let mut end = begin + 1;
            while end < live.len() && live[end].0 == live[end - 1].0 + 1 {
                end += 1;
            }
            let run: String = live[begin..end].iter().map(|&(_, i)| letters[i]).collect();
            self.respell_in_place(live[begin].0, &run)?;
            begin = end;
        }
        Ok(())
    }

    fn plan_move_back(&mut self, moved: &Step) -> Result<MoveBack> {
        let Step::Moved {
            pairs,
            first,
            kept,
            kept_is_copy,
            end,
            parents,
            since,
        } = moved
        else {
            return Ok(MoveBack::default());
        };
        let since = *since;
        let mut plan = MoveBack {
            first: first.clone(),
            kept: kept.clone(),
            kept_is_copy: *kept_is_copy,
            originals: pairs.iter().map(|(old, _)| old.clone()).collect(),
            ..MoveBack::default()
        };
        let Some(first) = first.as_ref().map(|id| self.aliased(id)) else {
            return Ok(plan);
        };
        self.ensure_mirrored();
        let copies: Vec<ElementId> = pairs.iter().map(|(_, new)| new.clone()).collect();
        let live = self.live_positions(&copies)?;
        let lo = self.store.position(&Cursor::after(&first))?;
        let hi = match end {
            Some(end) => self.store.position(&Cursor::after(&self.aliased(end)))?,
            None => self.store.len(),
        };
        let (lo, hi) = match (live.first(), live.last()) {
            (Some(&a), Some(&b)) => (lo.min(a), hi.max(b + 1)),
            _ => (lo, hi),
        };
        if hi <= lo {
            return Ok(plan);
        }
        let ids = self.element_ids(lo..hi);
        let pieces = one_by_one(&self.capture(lo, hi - lo)?);
        if pieces.len() != ids.len() {
            return Err(ModelError::Invariant("a moved region lost count".into()));
        }
        let index: HashMap<ElementId, ElementId> = pairs
            .iter()
            .map(|(old, new)| (self.aliased(new), old.clone()))
            .collect();
        let restore: HashMap<ElementId, &Option<Value>> = parents
            .iter()
            .map(|(id, value)| (self.aliased(id), value))
            .collect();
        let skip = usize::from(!index.contains_key(&first) && ids.first() == Some(&first));
        let mut owner: Option<ElementId> = pairs
            .first()
            .filter(|_| skip == 1)
            .map(|(old, _)| old.clone());
        let mut owners_block: Option<usize> = None;
        let mut from = 0;
        let mut rechained: Option<(Option<Value>, Option<Value>)> = None;
        for (id, mut piece) in ids.into_iter().zip(pieces).skip(skip) {
            if let Captured::Block { marker, .. } = &mut piece {
                let now = marker.get("parents").cloned();
                plan.parents_now.insert(id.clone(), now.clone());
                let back = match restore.get(&id) {
                    Some(back) => {
                        let kept = self.undo.written.key(&id.as_object(), "parents", since);
                        rechained = (!kept).then(|| (now.clone(), (*back).clone()));
                        rechained.as_ref().map(|(_, back)| back.clone())
                    }
                    None => rechained
                        .as_ref()
                        .filter(|(rechained, _)| *rechained == now)
                        .map(|(_, back)| back.clone()),
                };
                match back {
                    Some(Some(value)) => {
                        marker.insert("parents".to_owned(), value);
                    }
                    Some(None) => {
                        marker.remove("parents");
                    }
                    None => {}
                }
            }
            let at = plan.elements.len();
            if let Some(old) = index.get(&id) {
                if owner.as_ref() != Some(old)
                    && let Some(prev) = owner.replace(old.clone())
                {
                    let split = match (&piece, owners_block) {
                        (Captured::Text { .. }, Some(block)) => block + 1,
                        _ => at,
                    };
                    plan.owned.insert(prev, from..split);
                    from = split;
                }
                owners_block = matches!(piece, Captured::Block { .. }).then_some(at);
                plan.paired.insert(id.clone(), old.clone());
            }
            plan.elements.push((id, piece));
        }
        match owner {
            Some(last) => {
                plan.owned.insert(last, from..plan.elements.len());
            }
            None if skip == 1 && plan.kept.is_some() => plan.unowned = true,
            None => plan.elements.clear(),
        }
        Ok(plan)
    }

    fn move_back_done(
        &mut self,
        plan: &MoveBack,
        moved_back: &HashMap<ElementId, ElementId>,
    ) -> Result<()> {
        let mut put_back = HashMap::new();
        if plan.unowned
            && let Some(kept) = plan.kept.as_ref().map(|id| self.aliased(id))
            && let Some(at) = self.live_position(&kept)?
        {
            let mut content = Vec::new();
            for (_, piece) in &plan.elements {
                push_piece(&mut content, piece);
            }
            let fresh = self.reinsert(at + 1, &content)?;
            put_back.extend(plan.elements.iter().map(|(now, _)| now.clone()).zip(fresh));
        }
        let pairs: Vec<(ElementId, ElementId)> = plan
            .elements
            .iter()
            .filter_map(|(now, _)| {
                let fresh = moved_back.get(now).or_else(|| put_back.get(now))?;
                Some((now.clone(), fresh.clone()))
            })
            .collect();
        let Some((_, last)) = pairs.last().cloned() else {
            return Ok(());
        };
        let parents = pairs
            .iter()
            .filter_map(|(now, fresh)| Some((fresh.clone(), plan.parents_now.get(now)?.clone())))
            .collect();
        let first = match &plan.kept {
            Some(kept) => Some(kept.clone()),
            None => pairs.first().map(|(_, fresh)| fresh.clone()),
        };
        let written: Vec<ElementId> = pairs.iter().map(|(now, _)| now.clone()).collect();
        let step = self.journal.len();
        self.journal.push(Step::Moved {
            first,
            kept: plan.kept.as_ref().and(plan.first.clone()),
            kept_is_copy: plan.kept.is_some() && !plan.kept_is_copy,
            pairs,
            end: None,
            parents,
            since: self.undo.written.epoch,
        });
        let mut positions = self.live_positions(&written)?;
        positions.retain(|&at| at > 0);
        self.delete_runs(&positions)?;
        let after = match self.live_position(&last)? {
            Some(at) => self.element_at(at + 1),
            None => None,
        };
        if let Some(Step::Moved { end, .. }) = self.journal.get_mut(step) {
            *end = after;
        }
        Ok(())
    }

    fn opens_a_block(&mut self, start: usize, before: Option<&ElementId>) -> bool {
        self.ensure_mirrored();
        let Some(before) = before else {
            return false;
        };
        start > 0
            && self.cache.is_block_start(start - 1)
            && self.element_at(start - 1) == Some(self.aliased(before))
    }

    fn block_boundary_from(&mut self, pos: usize) -> usize {
        self.ensure_mirrored();
        if pos >= self.store.len() || self.cache.is_block_start(pos) {
            return pos;
        }
        self.cache
            .block_info(self.cache.block_index_at(pos))
            .range
            .end
    }

    fn delete_runs(&mut self, positions: &[usize]) -> Result<()> {
        let mut end = positions.len();
        while end > 0 {
            let mut begin = end - 1;
            while begin > 0 && positions[begin - 1] + 1 == positions[begin] {
                begin -= 1;
            }
            self.p_delete(positions[begin], end - begin)?;
            end = begin;
        }
        Ok(())
    }

    fn reinsert_around_survivors(
        &mut self,
        ids: &[ElementId],
        content: &[Captured],
        gap: std::ops::RangeInclusive<usize>,
        otherwise: usize,
    ) -> Result<Vec<ElementId>> {
        let pieces = one_by_one(content);
        let runs = (pieces.len() == ids.len())
            .then(|| self.runs_by_survivor(ids))
            .flatten()
            .unwrap_or_default();
        let ordered = runs.windows(2).all(|pair| pair[0].1 < pair[1].1);
        if runs.len() < 2 || !ordered || !runs.iter().all(|(_, at)| gap.contains(at)) {
            return self.reinsert(otherwise, content);
        }
        let mut fresh = Vec::with_capacity(ids.len());
        for (k, &(first, at)) in runs.iter().enumerate().rev() {
            let end = runs.get(k + 1).map_or(pieces.len(), |&(next, _)| next);
            let mut run = Vec::new();
            for piece in &pieces[first..end] {
                push_piece(&mut run, piece);
            }
            let mut written = self.reinsert(at, &run)?;
            written.append(&mut fresh);
            fresh = written;
        }
        Ok(fresh)
    }

    fn place_of_gone(&self, id: &ElementId) -> Option<usize> {
        let stored = self.store.position(&Cursor::after(id)).ok()?;
        Some(stored + usize::from(self.owes_leading_block()))
    }

    fn runs_by_survivor(&self, ids: &[ElementId]) -> Option<Vec<(usize, usize)>> {
        let last = ids.len().checked_sub(1)?;
        let mut runs = Vec::new();
        let ends = (
            (0, self.place_of_gone(&ids[0])?),
            (last, self.place_of_gone(&ids[last])?),
        );
        self.split_by_survivor(ids, ends, &mut runs)?;
        Some(runs)
    }

    fn split_by_survivor(
        &self,
        ids: &[ElementId],
        ((first, at_first), (last, at_last)): ((usize, usize), (usize, usize)),
        runs: &mut Vec<(usize, usize)>,
    ) -> Option<()> {
        let push = |runs: &mut Vec<(usize, usize)>, index: usize, at: usize| {
            if runs.last().is_none_or(|&(_, was)| was != at) {
                runs.push((index, at));
            }
        };
        if at_first == at_last {
            push(runs, first, at_first);
            return Some(());
        }
        if last <= first + 1 {
            push(runs, first, at_first);
            push(runs, last, at_last);
            return Some(());
        }
        let mid = first + (last - first) / 2;
        let at_mid = self.place_of_gone(&ids[mid])?;
        self.split_by_survivor(ids, ((first, at_first), (mid, at_mid)), runs)?;
        self.split_by_survivor(ids, ((mid, at_mid), (last, at_last)), runs)
    }

    fn creations_built_on(&self, steps: &[Step]) -> HashSet<(ObjectId, String)> {
        let mut built_on = HashSet::new();
        let mut marked: HashMap<&str, (u64, Vec<ElementId>)> = HashMap::new();
        for step in steps {
            let Step::Mark {
                name, old, since, ..
            } = step
            else {
                continue;
            };
            if !self.is_instance_mark_name(name) {
                continue;
            }
            let (at, ids) = marked.entry(name.as_str()).or_insert((*since, Vec::new()));
            *at = (*at).min(*since);
            for (marked_ids, was) in old {
                if was.is_none() {
                    ids.extend(marked_ids.iter().cloned());
                }
            }
        }
        let mut roots: Option<Vec<ObjectId>> = None;
        for step in steps {
            let Step::Put {
                obj,
                key,
                old: None,
                since,
                ..
            } = step
            else {
                continue;
            };
            if !self.is_instance_mark_name(key) {
                continue;
            }
            let now = self.aliased_object(obj);
            if !roots
                .get_or_insert_with(|| self.object_roots())
                .contains(&now)
            {
                continue;
            }
            let last = steps.iter().rev().find(|step| match step {
                Step::Put { obj: o, key: k, .. } | Step::DeleteKey { obj: o, key: k, .. } => {
                    o == obj && k == key
                }
                _ => false,
            });
            let payload_built_on = match last {
                Some(Step::Put {
                    wrote, tree, since, ..
                }) => {
                    !self.payload_still_as_written(&now, key, wrote.as_ref(), tree.as_ref(), *since)
                }
                Some(Step::DeleteKey { since, .. }) => !self.still_holds(&now, key, None, *since),
                _ => false,
            };
            let (marked_at, ids) = marked
                .get(key.as_str())
                .map_or((*since, &[][..]), |(at, ids)| (*at, ids.as_slice()));
            let extent_built_on = self.undo.written.extent(key, marked_at)
                && (self.marked_text(key) != self.unmoved_text(key, ids, marked_at)
                    || self.marked_markers(key) != self.live_markers(ids));
            if payload_built_on || extent_built_on {
                built_on.insert((obj.clone(), key.clone()));
            }
        }
        built_on
    }

    fn payload_still_as_written(
        &self,
        obj: &ObjectId,
        key: &str,
        wrote: Option<&Entry>,
        tree: Option<&Value>,
        since: u64,
    ) -> bool {
        let now = self.store.get(obj, At::Key(key));
        match (&now, wrote) {
            (Some(Entry::Object(id, _)), Some(Entry::Object(wrote, _)))
                if *id == *wrote || *id == self.aliased_object(wrote) =>
            {
                !self.undo.written.inside(id, since)
                    || tree.is_some_and(|tree| {
                        now.as_ref()
                            .and_then(|entry| crate::store::read::value_of(&*self.store, entry))
                            .as_ref()
                            == Some(tree)
                    })
            }
            _ => self.still_holds(obj, key, wrote, since),
        }
    }

    fn marked_text(&self, name: &str) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let Some(extent) = self.cache.stored_extent(name, &self.schema) else {
            return out;
        };
        let mut at = extent.start;
        for piece in self.cache.slice(extent) {
            match piece {
                Piece::Block(_) => at += 1,
                Piece::Text(run) => {
                    let n = run.len();
                    if self.marks_of(&run.marks()).iter().any(|(k, _)| k == name) {
                        out.extend(at..at + n);
                    }
                    at += n;
                }
            }
        }
        out
    }

    fn live_text(&self, ids: &[ElementId]) -> BTreeSet<usize> {
        self.live_positions(ids)
            .unwrap_or_default()
            .into_iter()
            .filter(|&at| !self.cache.is_block_start(at))
            .collect()
    }

    fn unmoved_text(&self, name: &str, ids: &[ElementId], since: u64) -> BTreeSet<usize> {
        let mut out = self.live_text(ids);
        for id in self.undo.written.arrived_marked_since(name, since) {
            if let Ok(Some(at)) = self.live_position(&self.aliased(id))
                && !self.cache.is_block_start(at)
            {
                out.insert(at);
            }
        }
        out
    }

    fn marked_markers(&self, name: &str) -> BTreeSet<usize> {
        (0..self.cache.block_count())
            .map(|b| self.cache.block_start(b))
            .filter(|&at| self.store.marks_at(at).contains_key(name))
            .collect()
    }

    fn live_markers(&self, ids: &[ElementId]) -> BTreeSet<usize> {
        self.live_positions(ids)
            .unwrap_or_default()
            .into_iter()
            .filter(|&at| self.cache.is_block_start(at))
            .collect()
    }

    fn is_inside(&self, obj: &ObjectId, objects: &HashSet<ObjectId>) -> bool {
        !objects.is_empty()
            && (objects.contains(obj)
                || self
                    .store
                    .path_of(obj)
                    .is_some_and(|path| path.iter().any(|(above, _)| objects.contains(above))))
    }

    fn creates_annotation(&self, obj: &ObjectId, key: &str) -> bool {
        self.is_instance_mark_name(key) && self.object_roots().contains(obj)
    }

    fn remove_created_annotation(
        &mut self,
        obj: &ObjectId,
        key: &str,
        made_its_mark: bool,
    ) -> Result<()> {
        if self.store.get(obj, At::Key(key)).is_some() {
            self.p_delete_key(obj, key)?;
        }
        if !made_its_mark {
            return Ok(());
        }
        self.ensure_mirrored();
        if let Some(extent) = self.cache.stored_extent(key, &self.schema) {
            self.p_mark(extent, key, None)?;
        }
        Ok(())
    }

    fn restore_key(
        &mut self,
        obj: &ObjectId,
        key: &str,
        (wrote, since): (Option<&Entry>, u64),
        old: Option<&Value>,
        old_ids: Option<&IdTree>,
    ) -> Result<()> {
        if !self.still_holds(obj, key, wrote, since) {
            return Ok(());
        }
        self.put_back_key(obj, key, old, old_ids)
    }

    fn put_back_key(
        &mut self,
        obj: &ObjectId,
        key: &str,
        old: Option<&Value>,
        old_ids: Option<&IdTree>,
    ) -> Result<()> {
        match old {
            None => self.p_delete_key(obj, key),
            Some(Value::Scalar(Scalar::Str(s))) if self.is_saved_range(obj, key) => {
                self.put_restored_saved_value(obj, key, s)
            }
            Some(Value::Scalar(s)) => self.p_put(obj, key, s.clone()),
            Some(value) => {
                let copy = self.p_put_object(obj, key, value)?;
                if let Some(old_ids) = old_ids {
                    self.alias_tree(old_ids, &copy);
                }
                Ok(())
            }
        }
    }

    fn kind_marker(&self, obj: &ObjectId, key: &str) -> Option<ObjectId> {
        let path = self.store.path_of(obj)?;
        let (parent, prop) = path.last()?;
        if *parent == self.content {
            return matches!(key, "type" | "attrs").then(|| obj.clone());
        }
        let (grandparent, _) = path.len().checked_sub(2).map(|i| &path[i])?;
        (*grandparent == self.content && matches!(prop, PathKey::Key(k) if k == "attrs"))
            .then(|| parent.clone())
    }

    fn kind_still_holds(
        &self,
        marker: &ObjectId,
        unit: &[usize],
        steps: &[Step],
        decided: &mut HashMap<ObjectId, bool>,
    ) -> bool {
        if let Some(&holds) = decided.get(marker) {
            return holds;
        }
        let mut checked: HashSet<(ObjectId, &str)> = HashSet::new();
        let mut since = u64::MAX;
        let mut holds = true;
        for &k in unit.iter().rev() {
            let (obj, key, wrote, at) = match &steps[k] {
                Step::Put {
                    obj,
                    key,
                    wrote,
                    since,
                    ..
                } => (obj, key.as_str(), wrote.as_ref(), *since),
                Step::DeleteKey {
                    obj, key, since, ..
                } => (obj, key.as_str(), None, *since),
                _ => continue,
            };
            since = since.min(at);
            let obj = self.aliased_object(obj);
            if checked.insert((obj.clone(), key)) && !self.still_holds(&obj, key, wrote, at) {
                holds = false;
            }
        }
        let now = self.aliased_object(marker);
        let written = &self.undo.written;
        holds = holds
            && !written.key(&now, "type", since)
            && !written.key(&now, "attrs", since)
            && match self.store.get(&now, At::Key("attrs")) {
                Some(Entry::Object(attrs, _)) => !written.inside(&attrs, since),
                _ => true,
            };
        decided.insert(marker.clone(), holds);
        holds
    }

    fn still_holds(&self, obj: &ObjectId, key: &str, wrote: Option<&Entry>, since: u64) -> bool {
        if self.undo.written.key(obj, key, since) {
            return false;
        }
        match (self.store.get(obj, At::Key(key)), wrote) {
            (None, None) => true,
            (Some(Entry::Scalar(now)), Some(Entry::Scalar(wrote))) => {
                now == *wrote || self.same_saved_range(obj, key, &now, wrote)
            }
            (Some(Entry::Object(now, _)), Some(Entry::Object(wrote, _))) => {
                (now == *wrote || now == self.aliased_object(wrote))
                    && !self.undo.written.inside(&now, since)
            }
            _ => false,
        }
    }

    fn is_saved_range(&self, obj: &ObjectId, key: &str) -> bool {
        is_saved_range_key(key) && self.object_roots().contains(obj)
    }

    fn same_saved_range(&self, obj: &ObjectId, key: &str, now: &Scalar, wrote: &Scalar) -> bool {
        let (Scalar::Str(now), Scalar::Str(wrote)) = (now, wrote) else {
            return false;
        };
        self.is_saved_range(obj, key)
            && self.current_saved_value(wrote).is_some()
            && self.current_saved_value(wrote) == self.kept_saved_value(key, now)
    }

    pub(crate) fn note_merged_writes(&mut self, patches: &[Patch]) {
        let at = self.undo.written.epoch + 1;
        for patch in patches {
            if matches!(patch.action, PatchAction::Reset) {
                self.undo.written.everything = at;
                continue;
            }
            let key = match &patch.action {
                PatchAction::PutMap { key, .. }
                | PatchAction::DeleteMap { key }
                | PatchAction::Conflict { key } => Some(key.as_str()),
                PatchAction::Mark { ranges } => {
                    for (_, name, _) in ranges {
                        self.undo.written.extents.insert(name.clone(), at);
                    }
                    None
                }
                _ => None,
            };
            let objects = patch.path.iter().map(|(obj, _)| obj);
            self.note_written(&patch.obj, key, objects, at);
        }
        self.note_letters_arrived_marked(patches, at);
        self.settle_written(at);
    }

    fn note_letters_arrived_marked(&mut self, patches: &[Patch], at: u64) {
        let marked_names = |marks: &crate::store::MarkSet| -> Vec<String> {
            marks
                .iter()
                .filter(|(name, value)| !value.is_null() && self.is_instance_mark_name(name))
                .map(|(name, _)| name.clone())
                .collect()
        };
        let carries = |patch: &Patch| {
            patch.obj == self.content
                && matches!(&patch.action, PatchAction::SpliceText { marks, .. } if !marked_names(marks).is_empty())
        };
        let Some(first) = patches.iter().position(carries) else {
            return;
        };
        let mut arrived: Vec<(usize, String)> = Vec::new();
        let shift = |arrived: &mut Vec<(usize, String)>, from: usize, by: usize| {
            for (at, _) in arrived.iter_mut().filter(|(at, _)| *at >= from) {
                *at += by;
            }
        };
        for patch in patches[first..].iter().filter(|p| p.obj == self.content) {
            match &patch.action {
                PatchAction::SpliceText { index, text, marks } => {
                    let n = text.chars().count();
                    shift(&mut arrived, *index, n);
                    for name in marked_names(marks) {
                        arrived.extend((*index..*index + n).map(|at| (at, name.clone())));
                    }
                }
                PatchAction::Insert { index, values } => shift(&mut arrived, *index, values.len()),
                PatchAction::DeleteSeq { index, len } => {
                    arrived.retain(|(at, _)| !(*index..*index + *len).contains(at));
                    for (at, _) in arrived.iter_mut().filter(|(at, _)| *at >= *index + *len) {
                        *at -= *len;
                    }
                }
                _ => {}
            }
        }
        for (pos, name) in arrived {
            if let Some(id) = self.element_at(pos) {
                self.undo
                    .written
                    .arrived_marked
                    .entry(name)
                    .or_default()
                    .push((at, id));
            }
        }
    }

    pub(crate) fn note_everything_written(&mut self) {
        let at = self.undo.written.epoch + 1;
        self.undo.written.everything = at;
        self.settle_written(at);
    }

    fn note_unrecorded_writes(&mut self, steps: &[Step]) {
        let at = self.undo.written.epoch + 1;
        for step in steps {
            let (obj, key) = match step {
                Step::Put { obj, key, .. } | Step::DeleteKey { obj, key, .. } => {
                    (obj, Some(key.as_str()))
                }
                Step::ListInsert { obj, .. }
                | Step::ListDelete { obj, .. }
                | Step::TextInsert { text: obj, .. }
                | Step::TextDelete { text: obj, .. } => (obj, None),
                Step::Mark { name, .. } => {
                    self.undo.written.extents.insert(name.clone(), at);
                    continue;
                }
                _ => continue,
            };
            let path = self.store.path_of(obj).unwrap_or_default();
            self.note_written(obj, key, path.iter().map(|(obj, _)| obj), at);
        }
        self.settle_written(at);
    }

    fn note_written<'a>(
        &mut self,
        obj: &ObjectId,
        key: Option<&str>,
        above: impl Iterator<Item = &'a ObjectId>,
        at: u64,
    ) {
        let written = &mut self.undo.written;
        if let Some(key) = key {
            written.keys.insert((obj.clone(), key.to_owned()), at);
        }
        written.inside.insert(obj.clone(), at);
        for obj in above {
            written.inside.insert(obj.clone(), at);
        }
    }

    fn settle_written(&mut self, at: u64) {
        self.undo.written.epoch = at;
        let held = self.undo.written.held();
        if held < self.undo.written.prune_at.max(WRITTEN_PRUNE_MIN) {
            return;
        }
        let floor = self
            .undo
            .undo
            .iter()
            .chain(&self.undo.redo)
            .flat_map(|entry| &entry.steps)
            .filter_map(|step| match step {
                Step::Put { since, .. }
                | Step::DeleteKey { since, .. }
                | Step::Mark { since, .. }
                | Step::Moved { since, .. } => Some(*since),
                _ => None,
            })
            .min();
        let written = &mut self.undo.written;
        match floor {
            Some(floor) => {
                written.keys.retain(|_, at| *at > floor);
                written.inside.retain(|_, at| *at > floor);
                written.extents.retain(|_, at| *at > floor);
                written.arrived_marked.retain(|_, ids| {
                    ids.retain(|(at, _)| *at > floor);
                    !ids.is_empty()
                });
            }
            None => {
                written.keys.clear();
                written.inside.clear();
                written.extents.clear();
                written.arrived_marked.clear();
            }
        }
        written.prune_at = 2 * written.held();
    }

    fn restore_marks(&mut self, range: Range, wanted: &[(String, Scalar)]) -> Result<()> {
        let current: BTreeMap<String, Scalar> = self
            .cache
            .marks_at(range.start)
            .map(|marks| self.marks_of(&marks).into_iter().collect())
            .unwrap_or_default();
        let wanted: BTreeMap<&str, &Scalar> = wanted.iter().map(|(k, v)| (k.as_str(), v)).collect();
        for name in current.keys() {
            if !wanted.contains_key(name.as_str()) {
                self.p_mark(range, name, None)?;
            }
        }
        for (name, value) in wanted {
            if current.get(name) != Some(value) {
                self.p_mark(range, name, Some(value.clone()))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_of_keys_written_since_keeps_only_what_an_entry_can_ask_about() {
        let mut d = crate::model::testing::fresh();
        let put = |d: &mut Document, key: &str, value: &str| {
            d.unrecorded(|d| d.object_put(&["card", key], value))
                .unwrap();
        };
        let held = |d: &Document| d.undo.written.held();
        d.unrecorded(|d| d.create_object("card")).unwrap();
        for k in 0..3 * WRITTEN_PRUNE_MIN {
            put(&mut d, &format!("before-{k}"), "x");
        }
        assert!(held(&d) < WRITTEN_PRUNE_MIN, "no entry asks, so it forgets");

        d.object_put(&["card", "title"], "mine").unwrap();
        put(&mut d, "title", "theirs");
        put(&mut d, "title", "mine");
        for k in 0..3 * WRITTEN_PRUNE_MIN {
            put(&mut d, &format!("after-{k}"), "x");
        }
        assert!(
            held(&d) > 3 * WRITTEN_PRUNE_MIN,
            "the entry asks about these"
        );
        assert!(d.undo().unwrap());
        let title = d.object_get(&["card", "title"]);
        assert_eq!(
            title.and_then(|v| v.as_str().map(str::to_owned)).as_deref(),
            Some("mine")
        );
    }

    fn two_entries() -> Document {
        let mut d = crate::model::testing::fresh();
        d.insert(1, "one").unwrap();
        d.close_history();
        d.insert(4, " two").unwrap();
        assert_eq!(d.undo_depth(), 2);
        d
    }

    #[test]
    fn a_failed_undo_or_redo_keeps_the_entry_it_could_not_apply() {
        let mut d = two_entries();
        d.undo.fail_inversion = true;
        assert!(matches!(d.undo(), Err(ModelError::Invariant(_))));
        assert_eq!(d.undo_depth(), 2, "the entry is still undoable");
        assert_eq!(d.redo_depth(), 0, "and nothing became redoable");
        assert_eq!(d.text(), "\u{fffc}one two");
        d.verify_cache().unwrap();

        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}one");
        assert_eq!((d.undo_depth(), d.redo_depth()), (1, 1));

        d.undo.fail_inversion = true;
        assert!(matches!(d.redo(), Err(ModelError::Invariant(_))));
        assert_eq!(d.redo_depth(), 1, "the entry is still redoable");
        assert_eq!(d.undo_depth(), 1);
        assert!(d.redo().unwrap());
        assert_eq!(d.text(), "\u{fffc}one two");
    }

    #[test]
    fn a_failed_cancel_closes_the_group_and_leaves_its_edit_undoable_alone() {
        let mut d = crate::model::testing::fresh();
        d.set_time_ms(1000);
        d.insert(1, "one").unwrap();
        d.begin_undo_group();
        d.insert(4, " two").unwrap();

        d.undo.fail_inversion = true;
        assert!(matches!(
            d.cancel_undo_group(),
            Err(ModelError::Invariant(_))
        ));
        assert!(!d.in_undo_group(), "the group closed all the same");
        assert_eq!(d.text(), "\u{fffc}one two", "nothing was rolled back");
        d.verify_cache().unwrap();
        assert_eq!(
            d.undo_depth(),
            2,
            "what the group did is an entry of its own, though it touched the typing"
        );
        d.insert(8, "!").unwrap();
        assert_eq!(d.undo_depth(), 3);

        assert!(d.undo().unwrap());
        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}one", "Undo takes the group's edit back");
    }

    #[test]
    fn a_failed_cancel_of_a_nested_level_closes_it_and_keeps_its_steps() {
        let mut d = crate::model::testing::fresh();
        d.insert(1, "one").unwrap();
        d.close_history();
        d.begin_undo_group();
        d.insert(4, " two").unwrap();
        d.begin_undo_group();
        d.insert(8, " three").unwrap();

        d.undo.fail_inversion = true;
        assert!(matches!(
            d.cancel_undo_group(),
            Err(ModelError::Invariant(_))
        ));
        assert_eq!(d.undo_group_depth(), 1, "the level closed");
        assert_eq!(d.text(), "\u{fffc}one two three");
        d.verify_cache().unwrap();

        assert!(d.cancel_undo_group().unwrap());
        assert_eq!(d.text(), "\u{fffc}one");
        assert!(!d.in_undo_group());
        assert_eq!(d.undo_depth(), 1);
    }

    fn left(d: &Document) -> Option<(usize, usize)> {
        d.undo.prev.as_ref().and_then(|prev| prev.range)
    }

    #[test]
    fn a_marker_write_maps_its_own_token_or_the_wrappers_in_front_of_it() {
        use crate::model::schema::builtin;
        let mut d = crate::model::testing::fresh();
        d.insert(1, "ab").unwrap();
        d.split_block(3, Block::new(builtin::PARAGRAPH)).unwrap();
        assert_eq!(left(&d), Some((3, 4)), "a marker inserted at 3");
        d.insert(4, "cd").unwrap();
        assert_eq!(left(&d), Some((4, 6)));

        d.set_block_type(1, Block::new(builtin::HEADING).with_attr("level", 1u8))
            .unwrap();
        assert_eq!(left(&d), Some((3, 4)));
        d.set_block_type(
            1,
            Block::new(builtin::HEADING)
                .with_attr("level", 1u8)
                .within(builtin::BLOCKQUOTE),
        )
        .unwrap();
        assert_eq!(left(&d), Some((3, 3)));
        d.set_block_type(1, Block::new(builtin::PARAGRAPH)).unwrap();
        assert_eq!(left(&d), Some((3, 4)));
        d.set_block_type(1, Block::new(builtin::BULLET_ITEM))
            .unwrap();
        assert_eq!(left(&d), Some((3, 3)));
        d.set_block_type(0, Block::new(builtin::HEADING).with_attr("level", 2u8))
            .unwrap();
        assert_eq!(left(&d), Some((0, 1)));
        d.set_mark(
            Range::new(1, 3),
            &crate::model::Mark::flag(builtin::BOLD),
            true,
        )
        .unwrap();
        assert_eq!(left(&d), None);
    }

    #[test]
    fn changes_group_by_time_and_adjacency_and_not_by_kind() {
        let mut d = crate::model::testing::fresh();
        d.set_time_ms(1000);
        d.insert(1, "abc").unwrap();
        d.delete(3..4).unwrap();
        d.insert(3, "x").unwrap();
        assert_eq!(d.undo_depth(), 1, "typing, deleting, typing, adjacent");
        d.insert(1, "y").unwrap();
        assert_eq!(d.undo_depth(), 2);
        d.set_time_ms(1501);
        d.insert(2, "z").unwrap();
        assert_eq!(d.undo_depth(), 3);
        d.set_time_ms(2001);
        d.insert(3, "w").unwrap();
        assert_eq!(d.undo_depth(), 3);
        d.close_history();
        d.insert(4, "v").unwrap();
        assert_eq!(d.undo_depth(), 4);
        assert!(d.undo().unwrap());
        d.insert(4, "u").unwrap();
        assert_eq!(d.undo_depth(), 4);
        assert_eq!(d.redo_depth(), 0);
    }

    fn mark_steps(entry: &UndoEntry) -> Vec<usize> {
        entry
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Mark { old, .. } => Some(old.len()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_mark_over_many_blocks_is_one_store_call_to_undo_and_one_to_redo() {
        use crate::model::schema::builtin;
        let mut d = crate::model::testing::fresh();
        d.insert(1, "para text").unwrap();
        for _ in 0..50 {
            let end = d.len();
            d.split_block(end, crate::model::BlockType::Paragraph)
                .unwrap();
            d.insert(end + 1, "para text").unwrap();
        }
        d.close_history();
        let bold = crate::model::Mark::flag(builtin::BOLD);
        d.set_mark(Range::new(1, d.len()), &bold, true).unwrap();
        assert_eq!(
            mark_steps(d.undo.undo.last().unwrap()),
            [1],
            "what the bold replaced is one stretch, markers and all"
        );
        assert!(d.undo().unwrap());
        assert_eq!(mark_steps(d.undo.redo.last().unwrap()), [1]);
        assert!(d.redo().unwrap());
        assert_eq!(mark_steps(d.undo.undo.last().unwrap()), [1]);
        d.verify_cache().unwrap();
        assert!(d.undo().unwrap());
        d.set_mark(Range::new(1, 40), &bold, true).unwrap();
        d.close_history();
        d.set_mark(Range::new(1, d.len()), &bold, false).unwrap();
        assert_eq!(
            mark_steps(d.undo.undo.last().unwrap()),
            [1],
            "only the bold stretch changed"
        );
    }

    #[test]
    fn undo_and_redo_of_a_large_edit_keep_the_alias_map_bounded() {
        let mut d = crate::model::testing::fresh();
        d.set_history_depth(1);
        let text = "lorem ipsum ".repeat(100);
        d.insert(1, &text).unwrap();
        for _ in 0..30 {
            assert!(d.undo().unwrap());
            assert!(d.redo().unwrap());
        }
        let n = text.chars().count();
        assert!(
            d.undo.aliases.len() <= ALIAS_PRUNE_MIN + n,
            "{} aliases",
            d.undo.aliases.len()
        );
        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}");
        assert!(d.redo().unwrap());
        assert_eq!(d.text(), format!("\u{fffc}{text}"));
        d.verify_cache().unwrap();
    }

    #[test]
    fn pruned_aliases_still_lead_older_entries_to_the_copies() {
        let mut d = crate::model::testing::fresh();
        d.insert(1, "abc").unwrap();
        d.close_history();
        d.delete(Range::new(1, 4)).unwrap();
        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}abc");
        d.close_history();
        let text = "x".repeat(1000);
        d.insert(4, &text).unwrap();
        for _ in 0..20 {
            assert!(d.undo().unwrap());
            assert!(d.redo().unwrap());
        }
        assert!(d.undo.aliases.len() <= ALIAS_PRUNE_MIN + 1000);
        assert!(d.undo().unwrap());
        assert!(d.undo().unwrap(), "the typing of abc, through its copies");
        assert_eq!(d.text(), "\u{fffc}");
        d.verify_cache().unwrap();
    }

    #[test]
    fn the_history_is_cut_back_to_its_depth_twenty_past_it() {
        let mut d = crate::model::testing::fresh();
        d.set_history_depth(3);
        for i in 0..23 {
            d.close_history();
            d.insert(1 + i, "a").unwrap();
        }
        assert_eq!(d.undo_depth(), 23, "twenty past the depth is kept");
        d.close_history();
        d.insert(24, "a").unwrap();
        assert_eq!(d.undo_depth(), 3, "one more cuts back to the depth");
    }

    #[test]
    fn the_last_transaction_is_inverted_as_a_change_of_its_own() {
        let mut d = crate::model::testing::fresh();
        d.insert(1, "ab").unwrap();
        d.insert(3, "c").unwrap();
        assert_eq!(d.undo_depth(), 1);
        assert!(d.invert_last_transaction().unwrap());
        assert_eq!(d.text(), "\u{fffc}ab");
        assert_eq!(d.undo_depth(), 1, "adjacent: it joins the entry");
        assert!(d.undo().unwrap());
        assert_eq!(d.text(), "\u{fffc}");
        assert!(
            !d.invert_last_transaction().unwrap(),
            "nothing after an undo"
        );
    }
}
