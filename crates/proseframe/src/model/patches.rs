use std::collections::BTreeSet;

use crate::store::{Entry, Kind, ObjectId, Patch, PatchAction, PathKey, Scalar, Value};

use crate::model::blocks::Block;
use crate::model::changes::Touches;
use crate::model::document::{Change, Document, Touched};
use crate::model::instances::InstanceId;
use crate::model::marks::Mark;
use crate::model::range::Range;
use crate::model::spans::{MarkChange, TextRun, Unsupported, shown_exactly};

pub(crate) enum CacheOp {
    InsertText {
        pos: usize,
        run: TextRun,
    },
    Delete {
        pos: usize,
        len: usize,
    },
    InsertBlock {
        pos: usize,
        id: ObjectId,
        block: Block,
    },
    SetBlock {
        block: usize,
        value: Block,
    },
    Mark {
        range: Range,
        name: String,
        value: Option<Scalar>,
    },
}

#[derive(Clone, Default, Debug)]
pub(crate) struct Pending {
    blocks: Option<(usize, usize)>,
    named: BTreeSet<usize>,
    renumbered: bool,
    structure: bool,
    objects_unknown: bool,
    annotations_unknown: bool,
    object_names: BTreeSet<String>,
    marked_instances: BTreeSet<String>,
    touches: Touches,
}

pub(crate) struct Taken {
    pub(crate) change: Change,
    pub(crate) touches: Touches,
    pub(crate) marked_instances: BTreeSet<String>,
}

impl Pending {
    pub(crate) fn is_empty(&self) -> bool {
        self.blocks.is_none()
            && !self.structure
            && !self.objects_unknown
            && !self.annotations_unknown
            && self.object_names.is_empty()
            && self.marked_instances.is_empty()
    }

    pub(crate) fn note_object(&mut self, name: &str) {
        if !self.object_names.contains(name) {
            self.object_names.insert(name.to_owned());
        }
    }

    fn note_objects_unknown(&mut self) {
        self.objects_unknown = true;
    }
}

impl Pending {
    fn block(&mut self, b: usize) {
        self.span(b, b);
    }

    fn span(&mut self, first: usize, last: usize) {
        if !self.renumbered {
            self.named.extend(first..=last);
        }
        self.blocks = Some(match self.blocks {
            None => (first, last),
            Some((lo, hi)) => (lo.min(first), hi.max(last)),
        });
    }

    fn shift_after(&mut self, at: usize, added: isize) {
        if added != 0 {
            self.renumber();
        }
        if let Some((_, hi)) = self.blocks.as_mut()
            && *hi > at
        {
            *hi = hi.saturating_add_signed(added).max(at);
        }
    }

    fn renumber(&mut self) {
        self.renumbered = true;
        self.named.clear();
    }

    fn all(&mut self, count: usize) {
        self.renumber();
        self.span(0, count.saturating_sub(1));
        self.structure = true;
        self.objects_unknown = true;
        self.annotations_unknown = true;
    }

    fn take(&mut self, block_count: usize) -> Option<Taken> {
        let mut pending = std::mem::take(self);
        let objects = if pending.objects_unknown {
            Touched::Unknown
        } else {
            Touched::Named(
                std::mem::take(&mut pending.object_names)
                    .into_iter()
                    .collect(),
            )
        };
        let annotations = if pending.annotations_unknown {
            Touched::Unknown
        } else {
            let mut ids = pending.touches.annotations.clone();
            ids.sort_unstable();
            ids.dedup();
            Touched::Named(ids)
        };
        if pending.blocks.is_none()
            && !pending.structure
            && objects.is_empty()
            && annotations.is_empty()
        {
            return None;
        }
        pending.touches.blocks = (!pending.structure && !pending.renumbered).then(|| {
            let last = block_count.saturating_sub(1);
            let mut named: Vec<usize> = pending.named.iter().map(|&b| b.min(last)).collect();
            named.dedup();
            named
        });
        let change = Change {
            blocks: match pending.blocks {
                Some((lo, hi)) => {
                    let hi = hi.min(block_count.saturating_sub(1));
                    Range::new(lo.min(hi), hi + 1)
                }
                None => Range::new(0, 0),
            },
            structure_changed: pending.structure,
            annotations,
            objects,
            block_count,
        };
        Some(Taken {
            change,
            touches: pending.touches,
            marked_instances: pending.marked_instances,
        })
    }
}

