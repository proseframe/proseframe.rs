use std::ops::Range;

use proseframe::adapter::store::{
    At, Capabilities, Element, ElementId, Entry, Expand, Kind, MarkSet, ObjectId, Patch, PathKey,
    Replaced, Result, Segment, Side, Store,
};
use proseframe::store::{Cursor, Map, MemoryStore, Scalar, Version};

struct RequiredOnly(Box<dyn Store>);

impl Store for RequiredOnly {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn element_at(&self, pos: usize) -> Option<(Element, ElementId)> {
        self.0.element_at(pos)
    }
    fn insert_text(&mut self, pos: usize, text: &str) -> Result<Vec<ElementId>> {
        self.0.insert_text(pos, text)
    }
    fn delete(&mut self, pos: usize, len: usize) -> Result<()> {
        self.0.delete(pos, len)
    }
    fn insert_block(
        &mut self,
        pos: usize,
        map: &Map,
    ) -> Result<(ObjectId, Vec<(String, ObjectId)>)> {
        self.0.insert_block(pos, map)
    }
    fn spans(&self) -> Vec<Segment> {
        self.0.spans()
    }
    fn mark(
        &mut self,
        range: Range<usize>,
        name: &str,
        value: Option<Scalar>,
        expand: Expand,
    ) -> Result<()> {
        self.0.mark(range, name, value, expand)
    }
    fn marks_at(&self, pos: usize) -> MarkSet {
        self.0.marks_at(pos)
    }
    fn object_kind(&self, obj: &ObjectId) -> Option<Kind> {
        self.0.object_kind(obj)
    }
    fn path_of(&self, obj: &ObjectId) -> Option<Vec<(ObjectId, PathKey)>> {
        self.0.path_of(obj)
    }
    fn get(&self, obj: &ObjectId, key: At<'_>) -> Option<Entry> {
        self.0.get(obj, key)
    }
    fn put(&mut self, obj: &ObjectId, key: &str, value: Scalar) -> Result<()> {
        self.0.put(obj, key, value)
    }
    fn put_object(&mut self, obj: &ObjectId, key: &str, kind: Kind) -> Result<ObjectId> {
        self.0.put_object(obj, key, kind)
    }
    fn delete_key(&mut self, obj: &ObjectId, key: At<'_>) -> Result<()> {
        self.0.delete_key(obj, key)
    }
    fn keys(&self, obj: &ObjectId) -> Vec<String> {
        self.0.keys(obj)
    }
    fn list_insert(&mut self, obj: &ObjectId, index: usize, value: Scalar) -> Result<ElementId> {
        self.0.list_insert(obj, index, value)
    }
    fn list_insert_object(&mut self, obj: &ObjectId, index: usize, kind: Kind) -> Result<ObjectId> {
        self.0.list_insert_object(obj, index, kind)
    }
    fn list_ids(&self, obj: &ObjectId) -> Vec<ElementId> {
        self.0.list_ids(obj)
    }
    fn cursor_at(&self, pos: usize, side: Side) -> Result<Cursor> {
        self.0.cursor_at(pos, side)
    }
    fn position(&self, cursor: &Cursor) -> Result<usize> {
        self.0.position(cursor)
    }
    fn version(&mut self) -> Version {
        self.0.version()
    }
    fn actor(&self) -> String {
        self.0.actor()
    }
    fn commit(&mut self) {
        self.0.commit();
    }
    fn abandon(&mut self) -> Vec<Replaced> {
        self.0.abandon()
    }
    fn begin_log(&mut self) {
        self.0.begin_log();
    }
    fn take_patches(&mut self) -> Vec<Patch> {
        self.0.take_patches()
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::NONE
    }
    fn clone_with_new_actor(&self) -> Box<dyn Store> {
        Box::new(RequiredOnly(self.0.clone_with_new_actor()))
    }
}

#[test]
fn a_store_of_the_required_methods_alone_passes_every_conformance_case() {
    let failed = crate::pinned::failures(&proseframe::store::testing::all(), &|| {
        Box::new(RequiredOnly(Box::new(MemoryStore::new())))
    });
    assert!(
        failed.is_empty(),
        "{} of {} cases failed: {:?}",
        failed.len(),
        proseframe::store::testing::all().len(),
        failed
    );
}

fn failures(make: fn() -> MemoryStore) -> Vec<&'static str> {
    crate::pinned::failures(&proseframe::store::testing::all(), &|| Box::new(make()))
}

#[test]
fn the_in_memory_store_passes_every_conformance_case() {
    assert!(!MemoryStore::new().capabilities().history);
    let failed = failures(MemoryStore::new);
    assert!(
        failed.is_empty(),
        "{} of {} cases failed: {:?}",
        failed.len(),
        proseframe::store::testing::all().len(),
        failed
    );
}

#[test]
fn the_in_memory_store_with_history_passes_every_conformance_case() {
    assert!(MemoryStore::with_history().capabilities().history);
    let failed = failures(MemoryStore::with_history);
    assert!(
        failed.is_empty(),
        "{} of {} cases failed: {:?}",
        failed.len(),
        proseframe::store::testing::all().len(),
        failed
    );
}

#[test]
fn random_scripts_follow_the_rule_beside_deleted_text() {
    let mut store = MemoryStore::new();
    proseframe::store::testing::random_scripts_by_the_rule(&mut store, 1..13, 200);
}

#[test]
fn the_in_memory_store_gives_the_pinned_answers() {
    let failed = crate::pinned::failures(crate::pinned::CASES, &|| Box::new(MemoryStore::new()));
    assert!(failed.is_empty(), "{failed:?}");
}
