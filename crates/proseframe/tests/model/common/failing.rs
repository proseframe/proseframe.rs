#![allow(unreachable_pub)]

use std::any::Any;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proseframe::adapter::store::{
    At, Capabilities, ChangeContext, Element, ElementId, Entry, Expand, Kind, MarkSet, ObjectId,
    PathKey, PersistentStore, Receipt, ReplicatedStore, Result, Segment, Side, Store, Tier,
};
use proseframe::store::{Cursor, Map, Scalar, StoreError, Value, Version};

#[derive(Clone, Default)]
struct Countdown(Arc<AtomicUsize>);

impl Countdown {
    fn arm(&self, ok: usize) {
        self.0.store(ok + 1, Ordering::SeqCst);
    }

    fn fire(&self) -> bool {
        let left = self.0.load(Ordering::SeqCst);
        if left == 0 {
            return false;
        }
        self.0.store(left - 1, Ordering::SeqCst);
        left == 1
    }
}

#[derive(Clone, Default)]
pub struct Switch {
    insert: Countdown,
    mark: Countdown,
    marks_down: Arc<std::sync::atomic::AtomicBool>,
    writes_down: Arc<std::sync::atomic::AtomicBool>,
    reset: Arc<std::sync::atomic::AtomicBool>,
    no_field_texts: Arc<std::sync::atomic::AtomicBool>,
    unmarked_typing: Arc<std::sync::atomic::AtomicBool>,
    map_calls: Arc<AtomicUsize>,
    calls: Arc<AtomicUsize>,
    serializations: Arc<AtomicUsize>,
    versions: Arc<AtomicUsize>,
}

impl Switch {
    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn count_call(&self) {
        self.calls.fetch_add(1, Ordering::SeqCst);
    }

    pub fn map_calls(&self) -> usize {
        self.map_calls.load(Ordering::SeqCst)
    }

    pub fn serializations(&self) -> usize {
        self.serializations.load(Ordering::SeqCst)
    }

    pub fn versions(&self) -> usize {
        self.versions.load(Ordering::SeqCst)
    }

    fn count_serialization(&self) {
        self.serializations.fetch_add(1, Ordering::SeqCst);
    }

    fn count_map_call(&self) {
        self.map_calls.fetch_add(1, Ordering::SeqCst);
    }

    pub fn refuse_marks(&self, refuse: bool) {
        self.marks_down.store(refuse, Ordering::SeqCst);
    }

    pub fn refuse_writes(&self, refuse: bool) {
        self.writes_down.store(refuse, Ordering::SeqCst);
    }

    pub fn reset_merges(&self) {
        self.reset.store(true, Ordering::SeqCst);
    }

    pub fn leave_marks_out_of_typing_patches(&self) {
        self.unmarked_typing.store(true, Ordering::SeqCst);
    }

    pub fn hide_field_texts(&self) {
        self.no_field_texts.store(true, Ordering::SeqCst);
    }

    pub fn fail_insert_after(&self, ok: usize) {
        self.insert.arm(ok);
    }

    pub fn fail_mark_after(&self, ok: usize) {
        self.mark.arm(ok);
    }
}

pub struct FailingStore {
    inner: Box<dyn Store>,
    merged: bool,
    switch: Switch,
}

impl FailingStore {
    pub fn new(inner: Box<dyn Store>) -> (FailingStore, Switch) {
        let switch = Switch::default();
        (
            FailingStore {
                inner,
                switch: switch.clone(),
                merged: false,
            },
            switch,
        )
    }

    fn wrap(&self, inner: Box<dyn Store>) -> Box<dyn Store> {
        Box::new(FailingStore {
            inner,
            switch: Switch::default(),
            merged: false,
        })
    }
}

impl FailingStore {
    fn writes_down(&self) -> bool {
        self.switch.writes_down.load(Ordering::SeqCst)
    }

    fn refuse_if_down(&self) -> Result<()> {
        if self.writes_down() {
            return Err(StoreError::Invariant("writes are down".into()));
        }
        Ok(())
    }

    fn field_texts(&self) -> Result<()> {
        if self.switch.no_field_texts.load(Ordering::SeqCst) {
            return Err(StoreError::Unsupported("field texts hidden"));
        }
        Ok(())
    }
}