impl Document {
    pub(crate) fn flush_pending(&mut self) {
        let all = std::mem::take(&mut self.payloads_dirty);
        let written = std::mem::take(&mut self.written_payloads);
        let taken = self.pending.take(self.cache.block_count());
        let (change, mut touches, marked_instances) = match taken {
            Some(taken) => (Some(taken.change), taken.touches, taken.marked_instances),
            None => (None, Touches::default(), BTreeSet::new()),
        };
        let held_before: Vec<InstanceId> = if all && change.is_some() {
            self.payloads.keys().cloned().collect()
        } else {
            Vec::new()
        };
        if all {
            self.load_payloads();
        } else if let Some(change) = &change {
            let names: BTreeSet<&String> = change
                .objects
                .named()
                .iter()
                .chain(&marked_instances)
                .collect();
            for name in names {
                if written.iter().any(|(id, _)| id.stored_name() == *name) {
                    continue;
                }
                self.reload_payload(name);
            }
        }
        for (id, payload) in written {
            self.payloads.insert(id, payload);
        }
        if let Some(change) = change {
            self.refresh_tables_for(&change);
            if all {
                touches.annotations.extend(held_before);
                touches.annotations.extend(self.payloads.keys().cloned());
                let names = self.object_names();
                self.name_objects(&mut touches, names);
            } else {
                self.name_objects(&mut touches, change.objects.named().to_vec());
            }
            self.find_moves(&mut touches);
            self.record_change(change, touches);
        }
    }

    fn name_objects(&self, touches: &mut Touches, names: Vec<String>) {
        for name in names {
            match self.schema.instance_of(&name) {
                Some((family, instance, _)) => touches
                    .annotations
                    .push(InstanceId::from_parts(family, instance)),
                None => touches.objects.push(name),
            }
        }
    }

    fn find_moves(&self, touches: &mut Touches) {
        if touches.removed.is_empty() {
            return;
        }
        let removed = std::mem::take(&mut touches.removed);
        for id in removed {
            let target = self.aliased_object(&id);
            if target != id && self.cache.block_by_id(&target).is_some() {
                touches.moved.push((id, target));
                touches.order = true;
            } else {
                touches.removed.push(id);
            }
        }
    }

    pub(crate) fn pending_change(&self) -> Option<Change> {
        self.pending
            .clone()
            .take(self.cache.block_count())
            .map(|taken| taken.change)
    }

    pub(crate) fn discard_pending(&mut self) {
        self.pending = Pending::default();
        self.written_payloads.clear();
    }

    pub(crate) fn mirror(&mut self, op: CacheOp) {
        if self.snapshot.is_none() {
            self.queued.push(op);
        } else {
            self.apply_or_rebuild(op);
        }
    }

    pub(crate) fn ensure_mirrored(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        if self.inserted && self.snapshot.is_none() {
            self.snapshot = Some(self.cache.clone());
        }
        for queued in std::mem::take(&mut self.queued) {
            self.apply_or_rebuild(queued);
        }
    }

    fn apply_or_rebuild(&mut self, op: CacheOp) {
        if self.apply_cache_op(op).is_err() {
            self.rebuild_cache();
        }
    }

    pub(crate) fn apply_queued(&mut self, op: CacheOp) {
        self.apply_or_rebuild(op);
    }