impl Store for FailingStore {
    fn len(&self) -> usize {
        self.switch.count_call();
        self.inner.len()
    }
    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)> {
        self.switch.count_call();
        self.inner.element_at(pos)
    }
    fn element_ids(&self, range: Range<usize>) -> Vec<ElementId> {
        self.switch.count_call();
        self.inner.element_ids(range)
    }
    fn insert_text(&mut self, pos: usize, text: &str) -> Result<Vec<ElementId>> {
        self.switch.count_call();
        if self.switch.insert.fire() || self.writes_down() {
            return Err(StoreError::Invariant("armed to fail".into()));
        }
        self.inner.insert_text(pos, text)
    }
    fn delete(&mut self, pos: usize, len: usize) -> Result<()> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.delete(pos, len)
    }
    fn insert_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.insert_block(pos, map)
    }
    fn spans(&self) -> Vec<Segment> {
        self.switch.count_call();
        self.inner.spans()
    }
    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()> {
        self.switch.count_call();
        if self.switch.mark.fire()
            || self.switch.marks_down.load(Ordering::SeqCst)
            || self.writes_down()
        {
            return Err(StoreError::Invariant("armed to fail".into()));
        }
        self.inner.mark(range, name, value, expand)
    }
    fn marks_at(&self, pos: usize) -> MarkSet {
        self.switch.count_call();
        self.inner.marks_at(pos)
    }
    fn object_kind(&self, obj: &ObjectId) -> Option<Kind> {
        self.switch.count_call();
        self.inner.object_kind(obj)
    }
    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>> {
        self.switch.count_call();
        self.inner.path_of(obj)
    }
    fn get(&self, obj: &ObjectId, key: At<'_>) -> Option<Entry> {
        self.switch.count_call();
        self.switch.count_map_call();
        self.inner.get(obj, key)
    }
    fn get_all(&self, obj: &ObjectId, key: At<'_>) -> Vec<Entry> {
        self.switch.count_call();
        self.switch.count_map_call();
        self.inner.get_all(obj, key)
    }
    fn put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        self.switch.count_call();
        self.switch.count_map_call();
        self.refuse_if_down()?;
        self.inner.put(obj, key, value)
    }
    fn put_object(&mut self, obj: &ObjectId, key: &str, kind: Kind) -> Result<ObjectId> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.put_object(obj, key, kind)
    }
    fn put_tree(&mut self, obj: &ObjectId, key: &str, value: &Value) -> Result<ObjectId> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.put_tree(obj, key, value)
    }
    fn delete_key(&mut self, obj: &ObjectId, key: At<'_>) -> Result<()> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.delete_key(obj, key)
    }
    fn keys(&self, obj: &ObjectId) -> Vec<String> {
        self.switch.count_call();
        self.switch.count_map_call();
        self.inner.keys(obj)
    }
    fn hydrate(&self, obj: &ObjectId) -> Result<Value> {
        self.switch.count_call();
        self.inner.hydrate(obj)
    }
    fn list_insert(&mut self, obj: &ObjectId, index: usize, value: Scalar) -> Result<ElementId> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.list_insert(obj, index, value)
    }
    fn list_insert_object(&mut self, obj: &ObjectId, index: usize, kind: Kind) -> Result<ObjectId> {
        self.switch.count_call();
        self.refuse_if_down()?;
        self.inner.list_insert_object(obj, index, kind)
    }
    fn list_ids(&self, obj: &ObjectId) -> Vec<ElementId> {
        self.switch.count_call();
        self.inner.list_ids(obj)
    }
    fn cursor_at(&self, pos: usize, side: Side) -> Result<Cursor> {
        self.switch.count_call();
        self.inner.cursor_at(pos, side)
    }
    fn cursor_at_version(&self, pos: usize, side: Side, version: &Version) -> Result<Cursor> {
        self.switch.count_call();
        self.inner.cursor_at_version(pos, side, version)
    }
    fn position(&self, cursor: &Cursor) -> Result<usize> {
        self.switch.count_call();
        self.inner.position(cursor)
    }
    fn position_at_version(&self, cursor: &Cursor, version: &Version) -> Result<usize> {
        self.switch.count_call();
        self.inner.position_at_version(cursor, version)
    }
    fn version(&mut self) -> Version {
        self.switch.count_call();
        self.switch.versions.fetch_add(1, Ordering::SeqCst);
        self.inner.version()
    }
    fn actor(&self) -> String {
        self.switch.count_call();
        self.inner.actor()
    }
    fn commit(&mut self) {
        self.switch.count_call();
        self.inner.commit()
    }
    fn abandon(&mut self) -> Vec<proseframe::adapter::store::Replaced> {
        self.switch.count_call();
        self.inner.abandon()
    }
    fn begin_log(&mut self) {
        self.switch.count_call();
        self.inner.begin_log()
    }
    fn take_patches(&mut self) -> Vec<proseframe::adapter::store::Patch> {
        self.switch.count_call();
        let mut patches = self.inner.take_patches();
        if self.switch.unmarked_typing.load(Ordering::SeqCst) {
            for patch in &mut patches {
                if let proseframe::adapter::store::PatchAction::SpliceText { marks, .. } =
                    &mut patch.action
                {
                    marks.clear();
                }
            }
        }
        if std::mem::take(&mut self.merged) {
            return vec![proseframe::adapter::store::Patch {
                obj: ObjectId::root(),
                path: Vec::new(),
                action: proseframe::adapter::store::PatchAction::Reset,
            }];
        }
        patches
    }
    fn capabilities(&self) -> Capabilities {
        self.switch.count_call();
        let caps = self.inner.capabilities();
        if self.switch.no_field_texts.load(Ordering::SeqCst) {
            return caps.with_field_texts(false);
        }
        caps
    }
    fn text_object_create(&mut self, obj: &ObjectId, key: &str) -> Result<ObjectId> {
        self.switch.count_call();
        self.field_texts()?;
        self.refuse_if_down()?;
        self.inner.text_object_create(obj, key)
    }
    fn text_object_read(&self, text: &ObjectId) -> Result<String> {
        self.switch.count_call();
        self.field_texts()?;
        self.inner.text_object_read(text)
    }
    fn text_object_splice(
        &mut self,
        text: &ObjectId,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<Vec<ElementId>> {
        self.switch.count_call();
        self.field_texts()?;
        self.refuse_if_down()?;
        self.inner.text_object_splice(text, at, delete, insert)
    }
    fn text_object_ids(&self, text: &ObjectId, range: Range<usize>) -> Vec<ElementId> {
        self.switch.count_call();
        if self.field_texts().is_err() {
            return Vec::new();
        }
        self.inner.text_object_ids(text, range)
    }
    fn text_object_position(&self, text: &ObjectId, cursor: &Cursor) -> Result<usize> {
        self.switch.count_call();
        self.field_texts()?;
        self.inner.text_object_position(text, cursor)
    }
    fn list_position(&self, obj: &ObjectId, cursor: &Cursor) -> Result<usize> {
        self.switch.count_call();
        self.inner.list_position(obj, cursor)
    }
    fn clone_with_new_actor(&self) -> Box<dyn Store> {
        self.switch.count_call();
        self.switch.count_serialization();
        self.wrap(self.inner.clone_with_new_actor())
    }
    fn set_commit_context(&mut self, context: Option<&ChangeContext>) {
        self.switch.count_call();
        self.inner.set_commit_context(context);
    }
    fn tier(&mut self) -> Tier<'_> {
        match self.inner.tier() {
            Tier::Memory => Tier::Memory,
            Tier::Persistent(_) => Tier::Persistent(self),
            _ => Tier::Replicated(self),
        }
    }
}