    fn apply_cache_op(&mut self, op: CacheOp) -> std::result::Result<(), Unsupported> {
        match op {
            CacheOp::InsertText { pos, run } => {
                if run.is_empty() {
                    return Ok(());
                }
                self.pending
                    .touches
                    .annotations
                    .extend(run.instances.keys().cloned());
                let b = self.cache.insert_text(pos, run)?;
                self.pending.block(b);
                self.take_cache_touches();
            }
            CacheOp::Delete { pos, len } => {
                let before = self.cache.block_count();
                let (b, removed_markers) = self.cache.delete(pos, len)?;
                let removed = before - self.cache.block_count();
                self.pending.shift_after(b, -(removed as isize));
                self.pending.block(b);
                self.pending.structure |= removed_markers;
                self.take_cache_touches();
            }
            CacheOp::InsertBlock { pos, id, block } => {
                let (first, last) = self.cache.insert_block(pos, id.clone(), block)?;
                self.pending.shift_after(first, 1);
                self.pending.span(first, last);
                self.pending.structure = true;
                self.pending.touches.added.push(id);
                self.take_cache_touches();
            }
            CacheOp::SetBlock { block, value } => {
                self.cache.set_block(block, value);
                self.pending.block(block);
                if let Some(id) = self.cache.block_id(block) {
                    self.pending.touches.formatting.push(id.clone());
                }
            }
            CacheOp::Mark { range, name, value } => {
                if value
                    .as_ref()
                    .is_some_and(|value| !shown_exactly(&name, value, &self.schema))
                {
                    self.cache.note_foreign_mark();
                }
                let instance = self.schema.instance_id_of(&name).map(|id| {
                    let kind = value.as_ref().and_then(|value| {
                        self.schema
                            .instance_of_mark(&name, value)
                            .map(|(_, _, kind)| kind)
                    });
                    (id, kind)
                });
                let change = match instance {
                    Some((id, kind)) => {
                        self.pending.marked_instances.insert(name.clone());
                        self.pending.touches.annotations.push(id.clone());
                        match kind {
                            Some(kind) => MarkChange::AddInstance(id, kind),
                            None => MarkChange::RemoveInstance(id),
                        }
                    }
                    None => match value
                        .as_ref()
                        .and_then(|v| Mark::decode(&name, v, &self.schema))
                    {
                        Some(key) => MarkChange::Format(key),
                        None => MarkChange::Unformat(name),
                    },
                };
                if let Some((first, last)) = self.cache.change_marks(range, &change) {
                    self.pending.span(first, last);
                    if matches!(change, MarkChange::Format(_) | MarkChange::Unformat(_)) {
                        for b in first..=last {
                            if let Some(id) = self.cache.block_id(b) {
                                self.pending.touches.formatting.push(id.clone());
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn mirror_map(&mut self, obj: &ObjectId, key: &str) {
        if self
            .queued
            .iter()
            .any(|op| matches!(op, CacheOp::Delete { .. } | CacheOp::InsertBlock { .. }))
        {
            self.ensure_mirrored();
        }
        if let Some(block) = self.cache.block_by_id(obj) {
            let value = self.block_from_doc(obj);
            self.mirror(CacheOp::SetBlock { block, value });
            return;
        }
        let roots = self.object_roots();
        if roots.iter().any(|root| root == obj) {
            self.pending.note_object(key);
            return;
        }
        let Some(path) = self.store.path_of(obj) else {
            return;
        };
        let Some((parent, _)) = path.last() else {
            return;
        };
        if let Some(block) = self.cache.block_by_id(parent) {
            let value = self.block_from_doc(parent);
            self.mirror(CacheOp::SetBlock { block, value });
        } else if !roots.is_empty()
            && let Some(name) = object_name_in(&roots, &path)
        {
            self.pending.note_object(&name);
        }
    }

    fn patch_in_objects(&self, patch: &Patch) -> Option<Option<String>> {
        for root in self.object_roots() {
            if patch.obj == root {
                return Some(match &patch.action {
                    PatchAction::PutMap { key, .. }
                    | PatchAction::DeleteMap { key }
                    | PatchAction::Conflict { key } => Some(key.clone()),
                    _ => None,
                });
            }
            if let Some((_, prop)) = patch.path.iter().find(|(obj, _)| *obj == root) {
                return Some(match prop {
                    PathKey::Key(key) => Some(key.clone()),
                    PathKey::Index(_) => None,
                });
            }
        }
        None
    }

    pub(crate) fn block_from_doc(&self, marker: &ObjectId) -> Block {
        match self.store.hydrate(marker) {
            Ok(Value::Map(map)) => self.schema.read_block(Block::from_map(&map)),
            _ => Block::new(self.schema.default_block_name()),
        }
    }

    pub(crate) fn apply_patches(
        &mut self,
        patches: &[Patch],
    ) -> std::result::Result<(), Unsupported> {
        for patch in patches {
            if matches!(patch.action, PatchAction::Reset) {
                return Err(Unsupported);
            }
            if patch.obj == self.content {
                self.apply_content_patch(&patch.action)?;
            } else if let Some(name) = self.patch_in_objects(patch) {
                match name {
                    Some(name) => self.pending.note_object(&name),
                    None => {
                        self.pending.note_objects_unknown();
                        self.payloads_dirty = true;
                    }
                }
            } else if patch.obj == self.meta || patch.obj.is_root() {
            } else if let Some((parent, _)) = patch.path.last() {
                if *parent == self.content {
                    let block = self.cache.block_by_id(&patch.obj).ok_or(Unsupported)?;
                    let value = self.block_from_doc(&patch.obj);
                    self.apply_cache_op(CacheOp::SetBlock { block, value })?;
                } else if let Some((marker, block)) = patch
                    .path
                    .iter()
                    .find_map(|(o, _)| self.cache.block_by_id(o).map(|b| (o.clone(), b)))
                {
                    let value = self.block_from_doc(&marker);
                    self.apply_cache_op(CacheOp::SetBlock { block, value })?;
                } else if patch.path.iter().any(|(o, _)| *o == self.meta) {
                } else {
                    return Err(Unsupported);
                }
            } else {
                return Err(Unsupported);
            }
        }
        Ok(())
    }

    fn apply_content_patch(
        &mut self,
        action: &PatchAction,
    ) -> std::result::Result<(), Unsupported> {
        match action {
            PatchAction::SpliceText { index, text, marks } => {
                if marks
                    .iter()
                    .any(|(name, value)| !shown_exactly(name, value, &self.schema))
                {
                    self.cache.note_foreign_mark();
                }
                let run = TextRun::from_markset(text.clone(), marks, &self.schema);
                self.apply_cache_op(CacheOp::InsertText { pos: *index, run })
            }
            PatchAction::DeleteSeq { index, len } => self.apply_cache_op(CacheOp::Delete {
                pos: *index,
                len: *len,
            }),
            PatchAction::Insert { index, values } => {
                for (k, (entry, _)) in values.iter().enumerate() {
                    match entry {
                        Entry::Object(id, Kind::Map) => {
                            self.apply_cache_op(CacheOp::InsertBlock {
                                pos: index + k,
                                id: id.clone(),
                                block: Block::new(self.schema.default_block_name()),
                            })?;
                        }
                        _ => return Err(Unsupported),
                    }
                }
                Ok(())
            }
            PatchAction::Mark { ranges } => {
                for (range, name, value) in ranges {
                    let value = value.clone().filter(|v| !v.is_null());
                    self.apply_cache_op(CacheOp::Mark {
                        range: Range::new(range.start, range.end),
                        name: name.clone(),
                        value,
                    })?;
                }
                Ok(())
            }
            _ => Err(Unsupported),
        }
    }

    pub(crate) fn reread_after_abandon(&mut self) {
        self.reread_cache();
        self.load_payloads();
        self.payloads_dirty = false;
        self.invalidate_tables();
    }

    pub(crate) fn rebuild_cache(&mut self) {
        self.take_cache_touches();
        let old = self.reread_cache();
        let touches = self.cache.touches_since(&old);
        self.pending.touches.absorb(touches);
        self.payloads_dirty = true;
        self.pending.all(self.cache.block_count());
    }

    fn reread_cache(&mut self) -> crate::model::spans::SpanCache {
        let mut fresh = crate::model::spans::SpanCache::rebuild(self.store.as_ref(), &self.schema)
            .expect("document keeps its shape");
        fresh.keep_revisions(&self.cache);
        std::mem::replace(&mut self.cache, fresh)
    }

    fn take_cache_touches(&mut self) {
        let touches = self.cache.take_touches();
        if !touches.is_empty() {
            self.pending.touches.absorb(touches);
        }
    }
}

fn object_name_in(roots: &[ObjectId], path: &[(ObjectId, PathKey)]) -> Option<String> {
    path.iter()
        .find(|(obj, _)| roots.contains(obj))
        .and_then(|(_, prop)| match prop {
            PathKey::Key(key) => Some(key.clone()),
            PathKey::Index(_) => None,
        })
}