impl FailingStore {
    fn inner_persistent(&mut self) -> &mut dyn PersistentStore {
        self.inner.tier().persistent().expect("a store that saves")
    }
    fn inner_replicated(&mut self) -> &mut dyn ReplicatedStore {
        self.inner.tier().replicated().expect("a store that merges")
    }
}

impl PersistentStore for FailingStore {
    fn save(&mut self) -> Result<Vec<u8>> {
        self.switch.count_call();
        self.switch.count_serialization();
        self.inner_persistent().save()
    }
    fn save_since(&mut self, version: &Version) -> Result<Vec<u8>> {
        self.switch.count_call();
        self.switch.count_serialization();
        self.inner_persistent().save_since(version)
    }
}

impl ReplicatedStore for FailingStore {
    fn merge(&mut self, other: &mut dyn Store) -> Result<()> {
        self.switch.count_call();
        self.merged = self.switch.reset.load(Ordering::SeqCst);
        match (other as &mut dyn Any).downcast_mut::<FailingStore>() {
            Some(other) => self.inner_replicated().merge(other.inner.as_mut()),
            None => self.inner_replicated().merge(other),
        }
    }
    fn fork(&mut self) -> Result<Box<dyn Store>> {
        self.switch.count_call();
        self.switch.count_serialization();
        let fork = self.inner_replicated().fork()?;
        Ok(self.wrap(fork))
    }
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt> {
        self.switch.count_call();
        self.inner_replicated().receive(bytes)
    }
    fn settle_marks(&mut self) -> Result<bool> {
        self.switch.count_call();
        self.inner_replicated().settle_marks()
    }
    fn marks_cleared(&mut self) -> Vec<String> {
        self.switch.count_call();
        self.inner_replicated().marks_cleared()
    }
    fn waiting(&mut self) -> bool {
        self.switch.count_call();
        self.inner_replicated().waiting()
    }
}
