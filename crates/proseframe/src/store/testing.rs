//! The conformance cases: what every [`Store`] must do, as functions
//! over `&mut dyn Store` so an adapter runs the same cases on itself.
//!
//! Each case takes a **fresh, empty** store and builds what it needs
//! through the trait. [`all`] lists them; a harness makes a new store
//! per case and calls the function, which panics on the first thing it
//! finds wrong. `tests/store/memory.rs` runs them on
//! [`MemoryStore`](crate::store::MemoryStore), once as made by `new` and once
//! by `with_history`.
//!
//! A case that needs a capability the store lacks returns early and
//! passes, as the fork and `_at_version` cases do; what a store without
//! it must answer instead is pinned by its own case
//! ([`capabilities_tell_the_truth`],
//! [`version_reads_answer_only_with_the_history_capability`]).
//!
//! Where a store's native behavior is surprising, the case pins what a
//! model relies on, not the surprise: a cleared mark is absent from every
//! read and `None` in a patch, whatever the store keeps underneath; a
//! splice patch carries the marks the text really got. The converse
//! holds too: what the model does not rely on is left to the store, and
//! the cases say so where they stop short (patch grouping and order
//! across objects, a deleted `Before` cursor, which side of a deleted
//! element later text lands on, the ids of what an `abandon` restores, a
//! copy made mid-transaction, and typing at a seam between mark calls or
//! among deleted elements, where the four seam cases accept either
//! answer the trait allows). Where the in-memory store and Automerge
//! agree on such an answer, each pins it in its own tests, so neither
//! drifts unnoticed.
//!
//! [`random_scripts`] runs seeded random scripts on a store beside the
//! in-memory store; the shared case runs a short sweep and an adapter may
//! run a long one.

#![allow(clippy::missing_panics_doc)]

use crate::store::At;
use std::collections::BTreeMap;
use std::ops::Range;

mod differential;
mod merges;

pub use differential::{random_scripts, random_scripts_by_the_rule};
pub use merges::random_merges;

use crate::store::error::StoreError;
use crate::store::ids::{Cursor, ElementId, ObjectId, Side};
use crate::store::patch::{Patch, PatchAction};
use crate::store::read::{Node, read_objects};
use crate::store::socket::{Delivery, Receipt, ReplicatedStore, Store};
use crate::store::value::{
    Element, Entry, Expand, Kind, Map, MarkSet, PathKey, Scalar, Segment, Value,
};

/// The replica calls on a `dyn Store`: each reaches the store as a
/// [`ReplicatedStore`] through [`Store::tier`], and answers
/// `Unsupported` for a store of a lower tier.
pub trait Replicas {
    /// The store as a [`ReplicatedStore`].
    ///
    /// # Errors
    ///
    /// `Unsupported` for a store of a lower tier.
    fn replica(&mut self) -> Result<&mut dyn ReplicatedStore, StoreError>;

    /// [`ReplicatedStore::fork`].
    ///
    /// # Errors
    ///
    /// As [`Replicas::replica`] and the store's.
    fn fork(&mut self) -> Result<Box<dyn Store>, StoreError> {
        self.replica()?.fork()
    }

    /// [`ReplicatedStore::merge`].
    ///
    /// # Errors
    ///
    /// As [`Replicas::replica`] and the store's.
    fn merge(&mut self, other: &mut dyn Store) -> Result<(), StoreError> {
        self.replica()?.merge(other)
    }

    /// [`PersistentStore::save`](crate::adapter::store::PersistentStore::save).
    ///
    /// # Errors
    ///
    /// As [`Replicas::replica`] and the store's.
    fn save(&mut self) -> Result<Vec<u8>, StoreError> {
        self.replica()?.save()
    }

    /// [`PersistentStore::save_since`](crate::adapter::store::PersistentStore::save_since).
    ///
    /// # Errors
    ///
    /// As [`Replicas::replica`] and the store's.
    fn save_since(&mut self, version: &crate::store::Version) -> Result<Vec<u8>, StoreError> {
        self.replica()?.save_since(version)
    }

    /// [`ReplicatedStore::merge_saved`].
    ///
    /// # Errors
    ///
    /// As [`Replicas::replica`] and the store's.
    fn merge_saved(&mut self, bytes: &[u8]) -> Result<(), StoreError> {
        self.replica()?.merge_saved(bytes)
    }

    /// [`ReplicatedStore::receive`].
    ///
    /// # Errors
    ///
    /// As [`Replicas::replica`] and the store's.
    fn receive(&mut self, bytes: &[u8]) -> Result<Receipt, StoreError> {
        self.replica()?.receive(bytes)
    }
}

impl Replicas for dyn Store {
    fn replica(&mut self) -> Result<&mut dyn ReplicatedStore, StoreError> {
        self.replicated()
    }
}

/// The ids of the layout [`layout`] builds.
#[derive(Debug)]
pub struct Layout {
    /// The content sequence.
    pub content: ObjectId,
    /// The root `meta` map.
    pub meta: ObjectId,
    /// The root `objects` map.
    pub objects: ObjectId,
    /// The marker at position 0.
    pub root_block: ObjectId,
}

/// A paragraph marker's map: `type`, an empty `parents` list, an empty
/// `attrs` map.
pub fn paragraph() -> Map {
    let mut map = Map::new();
    map.insert("type".into(), Value::from("paragraph"));
    map.insert("parents".into(), Value::empty_list());
    map.insert("attrs".into(), Value::empty_map());
    map
}

/// Build the document layout a model expects, committed: `id`,
/// `content` (the sequence), `meta`, `objects` under the
/// root, and a paragraph marker at position 0.
pub fn layout(store: &mut dyn Store) -> Layout {
    let root = ObjectId::root();
    store.put(&root, "id", Scalar::from("doc-1")).unwrap();
    let content = store.put_object(&root, "content", Kind::Text).unwrap();
    let meta = store.put_object(&root, "meta", Kind::Map).unwrap();
    let objects = store.put_object(&root, "objects", Kind::Map).unwrap();
    let (root_block, _) = store.insert_block(0, &paragraph()).unwrap();
    store.commit();
    Layout {
        content,
        meta,
        objects,
        root_block,
    }
}

/// The sequence as a string, block markers as U+FFFC.
pub fn text(store: &dyn Store) -> String {
    let mut out = String::new();
    for span in store.spans() {
        match span {
            Segment::Block { .. } => out.push('\u{fffc}'),
            Segment::Text { text, .. } => out.push_str(&text),
        }
    }
    out
}

/// A mark set without null-valued entries: what a reader treats a
/// store's answer as, whether or not the store hands tombstones through.
pub fn effective(marks: &MarkSet) -> MarkSet {
    marks
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn marks(pairs: &[(&str, Scalar)]) -> MarkSet {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn bold() -> MarkSet {
    marks(&[("bold", Scalar::Bool(true))])
}

fn key(s: &str) -> PathKey {
    PathKey::Key(s.to_owned())
}

fn content_path(_l: &Layout) -> Vec<(ObjectId, PathKey)> {
    vec![(ObjectId::root(), key("content"))]
}

fn marker_path(l: &Layout, pos: usize) -> Vec<(ObjectId, PathKey)> {
    vec![
        (ObjectId::root(), key("content")),
        (l.content.clone(), PathKey::Index(pos)),
    ]
}

fn object_id(store: &dyn Store, obj: &ObjectId, k: &str) -> ObjectId {
    store
        .get(obj, At::Key(k))
        .and_then(|e| e.object().cloned())
        .unwrap_or_else(|| panic!("{obj}.{k} is not an object"))
}

fn check_spans(store: &dyn Store) {
    if let Some(problem) = spans_problem(store) {
        panic!("{problem}");
    }
}

fn spans_problem(store: &dyn Store) -> Option<String> {
    let spans = store.spans();
    let mut prev: Option<&MarkSet> = None;
    let mut pos = 0;
    for span in &spans {
        let at = pos;
        pos += span.len();
        match span {
            Segment::Block { marks, .. } => {
                prev = None;
                if marks.values().any(|v| v.is_null()) {
                    return Some(format!(
                        "a null-valued mark on a marker in spans(): {marks:?}"
                    ));
                }
                let there = effective(&store.marks_at(at));
                if *marks != there {
                    return Some(format!(
                        "the marker at {at} reports other marks than marks_at: \
                         {marks:?} in spans(), {there:?} from marks_at"
                    ));
                }
            }
            Segment::Text { text, marks } => {
                if text.is_empty() {
                    return Some("an empty text span".into());
                }
                if marks.values().any(|v| v.is_null()) {
                    return Some(format!("a null-valued mark in spans(): {marks:?}"));
                }
                if prev == Some(marks) {
                    return Some(format!(
                        "two consecutive text spans with equal marks at {at}: {marks:?}"
                    ));
                }
                prev = Some(marks);
            }
        }
    }
    None
}

/// A fresh store: a root map, an unbound sequence, no versions moved.
pub fn an_empty_store_has_a_root_and_nothing_else(store: &mut dyn Store) {
    assert_eq!(store.len(), 0);
    assert!(store.is_empty());
    assert_eq!(store.root("content"), None);
    assert_eq!(store.element_at(0), None);
    assert!(store.spans().is_empty());
    assert_eq!(store.path_of(&ObjectId::root()), Some(Vec::new()));
    assert_eq!(store.object_kind(&ObjectId::root()), Some(Kind::Map));
    assert!(store.keys(&ObjectId::root()).is_empty());
    let v = store.version();
    assert_eq!(store.version(), v, "nothing happened, so the version stays");
    assert!(!store.actor().is_empty());
}

/// The layout a model expects is built with `put`, `put_object` and
/// `insert_block` alone.
pub fn the_layout_is_built_through_the_trait(store: &mut dyn Store) {
    let l = layout(store);
    let root = ObjectId::root();
    assert_eq!(store.root("content"), Some(l.content.clone()));
    assert_eq!(store.root("meta"), Some(l.meta.clone()));
    assert_eq!(store.root("id"), None, "a scalar is not a root object");
    assert_eq!(store.object_kind(&l.content), Some(Kind::Text));
    assert_eq!(store.object_kind(&l.objects), Some(Kind::Map));
    assert_eq!(
        store.get(&root, At::Key("id")),
        Some(Entry::Scalar(Scalar::from("doc-1")))
    );
    assert_eq!(
        store.get(&root, At::Key("content")),
        Some(Entry::Object(l.content.clone(), Kind::Text))
    );
    assert_eq!(store.keys(&root), vec!["content", "id", "meta", "objects"]);
    assert_eq!(store.len(), 1);
    assert_eq!(store.path_of(&l.content), Some(content_path(&l)));
    assert!(
        matches!(
            store.put_object(&root, "other", Kind::Text),
            Err(StoreError::Unsupported(_))
        ),
        "a document has one sequence"
    );
}

/// Position 0 is the root block's marker: an element of the sequence
/// and an object, under one identity.
pub fn the_root_marker_is_position_zero(store: &mut dyn Store) {
    let root = ObjectId::root();
    store.put_object(&root, "content", Kind::Text).unwrap();
    let (marker, created) = store.insert_block(0, &paragraph()).unwrap();
    let l = Layout {
        content: store.root("content").unwrap(),
        meta: root.clone(),
        objects: root.clone(),
        root_block: marker.clone(),
    };
    let (element, id) = store.element_at(0).unwrap();
    assert_eq!(element, Element::Block(marker.clone()));
    assert_eq!(id, marker.as_element());
    assert_eq!(id.as_object(), marker);
    assert_eq!(id.to_string(), marker.to_string());
    assert_eq!(store.hydrate(&marker), Ok(Value::Map(paragraph())));
    assert_eq!(store.path_of(&marker), Some(marker_path(&l, 0)));
    assert_eq!(
        store.spans(),
        vec![Segment::Block {
            id: marker.clone(),
            map: paragraph(),
            marks: MarkSet::new()
        }]
    );
    let mut keys: Vec<&str> = created.iter().map(|(k, _)| k.as_str()).collect();
    keys.sort();
    assert_eq!(
        keys,
        vec!["attrs", "parents"],
        "the objects created under the marker, by key"
    );
    for (k, id) in &created {
        assert_eq!(&object_id(store, &marker, k), id);
    }
    assert_eq!(
        store.cursor_at(0, Side::After),
        Ok(Cursor::after(&marker.as_element()))
    );
    assert_eq!(store.position(&Cursor::after(&marker.as_element())), Ok(0));
}

/// Text is one element per code point, each with an identity.
pub fn text_is_one_element_per_code_point(store: &mut dyn Store) {
    let l = layout(store);
    let ids = store.insert_text(1, "héllo😀").unwrap();
    assert_eq!(ids.len(), 6);
    let mut distinct = ids.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 6, "ids are distinct");
    assert_eq!(store.len(), 7);
    assert_eq!(store.element_ids(1..7), ids);
    assert_eq!(
        store.element_ids(5..100),
        ids[4..].to_vec(),
        "cut at the end"
    );
    assert!(store.element_ids(3..3).is_empty());
    assert_eq!(
        store.element_at(2),
        Some((Element::Char('é'), ids[1].clone()))
    );
    assert_eq!(store.element_at(7), None);
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "héllo😀".into(),
                marks: MarkSet::new()
            }
        ]
    );
    assert_eq!(store.insert_text(1, "").unwrap(), Vec::new());
    assert_eq!(store.len(), 7, "inserting nothing changes nothing");
    assert_eq!(
        store.insert_text(99, "x"),
        Err(StoreError::InvalidPosition(99))
    );
    assert_eq!(
        store.insert_text(7, "!").unwrap().len(),
        1,
        "appending at len()"
    );
    assert_eq!(text(store), "\u{fffc}héllo😀!");
}

/// An element keeps its identity however its neighbors move.
pub fn ids_are_stable_across_edits(store: &mut dyn Store) {
    layout(store);
    let ids = store.insert_text(1, "abc").unwrap();
    store.insert_text(1, "XY").unwrap();
    assert_eq!(store.element_ids(3..6), ids);
    store.delete(1, 2).unwrap();
    assert_eq!(store.element_ids(1..4), ids);
    store.delete(2, 1).unwrap();
    assert_eq!(
        store.element_ids(1..3),
        vec![ids[0].clone(), ids[2].clone()]
    );
    assert_eq!(text(store), "\u{fffc}ac");
}

/// A deletion takes markers and characters alike, and a removed marker
/// has no path any more.
pub fn delete_takes_markers_with_it(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let (marker, _) = store.insert_block(3, &paragraph()).unwrap();
    assert_eq!(text(store), "\u{fffc}he\u{fffc}llo");
    assert_eq!(store.len(), 7);
    assert!(store.path_of(&marker).is_some());
    store.delete(2, 3).unwrap();
    assert_eq!(text(store), "\u{fffc}hlo");
    assert_eq!(store.path_of(&marker), None);
    assert_eq!(store.delete(3, 2), Err(StoreError::InvalidRange(3..5)));
    assert_eq!(store.delete(0, 0), Ok(()));
    assert_eq!(text(store), "\u{fffc}hlo");
}

/// Spans join text with equal marks and break at every marker.
pub fn spans_group_by_marks_and_break_at_markers(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello world").unwrap();
    store
        .mark(2..5, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    let (second, _) = store.insert_block(7, &paragraph()).unwrap();
    let plain = MarkSet::new();
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "h".into(),
                marks: plain.clone()
            },
            Segment::Text {
                text: "ell".into(),
                marks: bold()
            },
            Segment::Text {
                text: "o ".into(),
                marks: plain.clone()
            },
            Segment::Block {
                id: second,
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "world".into(),
                marks: plain
            },
        ]
    );
    check_spans(store);
}

/// A marker's map is written whole: scalars on the marker, objects
/// created under it and reported by key.
pub fn insert_block_creates_objects_by_key(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "ab").unwrap();
    let mut map = paragraph();
    map.insert("type".into(), Value::from("heading"));
    let mut attrs = Map::new();
    attrs.insert("level".into(), Value::from(2i64));
    map.insert("attrs".into(), Value::Map(attrs));
    map.insert(
        "parents".into(),
        Value::List(vec![Value::from("blockquote")]),
    );
    let (marker, created) = store.insert_block(2, &map).unwrap();
    assert_eq!(text(store), "\u{fffc}a\u{fffc}b");
    assert_eq!(store.hydrate(&marker), Ok(Value::Map(map.clone())));
    let attrs = object_id(store, &marker, "attrs");
    let parents = object_id(store, &marker, "parents");
    let mut by_key: Vec<(String, ObjectId)> = created;
    by_key.sort();
    assert_eq!(
        by_key,
        vec![
            ("attrs".to_owned(), attrs.clone()),
            ("parents".to_owned(), parents.clone())
        ]
    );
    assert_eq!(store.object_kind(&attrs), Some(Kind::Map));
    assert_eq!(store.object_kind(&parents), Some(Kind::List));
    assert_eq!(
        store.get(&attrs, At::Key("level")),
        Some(Entry::Scalar(Scalar::Int(2)))
    );
    assert_eq!(store.list_ids(&parents).len(), 1);
    assert_eq!(
        store.get(&parents, At::Index(0)),
        Some(Entry::Scalar(Scalar::from("blockquote")))
    );
    let mut path = marker_path(&l, 2);
    path.push((marker.clone(), key("attrs")));
    assert_eq!(store.path_of(&attrs), Some(path));
    assert_eq!(
        store.get(&marker, At::Key("type")),
        Some(Entry::Scalar(Scalar::from("heading")))
    );
}

/// A mark covers exactly its range; a later mark over part of it wins
/// there; an empty range does nothing.
pub fn a_mark_covers_its_range(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    store
        .mark(2..5, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    assert_eq!(effective(&store.marks_at(1)), MarkSet::new());
    assert_eq!(effective(&store.marks_at(2)), bold());
    assert_eq!(effective(&store.marks_at(4)), bold());
    assert_eq!(effective(&store.marks_at(5)), MarkSet::new());
    assert_eq!(
        effective(&store.marks_at(6)),
        MarkSet::new(),
        "past the end"
    );
    store
        .mark(2..5, "link", Some(Scalar::from("a")), Expand::None)
        .unwrap();
    store
        .mark(3..4, "link", Some(Scalar::from("b")), Expand::None)
        .unwrap();
    assert_eq!(
        effective(&store.marks_at(2)),
        marks(&[("bold", Scalar::Bool(true)), ("link", Scalar::from("a"))])
    );
    assert_eq!(
        effective(&store.marks_at(3)),
        marks(&[("bold", Scalar::Bool(true)), ("link", Scalar::from("b"))])
    );
    let before = store.spans();
    store
        .mark(3..3, "italic", Some(Scalar::Bool(true)), Expand::Both)
        .unwrap();
    assert_eq!(store.spans(), before, "an empty range marks nothing");
    assert!(matches!(
        store.mark(2..99, "bold", None, Expand::After),
        Err(StoreError::InvalidRange(_))
    ));
    check_spans(store);
}

/// A block marker carries marks like a character: a mark over the
/// marker alone is on that marker's span (and `marks_at`), and on
/// nothing else.
pub fn a_mark_over_a_marker_alone_is_on_that_marker(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "ab").unwrap();
    let (second, _) = store.insert_block(2, &paragraph()).unwrap();
    store.commit();
    let hl = marks(&[("hl", Scalar::from("x"))]);
    store
        .mark(2..3, "hl", Some(Scalar::from("x")), Expand::None)
        .unwrap();
    store.commit();
    assert_eq!(effective(&store.marks_at(2)), hl);
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "a".into(),
                marks: MarkSet::new()
            },
            Segment::Block {
                id: second,
                map: paragraph(),
                marks: hl
            },
            Segment::Text {
                text: "b".into(),
                marks: MarkSet::new()
            },
        ]
    );
    store
        .mark(0..1, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.commit();
    match store.spans().first() {
        Some(Segment::Block { marks, .. }) => assert_eq!(marks, &bold()),
        other => panic!("the first span is not the root marker: {other:?}"),
    }
    check_spans(store);
}

/// A mark over text, a marker and text is on all three spans, and the
/// text beside it is not.
pub fn a_mark_across_a_marker_is_on_the_text_and_the_marker(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "abcd").unwrap();
    let (second, _) = store.insert_block(3, &paragraph()).unwrap();
    store.commit();
    store
        .mark(2..5, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.commit();
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "a".into(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "b".into(),
                marks: bold()
            },
            Segment::Block {
                id: second,
                map: paragraph(),
                marks: bold()
            },
            Segment::Text {
                text: "c".into(),
                marks: bold()
            },
            Segment::Text {
                text: "d".into(),
                marks: MarkSet::new()
            },
        ]
    );
    check_spans(store);
}

/// Clearing a sub-range that holds a marker takes the mark off the
/// marker: absent from its span, as a cleared mark is absent on text,
/// while the text outside the cleared range keeps it.
pub fn a_cleared_sub_range_across_a_marker_is_absent_from_it(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "abcd").unwrap();
    let (second, _) = store.insert_block(3, &paragraph()).unwrap();
    store.commit();
    store
        .mark(1..6, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.commit();
    store.mark(2..5, "bold", None, Expand::After).unwrap();
    store.commit();
    assert_eq!(effective(&store.marks_at(3)), MarkSet::new());
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "a".into(),
                marks: bold()
            },
            Segment::Text {
                text: "b".into(),
                marks: MarkSet::new()
            },
            Segment::Block {
                id: second,
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "c".into(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "d".into(),
                marks: bold()
            },
        ]
    );
    check_spans(store);
}

/// Deleting text beside a block marker leaves the marker's own marks
/// alone, with another mark in force where the deletion starts: the text
/// before the marker, the text after it, and a run reaching up to it.
///
/// A store that keeps marks as formatting boundaries (Yjs does) cleans
/// up the boundaries a deletion leaves behind, and a cleanup that walks
/// past a marker takes the marker's marks with it (Yrs 0.28's does, and
/// silently: every other case here passed on a store with that bug).
pub fn deleting_text_beside_a_marker_keeps_the_markers_marks(store: &mut dyn Store) {
    let hl = marks(&[("hl", Scalar::from("x"))]);
    let link = |s: &str| marks(&[("link", Scalar::from(s))]);

    let l = layout(store);
    store.insert_text(1, "xab").unwrap();
    let (second, _) = store.insert_block(3, &paragraph()).unwrap();
    store
        .mark(1..3, "link", Some(Scalar::from("u")), Expand::None)
        .unwrap();
    store
        .mark(3..4, "hl", Some(Scalar::from("x")), Expand::After)
        .unwrap();
    store.commit();
    store.delete(2, 1).unwrap();
    assert_eq!(text(store), "\u{fffc}x\u{fffc}b");
    assert_eq!(
        effective(&store.marks_at(2)),
        hl,
        "the marker after the deleted text"
    );
    store.commit();
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "x".into(),
                marks: link("u")
            },
            Segment::Block {
                id: second.clone(),
                map: paragraph(),
                marks: hl.clone()
            },
            Segment::Text {
                text: "b".into(),
                marks: MarkSet::new()
            },
        ]
    );
    check_spans(store);

    store.insert_text(4, "cd").unwrap();
    store
        .mark(2..6, "link", Some(Scalar::from("v")), Expand::None)
        .unwrap();
    store
        .mark(4..6, "hl", Some(Scalar::from("y")), Expand::After)
        .unwrap();
    store.commit();
    store.delete(3, 1).unwrap();
    store.commit();
    store.delete(3, 1).unwrap();
    store.commit();
    assert_eq!(text(store), "\u{fffc}x\u{fffc}d");
    let mut both = link("v");
    both.insert("hl".into(), Scalar::from("x"));
    assert_eq!(
        effective(&store.marks_at(2)),
        both,
        "the marker before the deleted text"
    );
    check_spans(store);

    store.insert_text(3, "pq").unwrap();
    let (third, _) = store.insert_block(5, &paragraph()).unwrap();
    store.commit();
    store
        .mark(1..7, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.commit();
    let (second_had, third_had) = (effective(&store.marks_at(2)), effective(&store.marks_at(5)));
    assert!(third_had.contains_key("bold"));
    store.delete(3, 2).unwrap();
    store.commit();
    assert_eq!(text(store), "\u{fffc}x\u{fffc}\u{fffc}d");
    assert_eq!(
        store.element_at(3).map(|(e, _)| e),
        Some(Element::Block(third))
    );
    assert_eq!(effective(&store.marks_at(2)), second_had);
    assert_eq!(effective(&store.marks_at(3)), third_had);
    check_spans(store);
}

/// A peer's change to a marker's mark, a clearing included, survives
/// this replica's concurrent delete of the text just before the marker:
/// the delete never touched the mark, so after both merges both replicas
/// read the peer's value. It is the delete of
/// [`deleting_text_beside_a_marker_keeps_the_markers_marks`], where a
/// store that keeps marks as formatting boundaries could lose the
/// marker's marks; one that wrote them back as a new change would
/// outrank the peer's. Only on a store with the merge capability.
pub fn a_peers_mark_on_a_marker_survives_a_delete_beside_it(store: &mut dyn Store) {
    if !store.capabilities().merge {
        return;
    }
    for peers in [None, Some(Scalar::from("x"))] {
        let mut mine = store.clone_with_new_actor();
        layout(&mut *mine);
        mine.insert_text(1, "xab").unwrap();
        let (marker, _) = mine.insert_block(3, &paragraph()).unwrap();
        mine.mark(1..3, "link", Some(Scalar::from("u")), Expand::None)
            .unwrap();
        mine.mark(3..4, "bold", Some(Scalar::Bool(true)), Expand::After)
            .unwrap();
        mine.commit();
        let mut peer = mine.fork().unwrap();
        mine.delete(2, 1).unwrap();
        mine.commit();
        peer.mark(3..4, "bold", peers.clone(), Expand::After)
            .unwrap();
        peer.commit();
        mine.merge(&mut *peer).unwrap();
        peer.merge(&mut *mine).unwrap();
        for (replica, which) in [(&*mine, "this replica"), (&*peer, "the peer")] {
            assert_eq!(text(replica), "\u{fffc}x\u{fffc}b", "{which}");
            assert_eq!(
                replica.element_at(2).map(|(e, _)| e),
                Some(Element::Block(marker.clone())),
                "{which}"
            );
            assert_eq!(
                effective(&replica.marks_at(2)).get("bold"),
                peers.as_ref(),
                "{which}, after the peer set {peers:?}"
            );
            check_spans(replica);
        }
    }
}

fn expansion_case(store: &mut dyn Store, expand: Expand, start: bool, end: bool) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    store
        .mark(2..5, "bold", Some(Scalar::Bool(true)), expand)
        .unwrap();
    let is_bold = |store: &dyn Store, pos: usize| effective(&store.marks_at(pos)) == bold();
    store.insert_text(3, "X").unwrap();
    assert!(is_bold(store, 3), "inside a run is always inside");
    store.insert_text(6, "E").unwrap();
    assert_eq!(is_bold(store, 6), end, "insert at the end under {expand:?}");
    store.insert_text(2, "S").unwrap();
    assert_eq!(
        is_bold(store, 2),
        start,
        "insert at the start under {expand:?}"
    );
    assert_eq!(text(store), "\u{fffc}hSeXllEo");
    assert!(!is_bold(store, 1), "the neighbors keep their own marks");
    assert!(!is_bold(store, 8));
    check_spans(store);
}

/// `Expand::None`: boundary typing stays outside.
pub fn expand_none_keeps_boundary_inserts_outside(store: &mut dyn Store) {
    expansion_case(store, Expand::None, false, false);
}

/// `Expand::Before`: typing at the start joins, at the end stays out.
pub fn expand_before_joins_inserts_at_the_start(store: &mut dyn Store) {
    expansion_case(store, Expand::Before, true, false);
}

/// `Expand::After`: typing at the end joins, at the start stays out.
pub fn expand_after_joins_inserts_at_the_end(store: &mut dyn Store) {
    expansion_case(store, Expand::After, false, true);
}

/// `Expand::Both`: typing at either end joins.
pub fn expand_both_joins_inserts_at_either_end(store: &mut dyn Store) {
    expansion_case(store, Expand::Both, true, true);
}

/// Clearing a mark is a `None`-valued mark in the patch and an absence
/// in every read.
pub fn clearing_is_a_none_mark_in_patches_and_absent_in_reads(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello").unwrap();
    store
        .mark(1..6, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.begin_log();
    store.mark(3..5, "bold", None, Expand::After).unwrap();
    let patches = store.take_patches();
    assert_eq!(
        patches,
        vec![Patch {
            obj: l.content.clone(),
            path: content_path(&l),
            action: PatchAction::Mark {
                ranges: vec![(3..5, "bold".to_owned(), None)]
            }
        }]
    );
    assert_eq!(effective(&store.marks_at(3)), MarkSet::new());
    assert_eq!(effective(&store.marks_at(2)), bold());
    assert_eq!(effective(&store.marks_at(5)), bold());
    let plain = MarkSet::new();
    assert_eq!(
        store.spans(),
        vec![
            Segment::Block {
                id: l.root_block.clone(),
                map: paragraph(),
                marks: MarkSet::new()
            },
            Segment::Text {
                text: "he".into(),
                marks: bold()
            },
            Segment::Text {
                text: "ll".into(),
                marks: plain
            },
            Segment::Text {
                text: "o".into(),
                marks: bold()
            },
        ]
    );
    check_spans(store);
}

/// A cleared run has boundaries like any other: with `After`, typing
/// just before it stays bold (the bold run's end expands) and typing
/// just after it stays plain (the clearing's end expands).
pub fn text_at_a_cleared_edge_joins_the_clearing(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    store
        .mark(1..6, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.mark(3..5, "bold", None, Expand::After).unwrap();
    store.insert_text(3, "X").unwrap();
    assert_eq!(
        effective(&store.marks_at(3)),
        bold(),
        "before the cleared run"
    );
    store.insert_text(6, "Y").unwrap();
    assert_eq!(
        effective(&store.marks_at(6)),
        MarkSet::new(),
        "after the cleared run"
    );
    assert_eq!(effective(&store.marks_at(7)), bold(), "o keeps its mark");
    assert_eq!(text(store), "\u{fffc}heXllYo");
}

type Calls<'a> = &'a [(Range<usize>, Option<Scalar>, Expand)];

fn typed_at_seam(
    store: &mut dyn Store,
    text: &str,
    name: &str,
    calls: Calls<'_>,
    at: usize,
) -> Option<Scalar> {
    let base = store.len() + 1;
    store.insert_block(store.len(), &paragraph()).unwrap();
    store.insert_text(base, text).unwrap();
    for (range, value, expand) in calls {
        store
            .mark(
                base + range.start..base + range.end,
                name,
                value.clone(),
                *expand,
            )
            .unwrap();
    }
    store.insert_text(base + at, "X").unwrap();
    effective(&store.marks_at(base + at)).get(name).cloned()
}

fn assert_one_of(got: &Option<Scalar>, allowed: &[Option<Scalar>], what: &str) {
    assert!(
        allowed.contains(got),
        "{what}: got {got:?}, the contract allows only {allowed:?}"
    );
}

const EXPANSIONS: [Expand; 4] = [Expand::None, Expand::Before, Expand::After, Expand::Both];

/// Store-defined case 1 of [`Store::mark`]: two calls with the same
/// value over abutting ranges, one expansion for the name. Under
/// `Before`, `After` and `Both` text typed at the seam joins, as the
/// neighbor rule says, on every store. Under `None` the rule joins and a
/// store that keeps the calls apart may not: either answer passes. Away
/// from the seam (inside either call, at the outer edges) the rule is
/// exact under every expansion.
pub fn typing_at_a_seam_between_two_calls_with_the_same_value(store: &mut dyn Store) {
    layout(store);
    let on = || Some(Scalar::Bool(true));
    for e in EXPANSIONS {
        let calls: Calls<'_> = &[(1..3, on(), e), (3..6, on(), e)];
        let mut probe = |at| typed_at_seam(store, "-hello-", "hl", calls, at);
        let seam = probe(3);
        if e == Expand::None {
            assert_one_of(&seam, &[None, on()], "the seam under None");
        } else {
            assert_eq!(seam, on(), "the seam under {e:?}");
        }
        assert_eq!(probe(2), on(), "inside the first call under {e:?}");
        assert_eq!(probe(4), on(), "inside the second call under {e:?}");
        let joins_start = matches!(e, Expand::Before | Expand::Both);
        let joins_end = matches!(e, Expand::After | Expand::Both);
        assert_eq!(
            probe(1),
            on().filter(|_| joins_start),
            "the start under {e:?}"
        );
        assert_eq!(probe(6), on().filter(|_| joins_end), "the end under {e:?}");
    }
    check_spans(store);
}

/// Store-defined case 2 of [`Store::mark`]: a later call with a different
/// value, or a clearing, meeting an earlier call's run, one expansion
/// for the name. Under `Before` and `After` every place follows the
/// neighbor rule exactly. Under `None`, where the neighbors differ and
/// an earlier run spans the place, a store may give that run's value
/// (even one neither neighbor shows) where the rule gives nothing; under
/// `Both`, where the left neighbor's call is the newer, a store may give
/// its value where the rule gives the right's. Everywhere else the rule
/// is exact under every expansion.
pub fn typing_where_a_later_value_or_clearing_meets_an_earlier_run(store: &mut dyn Store) {
    layout(store);
    let v = |s: &str| Some(Scalar::from(s));
    let on = || Some(Scalar::Bool(true));
    for e in EXPANSIONS {
        let (none, before, after, both) = (
            e == Expand::None,
            e == Expand::Before,
            e == Expand::After,
            e == Expand::Both,
        );
        let pick = |n: Option<Scalar>, b: Option<Scalar>, a: Option<Scalar>, bo: Option<Scalar>| {
            if none {
                n
            } else if before {
                b
            } else if after {
                a
            } else {
                bo
            }
        };

        let nested: Calls<'_> = &[(1..8, v("a"), e), (3..5, v("b"), e)];
        let mut probe = |at| typed_at_seam(store, "-abcdefg-", "link", nested, at);
        let inner_start = probe(3);
        if none {
            assert_one_of(&inner_start, &[None, v("a")], "nested, inner start, None");
        } else {
            assert_eq!(
                inner_start,
                pick(None, v("b"), v("a"), v("b")),
                "nested, inner start, {e:?}"
            );
        }
        let inner_end = probe(5);
        if none {
            assert_one_of(&inner_end, &[None, v("a")], "nested, inner end, None");
        } else if both {
            assert_one_of(&inner_end, &[v("a"), v("b")], "nested, inner end, Both");
        } else {
            assert_eq!(
                inner_end,
                pick(None, v("a"), v("b"), None),
                "nested, inner end, {e:?}"
            );
        }
        assert_eq!(probe(2), v("a"), "nested, inside the outer run, {e:?}");
        assert_eq!(probe(4), v("b"), "nested, inside the inner run, {e:?}");
        assert_eq!(
            probe(6),
            v("a"),
            "nested, inside the outer run past the inner, {e:?}"
        );
        assert_eq!(
            probe(1),
            pick(None, v("a"), None, v("a")),
            "nested, outer start, {e:?}"
        );
        assert_eq!(
            probe(8),
            pick(None, None, v("a"), v("a")),
            "nested, outer end, {e:?}"
        );

        let pair: Calls<'_> = &[(1..8, v("a"), e), (3..5, v("b"), e), (5..7, v("c"), e)];
        let between = typed_at_seam(store, "-abcdefg-", "link", pair, 5);
        if none {
            assert_one_of(&between, &[None, v("a")], "between two nested values, None");
        } else {
            assert_eq!(
                between,
                pick(None, v("c"), v("b"), v("c")),
                "between two nested values, {e:?}"
            );
        }

        let left_first: Calls<'_> = &[(1..3, v("a"), e), (3..6, v("b"), e)];
        let right_first: Calls<'_> = &[(3..6, v("b"), e), (1..3, v("a"), e)];
        let seam = pick(None, v("b"), v("a"), v("b"));
        assert_eq!(
            typed_at_seam(store, "-hello-", "link", left_first, 3),
            seam,
            "abutting values, left first, {e:?}"
        );
        let got = typed_at_seam(store, "-hello-", "link", right_first, 3);
        if both {
            assert_one_of(
                &got,
                &[v("a"), v("b")],
                "abutting values, right first, Both",
            );
        } else {
            assert_eq!(got, seam, "abutting values, right first, {e:?}");
        }

        let cleared: Calls<'_> = &[(1..6, on(), e), (3..5, None, e)];
        let mut probe = |at| typed_at_seam(store, "-hello-", "bold", cleared, at);
        let clear_start = probe(3);
        if none {
            assert_one_of(&clear_start, &[None, on()], "cleared, its start, None");
        } else {
            assert_eq!(
                clear_start,
                pick(None, None, on(), None),
                "cleared, its start, {e:?}"
            );
        }
        let clear_end = probe(5);
        if none || both {
            assert_one_of(&clear_end, &[None, on()], "cleared, its end, {e:?}");
        } else {
            assert_eq!(
                clear_end,
                pick(None, on(), None, None),
                "cleared, its end, {e:?}"
            );
        }
        assert_eq!(probe(4), None, "cleared, inside the clearing, {e:?}");
        assert_eq!(probe(2), on(), "cleared, inside the run, {e:?}");
        assert_eq!(
            probe(1),
            pick(None, on(), None, on()),
            "cleared, the run's start, {e:?}"
        );
        assert_eq!(
            probe(6),
            pick(None, None, on(), on()),
            "cleared, the run's end, {e:?}"
        );
    }
    check_spans(store);
}

/// Store-defined case 3 of [`Store::mark`]: one name marked with
/// different expansions over time. An earlier call's expansion may still
/// decide at its edges, so text typed there may get a value the name held
/// before, even one since cleared; and where the two sides' latest calls
/// passed different expansions, which decides is the store's (per name,
/// the latest; per element or per call, each side's own). Either answer
/// passes there. Inside a run, and at edges no earlier call reaches, the
/// rule is exact.
pub fn typing_where_a_name_changed_expansion_between_calls(store: &mut dyn Store) {
    layout(store);
    let on = || Some(Scalar::Bool(true));
    let tail: Calls<'_> = &[(1..6, on(), Expand::After), (4..6, None, Expand::None)];
    let mut probe = |at| typed_at_seam(store, "-hello-", "bold", tail, at);
    assert_one_of(&probe(6), &[None, on()], "a cleared tail's end");
    assert_one_of(&probe(4), &[on(), None], "where the run meets the clearing");
    assert_eq!(probe(5), None, "inside the clearing");
    assert_eq!(probe(1), None, "the run's start");

    let again: Calls<'_> = &[(1..6, on(), Expand::After), (1..6, on(), Expand::None)];
    let mut probe = |at| typed_at_seam(store, "-hello-", "bold", again, at);
    assert_one_of(&probe(6), &[None, on()], "a re-marked run's end");
    assert_eq!(probe(3), on(), "inside a re-marked run");
    assert_eq!(probe(1), None, "a re-marked run's start");

    let gone: Calls<'_> = &[(1..6, on(), Expand::Before), (1..6, None, Expand::None)];
    let mut probe = |at| typed_at_seam(store, "-hello-", "bold", gone, at);
    assert_one_of(&probe(1), &[None, on()], "a cleared run's start");
    assert_eq!(probe(3), None, "inside a cleared run");
    assert_eq!(probe(6), None, "a cleared run's end");
    check_spans(store);
}

fn typed_after_deleting(
    store: &mut dyn Store,
    text: &str,
    calls: &[(Range<usize>, &str, Option<Scalar>, Expand)],
    gone: Range<usize>,
    at: usize,
) -> MarkSet {
    let base = store.len() + 1;
    store.insert_block(store.len(), &paragraph()).unwrap();
    store.insert_text(base, text).unwrap();
    for (range, name, value, expand) in calls {
        store
            .mark(
                base + range.start..base + range.end,
                name,
                value.clone(),
                *expand,
            )
            .unwrap();
    }
    store.delete(base + gone.start, gone.len()).unwrap();
    store.insert_text(base + at, "X").unwrap();
    effective(&store.marks_at(base + at))
}

/// Store-defined case 4 of [`Store::mark`]: text typed where deleted
/// elements lie between its neighbors may get what the calls reaching
/// some place among them give, not the rule's answer over the neighbors.
/// Each probe accepts the rule's answer and what a store placing the text
/// among the deleted elements gives; the same marks made after the
/// deletion, with nothing deleted between, pin the rule exactly.
pub fn typing_where_deleted_elements_lie_between_the_neighbors(store: &mut dyn Store) {
    layout(store);
    let em = || Some(Scalar::Bool(true));
    let link = || Some(Scalar::from("x"));
    let has = |marks: &MarkSet, name: &str| marks.get(name).cloned();

    let calls = [
        (1..2, "em", em(), Expand::After),
        (4..7, "link", link(), Expand::Before),
    ];
    let got = typed_after_deleting(store, "-abcdef-", &calls, 2..4, 2);
    assert_one_of(&has(&got, "em"), &[em(), None], "em, deleted between");
    assert_one_of(&has(&got, "link"), &[link(), None], "link, deleted between");
    assert!(
        got.contains_key("em") || got.contains_key("link"),
        "the text lands somewhere between the two runs: {got:?}"
    );
    let base = store.len() + 1;
    store.insert_block(store.len(), &paragraph()).unwrap();
    store.insert_text(base, "-abcdef-").unwrap();
    store.delete(base + 2, 2).unwrap();
    store
        .mark(base + 1..base + 2, "em", em(), Expand::After)
        .unwrap();
    store
        .mark(base + 2..base + 5, "link", link(), Expand::Before)
        .unwrap();
    store.insert_text(base + 2, "X").unwrap();
    let mut both = MarkSet::new();
    both.insert("em".into(), Scalar::Bool(true));
    both.insert("link".into(), Scalar::from("x"));
    assert_eq!(
        effective(&store.marks_at(base + 2)),
        both,
        "nothing deleted between: the rule, exactly"
    );

    let calls = [(3..4, "em", em(), Expand::After)];
    let got = typed_after_deleting(store, "-abcde-", &calls, 3..4, 3);
    assert_one_of(&has(&got, "em"), &[None, em()], "a wholly deleted run");

    let calls = [
        (1..3, "em", em(), Expand::After),
        (4..7, "link", link(), Expand::Before),
    ];
    let got = typed_after_deleting(store, "-abcdefg-", &calls, 7..8, 3);
    assert_eq!(
        has(&got, "em"),
        em(),
        "the em run's end, nothing deleted there"
    );
    let got = typed_after_deleting(store, "-abcdefg-", &calls, 1..2, 4);
    assert_eq!(has(&got, "link"), link(), "inside the link run");
    check_spans(store);
}

/// A splice patch carries exactly the marks the inserted text has.
pub fn a_splice_patch_carries_the_marks_the_text_got(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello").unwrap();
    store
        .mark(2..5, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.begin_log();
    store.insert_text(3, "in").unwrap();
    store.insert_text(1, "out").unwrap();
    let patches = store.take_patches();
    assert_eq!(
        patches,
        vec![
            Patch {
                obj: l.content.clone(),
                path: content_path(&l),
                action: PatchAction::SpliceText {
                    index: 3,
                    text: "in".into(),
                    marks: bold()
                }
            },
            Patch {
                obj: l.content.clone(),
                path: content_path(&l),
                action: PatchAction::SpliceText {
                    index: 1,
                    text: "out".into(),
                    marks: MarkSet::new()
                }
            },
        ]
    );
    for pos in [6, 7] {
        assert_eq!(effective(&store.marks_at(pos)), bold());
    }
}

/// Maps hold scalars and objects; keys read back sorted; a delete is
/// idempotent.
pub fn maps_hold_scalars_and_objects(store: &mut dyn Store) {
    let l = layout(store);
    store.put(&l.meta, "b", Scalar::from("two")).unwrap();
    store.put(&l.meta, "a", Scalar::Int(1)).unwrap();
    assert_eq!(store.keys(&l.meta), vec!["a", "b"]);
    assert_eq!(
        store.get(&l.meta, At::Key("b")),
        Some(Entry::Scalar(Scalar::from("two")))
    );
    assert_eq!(
        store.get_all(&l.meta, At::Key("b")),
        vec![Entry::Scalar(Scalar::from("two"))]
    );
    assert!(store.get_all(&l.meta, At::Key("none")).is_empty());
    let sub = store.put_object(&l.meta, "sub", Kind::Map).unwrap();
    assert_eq!(
        store.get(&l.meta, At::Key("sub")),
        Some(Entry::Object(sub.clone(), Kind::Map))
    );
    assert_eq!(store.object_kind(&sub), Some(Kind::Map));
    assert_eq!(
        store.path_of(&sub),
        Some(vec![
            (ObjectId::root(), key("meta")),
            (l.meta.clone(), key("sub"))
        ])
    );
    store.put(&sub, "deep", Scalar::Bool(true)).unwrap();
    let mut expect = Map::new();
    expect.insert("a".into(), Value::from(1i64));
    expect.insert("b".into(), Value::from("two"));
    let mut deep = Map::new();
    deep.insert("deep".into(), Value::from(true));
    expect.insert("sub".into(), Value::Map(deep));
    assert_eq!(store.hydrate(&l.meta), Ok(Value::Map(expect)));
    store.put(&l.meta, "b", Scalar::from("three")).unwrap();
    assert_eq!(
        store.get(&l.meta, At::Key("b")),
        Some(Entry::Scalar(Scalar::from("three")))
    );
    store.delete_key(&l.meta, At::Key("b")).unwrap();
    assert_eq!(store.get(&l.meta, At::Key("b")), None);
    assert_eq!(
        store.delete_key(&l.meta, At::Key("b")),
        Ok(()),
        "deleting an absent key is fine"
    );
    assert_eq!(store.keys(&l.meta), vec!["a", "sub"]);
}

/// A whole-object put makes a new object; the one it replaced is no
/// longer reachable from the root.
pub fn a_replaced_object_has_no_path(store: &mut dyn Store) {
    let l = layout(store);
    let a = store.put_object(&l.meta, "x", Kind::Map).unwrap();
    let b = store.put_object(&l.meta, "x", Kind::Map).unwrap();
    assert_ne!(a, b);
    assert_eq!(store.path_of(&a), None);
    assert_eq!(
        store.path_of(&b),
        Some(vec![
            (ObjectId::root(), key("meta")),
            (l.meta.clone(), key("x"))
        ])
    );
    store.put(&l.meta, "x", Scalar::Null).unwrap();
    assert_eq!(store.path_of(&b), None);
    store.delete_key(&l.meta, At::Key("x")).unwrap();
    assert_eq!(store.get(&l.meta, At::Key("x")), None);
}

/// A deleted block marker, and every object under it, has no path:
/// the last marker, deleted with nothing after it, as well as one with
/// text after it; and the markers that stay keep theirs.
pub fn a_deleted_marker_and_what_hangs_from_it_have_no_path(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "ab").unwrap();
    let (middle, _) = store.insert_block(3, &paragraph()).unwrap();
    store.insert_text(4, "cd").unwrap();
    let (last, under_last) = store.insert_block(6, &paragraph()).unwrap();
    store.commit();
    assert_eq!(store.path_of(&last), Some(marker_path(&l, 6)));
    let attrs = &under_last
        .iter()
        .find(|(k, _)| k == "attrs")
        .expect("the paragraph's attrs map")
        .1;
    let mut attrs_path = marker_path(&l, 6);
    attrs_path.push((last.clone(), key("attrs")));
    assert_eq!(store.path_of(attrs), Some(attrs_path));

    store.delete(6, 1).unwrap();
    assert_eq!(store.path_of(&last), None, "the last marker, deleted");
    assert_eq!(store.path_of(attrs), None, "an object under it");
    store.commit();
    assert_eq!(store.path_of(&last), None, "and after a commit");
    assert_eq!(store.path_of(&middle), Some(marker_path(&l, 3)));

    store.delete(3, 1).unwrap();
    assert_eq!(store.path_of(&middle), None, "one with text after it");
    assert_eq!(store.path_of(&l.root_block), Some(marker_path(&l, 0)));
}

/// A value tree goes in whole and reads back whole.
pub fn put_tree_creates_the_whole_tree(store: &mut dyn Store) {
    let l = layout(store);
    let mut style = Map::new();
    style.insert("striped".into(), Value::from(true));
    let mut table = Map::new();
    table.insert("caption".into(), Value::from("Findings"));
    table.insert("style".into(), Value::Map(style));
    table.insert(
        "rows".into(),
        Value::List(vec![Value::from("r1"), Value::from("r2")]),
    );
    let value = Value::Map(table);
    let id = store.put_tree(&l.objects, "table:1", &value).unwrap();
    assert_eq!(store.hydrate(&id), Ok(value.clone()));
    assert_eq!(store.object_kind(&id), Some(Kind::Map));
    let rows = object_id(store, &id, "rows");
    assert_eq!(store.object_kind(&rows), Some(Kind::List));
    assert_eq!(store.list_ids(&rows).len(), 2);
    assert_eq!(store.list_ids(&rows).len(), 2);
    assert_eq!(
        store.path_of(&rows),
        Some(vec![
            (ObjectId::root(), key("objects")),
            (l.objects.clone(), key("table:1")),
            (id.clone(), key("rows")),
        ])
    );
    assert_eq!(
        store.put_tree(&l.objects, "n", &Value::from(1i64)),
        Err(StoreError::NotAnObject)
    );
    let list = store
        .put_tree(&l.objects, "list", &Value::List(vec![Value::from(1i64)]))
        .unwrap();
    assert_eq!(store.object_kind(&list), Some(Kind::List));
    assert_eq!(
        store.hydrate(&list),
        Ok(Value::List(vec![Value::from(1i64)]))
    );
}

/// List elements keep their identity while neighbors come and go.
pub fn lists_keep_identity_across_neighbor_edits(store: &mut dyn Store) {
    let l = layout(store);
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    let a = store.list_insert(&rows, 0, Scalar::from("a")).unwrap();
    let b = store.list_insert(&rows, 1, Scalar::from("b")).unwrap();
    let c = store.list_insert(&rows, 2, Scalar::from("c")).unwrap();
    assert_ne!(a, b);
    assert_ne!(b, c);
    assert_eq!(store.list_ids(&rows).len(), 3);
    assert_eq!(
        store.get(&rows, At::Index(1)),
        Some(Entry::Scalar(Scalar::from("b")))
    );
    assert_eq!(store.list_ids(&rows), vec![a.clone(), b.clone(), c.clone()]);
    store.delete_key(&rows, At::Index(0)).unwrap();
    assert_eq!(
        store.get(&rows, At::Index(0)),
        Some(Entry::Scalar(Scalar::from("b")))
    );
    assert_eq!(store.list_ids(&rows), vec![b.clone(), c.clone()]);
    let d = store.list_insert(&rows, 2, Scalar::from("d")).unwrap();
    assert_eq!(store.list_ids(&rows), vec![b, c, d]);
    assert_eq!(
        store.list_insert(&rows, 9, Scalar::Null),
        Err(StoreError::InvalidIndex(9))
    );
    assert_eq!(
        store.delete_key(&rows, At::Index(9)),
        Err(StoreError::InvalidIndex(9))
    );
    assert_eq!(store.get(&rows, At::Index(3)), None);
    assert_eq!(store.get(&rows, At::Key("0")), None, "a list has no keys");
    assert_eq!(
        store.hydrate(&rows),
        Ok(Value::List(vec![
            Value::from("b"),
            Value::from("c"),
            Value::from("d")
        ]))
    );
    assert_eq!(store.list_ids(&l.meta).len(), 0, "a map has no list length");
    assert_eq!(store.get(&l.meta, At::Index(0)), None);
    assert!(store.list_ids(&l.meta).is_empty());
}

/// Every scalar variant survives a map put and a list insert.
pub fn every_scalar_round_trips(store: &mut dyn Store) {
    let l = layout(store);
    let list = store.put_object(&l.meta, "list", Kind::List).unwrap();
    let all = [
        Scalar::Str("s".into()),
        Scalar::Int(-7),
        Scalar::Uint(7),
        Scalar::F64(1.5),
        Scalar::Bool(false),
        Scalar::Bytes(vec![1, 2, 3]),
        Scalar::Counter(3),
        Scalar::Timestamp(1_700_000_000_000),
        Scalar::Null,
    ];
    for (i, scalar) in all.iter().enumerate() {
        let k = format!("k{i}");
        store.put(&l.meta, &k, scalar.clone()).unwrap();
        assert_eq!(
            store.get(&l.meta, At::Key(&k)),
            Some(Entry::Scalar(scalar.clone())),
            "{scalar:?} through a map"
        );
        store.list_insert(&list, i, scalar.clone()).unwrap();
        assert_eq!(
            store.get(&list, At::Index(i)),
            Some(Entry::Scalar(scalar.clone())),
            "{scalar:?} through a list"
        );
        store
            .mark(0..1, &k, Some(scalar.clone()), Expand::None)
            .unwrap();
    }
    let hydrated = store.hydrate(&list).unwrap();
    let expect: Vec<Value> = all.iter().cloned().map(Value::Scalar).collect();
    assert_eq!(hydrated, Value::List(expect));
}

/// A new block marker takes marks as text inserted in its place does
/// (the rule in [`Store::mark`]): inside a run it joins the run, and at a
/// run's end it joins only a mark that expands there.
pub fn a_new_marker_takes_marks_as_inserted_text_does(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "abcdef").unwrap();
    store
        .mark(1..7, "both", Some(Scalar::Bool(true)), Expand::Both)
        .unwrap();
    store
        .mark(1..4, "none", Some(Scalar::from("n")), Expand::None)
        .unwrap();
    store.commit();
    store.insert_block(3, &paragraph()).unwrap();
    assert_eq!(
        store.marks_at(3),
        marks(&[("both", Scalar::Bool(true)), ("none", Scalar::from("n"))]),
        "inside both runs"
    );
    store.insert_block(5, &paragraph()).unwrap();
    assert_eq!(
        store.marks_at(5),
        marks(&[("both", Scalar::Bool(true))]),
        "at the end of the run that does not expand"
    );
}

/// The one text sequence goes at a key of the root and nowhere else: a
/// text put under any other map is `Unsupported` and changes nothing, and
/// once the sequence is there, a second one is refused too.
pub fn a_text_sequence_goes_only_at_a_key_of_the_root(store: &mut dyn Store) {
    let root = ObjectId::root();
    let meta = store.put_object(&root, "meta", Kind::Map).unwrap();
    assert!(matches!(
        store.put_object(&meta, "text", Kind::Text),
        Err(StoreError::Unsupported(_))
    ));
    assert_eq!(store.get(&meta, At::Key("text")), None);
    let content = store.put_object(&root, "content", Kind::Text).unwrap();
    assert_eq!(store.root("content"), Some(content));
    let (marker, created) = store.insert_block(0, &paragraph()).unwrap();
    let attrs = &created.iter().find(|(k, _)| k == "attrs").unwrap().1;
    for (map, key) in [(&marker, "text"), (attrs, "text"), (&root, "second")] {
        assert!(matches!(
            store.put_object(map, key, Kind::Text),
            Err(StoreError::Unsupported(_))
        ));
    }
    assert_eq!(
        store.path_of(attrs),
        Some(vec![
            (root.clone(), key("content")),
            (store.root("content").unwrap(), PathKey::Index(0)),
            (marker.clone(), key("attrs")),
        ])
    );
}

/// A document nests at most 128 levels of maps and lists below its root
/// (what every store's load takes; reading one deeper whole would
/// overflow the stack): a tree or an object that would go deeper is
/// `Unsupported` and writes nothing, and one that fits goes in.
pub fn objects_nest_no_deeper_than_a_document_may(store: &mut dyn Store) {
    let max = crate::store::read::MAX_NESTING;
    let l = layout(store);
    let deep = |levels: usize| {
        let mut v = Value::empty_map();
        for _ in 1..levels {
            let mut m = Map::new();
            m.insert("in".into(), v);
            v = Value::Map(m);
        }
        v
    };
    store.put_tree(&l.meta, "fits", &deep(max - 1)).unwrap();
    assert!(matches!(
        store.put_tree(&l.meta, "too", &deep(max)),
        Err(StoreError::Unsupported(_))
    ));
    assert_eq!(store.get(&l.meta, At::Key("too")), None);
    let mut at = l.objects.clone();
    for _ in 1..max {
        at = store.put_object(&at, "in", Kind::Map).unwrap();
    }
    assert!(matches!(
        store.put_object(&at, "in", Kind::List),
        Err(StoreError::Unsupported(_))
    ));
    let (_, created) = store.insert_block(1, &paragraph()).unwrap();
    assert_eq!(created.len(), 2);
    let mut block = paragraph();
    block.insert("deep".into(), deep(max - 1));
    assert!(matches!(
        store.insert_block(1, &block),
        Err(StoreError::Unsupported(_))
    ));
    assert_eq!(store.len(), 2, "the refused block went nowhere");
}

/// Positions, lengths and indices at the far end of `usize` are refused
/// (or, for a read, answer nothing) and change nothing, never overflow:
/// a caller's length computed by a subtraction that wrapped arrives
/// here as such a number.
pub fn extreme_positions_and_lengths_are_refused(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "abc").unwrap();
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    store.list_insert(&rows, 0, Scalar::Int(1)).unwrap();
    store.commit();
    let before = store.spans();
    let max = usize::MAX;
    assert!(matches!(
        store.delete(2, max),
        Err(StoreError::InvalidRange(_))
    ));
    assert!(matches!(
        store.delete(max, 1),
        Err(StoreError::InvalidRange(_))
    ));
    assert!(matches!(
        store.delete(max, max),
        Err(StoreError::InvalidRange(_))
    ));
    assert!(matches!(
        store.insert_text(max, "x"),
        Err(StoreError::InvalidPosition(_))
    ));
    assert!(matches!(
        store.insert_block(max, &paragraph()),
        Err(StoreError::InvalidPosition(_))
    ));
    assert!(matches!(
        store.mark(2..max, "bold", Some(Scalar::Bool(true)), Expand::After),
        Err(StoreError::InvalidRange(_))
    ));
    assert!(matches!(
        store.mark(max..max, "bold", None, Expand::After),
        Err(StoreError::InvalidRange(_))
    ));
    assert!(matches!(
        store.cursor_at(max, Side::After),
        Err(StoreError::InvalidPosition(_))
    ));
    assert!(store.element_at(max).is_none());
    assert!(store.marks_at(max).is_empty());
    assert!(store.element_ids(max - 1..max).is_empty());
    assert_eq!(store.element_ids(2..max).len(), 2);
    assert!(matches!(
        store.list_insert(&rows, max, Scalar::Int(2)),
        Err(StoreError::InvalidIndex(_))
    ));
    assert!(matches!(
        store.delete_key(&rows, At::Index(max)),
        Err(StoreError::InvalidIndex(_))
    ));
    assert!(store.get(&rows, At::Index(max)).is_none());
    assert_eq!(store.spans(), before);
    assert_eq!(store.list_ids(&rows).len(), 1);
}

/// The sequence does not hydrate; unknown objects answer nothing; the
/// wrong kind of object is refused.
pub fn wrong_objects_are_refused(store: &mut dyn Store) {
    let l = layout(store);
    assert!(matches!(
        store.hydrate(&l.content),
        Err(StoreError::Unsupported(_))
    ));
    let unknown: ObjectId = "999@nobody".parse().unwrap();
    assert!(store.hydrate(&unknown).is_err());
    assert_eq!(store.object_kind(&unknown), None);
    assert_eq!(store.get(&unknown, At::Key("k")), None);
    assert!(store.keys(&unknown).is_empty());
    assert_eq!(store.path_of(&unknown), None);
    assert!(store.put(&unknown, "k", Scalar::Null).is_err());
    let list = store.put_object(&l.meta, "list", Kind::List).unwrap();
    assert!(
        store.put(&list, "k", Scalar::Null).is_err(),
        "a key put on a list"
    );
    assert!(
        store.list_insert(&l.meta, 0, Scalar::Null).is_err(),
        "a list insert on a map"
    );
    assert_eq!(store.get(&list, At::Key("k")), None);
    assert!(store.keys(&list).is_empty());
}

/// A cursor names an element and follows it through edits; `Start` and
/// `End` are what they say; an `After` cursor's string is its element's.
pub fn cursors_name_elements_and_survive_edits(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let id = store.element_ids(3..4)[0].clone();
    let c = store.cursor_at(3, Side::After).unwrap();
    assert_eq!(c, Cursor::after(&id));
    assert_eq!(c.to_string(), id.to_string());
    assert_eq!(c.to_string().parse::<Cursor>().unwrap(), c);
    assert_eq!(store.position(&c), Ok(3));
    store.insert_text(1, "XX").unwrap();
    assert_eq!(store.position(&c), Ok(5));
    store.delete(1, 2).unwrap();
    assert_eq!(store.position(&c), Ok(3));
    assert_eq!(store.position(&Cursor::Start), Ok(0));
    assert_eq!(store.position(&Cursor::End), Ok(6));
    assert_eq!(store.cursor_at(6, Side::After), Ok(Cursor::End));
    assert_eq!(store.cursor_at(6, Side::Before), Ok(Cursor::End));
    assert_eq!(
        store.cursor_at(7, Side::After),
        Err(StoreError::InvalidPosition(7))
    );
    store.insert_text(6, "!").unwrap();
    assert_eq!(
        store.position(&Cursor::End),
        Ok(7),
        "End follows the length"
    );
    let before = store.cursor_at(3, Side::Before).unwrap();
    assert_eq!(before, Cursor::At(id.clone(), Side::Before));
    assert_eq!(before.to_string(), format!("-{id}"));
    assert_eq!(
        store.position(&before),
        Ok(3),
        "a live element, either side"
    );
    let unknown: Cursor = "999@nobody".parse().unwrap();
    assert!(matches!(
        store.position(&unknown),
        Err(StoreError::InvalidCursor(_))
    ));
}

/// An `After` cursor on a deleted element resolves to the next
/// surviving element, through further deletions, to the end when nothing
/// follows.
///
/// `After` only: it is the one side a model makes cursors with. Where a
/// deleted element's `Before` cursor lands is store-defined (see
/// [`Cursor`]); the in-memory store pins its own answer in its unit
/// tests. So is whether text typed later at the deleted run's place
/// counts before it: both answers pass at the end, and the in-memory
/// store and Automerge (before) pin theirs in their own tests.
pub fn a_cursor_on_a_deleted_element_resolves_to_its_neighbor(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let e = store.cursor_at(2, Side::After).unwrap();
    store.delete(2, 1).unwrap();
    assert_eq!(text(store), "\u{fffc}hllo");
    assert_eq!(store.position(&e), Ok(2), "the l that followed");
    store.delete(2, 2).unwrap();
    assert_eq!(text(store), "\u{fffc}ho");
    assert_eq!(store.position(&e), Ok(2), "through the deleted ls to the o");
    store.delete(2, 1).unwrap();
    assert_eq!(store.position(&e), Ok(2), "nothing follows: the end");
    assert_eq!(store.position(&e), Ok(store.len()));
    store.insert_text(2, "Z").unwrap();
    let got = store.position(&e);
    assert!(
        got == Ok(2) || got == Ok(3),
        "text appended at the deleted run's place: the cursor is at one \
         end of it, 2 or 3, not {got:?}"
    );
}

/// Text inserted at a deleted element's place sits on one side of it,
/// and which is the store's ([`Cursor`]): the cursor resolves to one end
/// of the inserted text, the new text (after) or the old neighbor
/// (before). Nothing else moves it: typing elsewhere, before or after the
/// place, shifts it as it shifts any position.
pub fn text_typed_at_a_deleted_place_sits_on_one_side_of_it(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let e = store.cursor_at(2, Side::After).unwrap();
    store.delete(2, 1).unwrap();
    store.insert_text(2, "Q").unwrap();
    assert_eq!(text(store), "\u{fffc}hQllo");
    let at = store.position(&e).unwrap();
    assert!(at == 2 || at == 3, "the Q or the l, not {at}");
    store.insert_text(1, "AB").unwrap();
    store.insert_text(7, "Z").unwrap();
    assert_eq!(text(store), "\u{fffc}ABhQllZo");
    assert_eq!(store.position(&e), Ok(at + 2), "typing elsewhere shifts it");
    let first = store.cursor_at(1, Side::Before).unwrap();
    store.delete(1, 1).unwrap();
    assert_eq!(store.position(&first), Ok(0), "Before at the front is 0");
}

/// A cursor that names no element of the sequence is `InvalidCursor`,
/// on either side, whatever its string: not the store's id form at all,
/// empty, starting with a multi-byte character, or the id of an object
/// that is not a block marker. Never a panic. At a version too, on a
/// store with the `history` capability.
pub fn cursors_that_name_no_element_are_refused(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "abc").unwrap();
    let v = store.version();
    let attrs = object_id(store, &l.root_block, "attrs");
    let mut ids: Vec<String> = [
        "",
        "é",
        "é@00",
        "@",
        "1@",
        "-",
        "--1@00",
        "_root",
        "x@y@z",
        "18446744073709551616@00",
    ]
    .map(String::from)
    .to_vec();
    ids.extend([&l.content, &l.meta, &l.objects, &attrs].map(|o| o.as_str().to_owned()));
    for id in ids {
        for side in [Side::After, Side::Before] {
            let c = Cursor::At(ElementId::from(id.as_str()), side);
            let now = store.position(&c);
            assert!(
                matches!(now, Err(StoreError::InvalidCursor(_))),
                "{c:?} resolved to {now:?}"
            );
            if store.capabilities().history {
                let then = store.position_at_version(&c, &v);
                assert!(
                    matches!(then, Err(StoreError::InvalidCursor(_))),
                    "{c:?} at a version resolved to {then:?}"
                );
            }
        }
    }
}

/// An `After` cursor on an element deleted by a version with nothing
/// visible after it reads at that version as the length then, as such a
/// cursor reads now; one on an element made after the version is
/// `InvalidCursor` there. Only on a store with the `history` capability.
pub fn a_deleted_tail_reads_as_the_length_at_a_version(store: &mut dyn Store) {
    if !store.capabilities().history {
        return;
    }
    layout(store);
    store.insert_text(1, "abc").unwrap();
    store.commit();
    let c = store.cursor_at(3, Side::After).unwrap();
    store.delete(3, 1).unwrap();
    let v = store.version();
    assert_eq!(text(store), "\u{fffc}ab");
    assert_eq!(store.position_at_version(&c, &v), Ok(3), "at the present");
    store.insert_text(3, "more").unwrap();
    store.commit();
    let later = store.cursor_at(3, Side::After).unwrap();
    assert_eq!(
        store.position_at_version(&c, &v),
        Ok(3),
        "the length then, with text typed at its place since"
    );
    assert!(matches!(
        store.position_at_version(&later, &v),
        Err(StoreError::InvalidCursor(_))
    ));
}

/// At-version reads at the present answer as the plain reads do. Only on
/// a store with the `history` capability; see
/// [`version_reads_answer_only_with_the_history_capability`] for one
/// without.
pub fn reads_at_the_current_version_match_the_present(store: &mut dyn Store) {
    if !store.capabilities().history {
        return;
    }
    layout(store);
    store.insert_text(1, "hello").unwrap();
    let v = store.version();
    let c = store.cursor_at(3, Side::After).unwrap();
    assert_eq!(store.cursor_at_version(3, Side::After, &v), Ok(c.clone()));
    assert_eq!(store.position_at_version(&c, &v), Ok(3));
    assert_eq!(store.cursor_at_version(6, Side::After, &v), Ok(Cursor::End));
    assert_eq!(
        store.cursor_at_version(7, Side::After, &v),
        Err(StoreError::InvalidPosition(7))
    );
    assert_eq!(store.position_at_version(&Cursor::End, &v), Ok(6));
}

/// At-version reads at an earlier version see the sequence as it stood
/// then: its length, the element at each place (one deleted since
/// included), and where a cursor was. A model's
/// `cursor_at_version` / `position_at_version` are these. Only on a store
/// with the `history` capability.
pub fn reads_at_an_earlier_version_see_the_sequence_as_it_was(store: &mut dyn Store) {
    if !store.capabilities().history {
        return;
    }
    layout(store);
    store.insert_text(1, "abc").unwrap();
    let v = store.version();
    let then = store.element_ids(0..4);
    store.insert_text(1, "XY").unwrap();
    store.commit();
    store.delete(5, 1).unwrap();
    store.commit();
    assert_eq!(text(store), "\u{fffc}XYab");

    assert_eq!(
        store.cursor_at_version(4, Side::After, &v),
        Ok(Cursor::End),
        "the length then"
    );
    assert_eq!(
        store.cursor_at_version(5, Side::After, &v),
        Err(StoreError::InvalidPosition(5)),
        "past the end then, though not now"
    );
    assert_eq!(
        store.cursor_at_version(3, Side::After, &v),
        Ok(Cursor::At(then[3].clone(), Side::After)),
        "the c, deleted since"
    );
    assert_eq!(
        store.cursor_at_version(1, Side::After, &v),
        Ok(Cursor::At(then[1].clone(), Side::After)),
        "the a, not the X inserted before it since"
    );
    let b = Cursor::At(then[2].clone(), Side::After);
    assert_eq!(store.position(&b), Ok(4));
    assert_eq!(store.position_at_version(&b, &v), Ok(2));
    assert_eq!(store.position_at_version(&Cursor::End, &v), Ok(4));
    assert_eq!(store.position_at_version(&Cursor::Start, &v), Ok(0));
    store.insert_text(1, "Q").unwrap();
    store.abandon();
    assert_eq!(
        store.position_at_version(&b, &v),
        Ok(2),
        "an abandoned insert leaves nothing to take back"
    );
    assert_eq!(store.cursor_at_version(4, Side::After, &v), Ok(Cursor::End));
}

/// The `history` capability decides whether the `_at_version` reads
/// answer at all: without it both are `Unsupported` at every version,
/// the current one and the plain `Start` / `End` cursors included, and an
/// abandoned edit changes nothing about that; with it both answer, here
/// at the current version and at the version before an edit.
pub fn version_reads_answer_only_with_the_history_capability(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "abc").unwrap();
    let before = store.version();
    store.insert_text(1, "X").unwrap();
    let now = store.version();
    let c = store.cursor_at(2, Side::After).unwrap();
    let reads = |store: &dyn Store| {
        [&before, &now].map(|v| {
            (
                store.cursor_at_version(2, Side::After, v),
                store.position_at_version(&c, v),
                store.position_at_version(&Cursor::Start, v),
                store.position_at_version(&Cursor::End, v),
            )
        })
    };
    if store.capabilities().history {
        let [then, present] = reads(store);
        assert_eq!(present.0, Ok(c.clone()));
        assert_eq!(present.1, Ok(2));
        assert_eq!(present.3, Ok(5));
        assert_eq!(then.1, Ok(1), "the a, before the X went in ahead of it");
        assert_eq!(then.2, Ok(0));
        assert_eq!(then.3, Ok(4));
        assert!(matches!(then.0, Ok(Cursor::At(_, Side::After))));
        assert_ne!(then.0, Ok(c.clone()), "the b stood at 2 then");
    } else {
        store.insert_text(1, "Q").unwrap();
        store.abandon();
        for (cursor, at, start, end) in reads(store) {
            assert!(
                matches!(cursor, Err(StoreError::Unsupported(_))),
                "{cursor:?}"
            );
            assert!(matches!(at, Err(StoreError::Unsupported(_))), "{at:?}");
            assert!(
                matches!(start, Err(StoreError::Unsupported(_))),
                "{start:?}"
            );
            assert!(matches!(end, Err(StoreError::Unsupported(_))), "{end:?}");
        }
    }
}

/// The version moves once per commit that had something to commit.
pub fn the_version_moves_only_with_a_commit_that_did_something(store: &mut dyn Store) {
    layout(store);
    let v0 = store.version();
    assert_eq!(store.version(), v0);
    store.commit();
    assert_eq!(store.version(), v0, "an empty commit moves nothing");
    store.insert_text(1, "a").unwrap();
    let v1 = store.version();
    assert_ne!(v1, v0);
    assert_eq!(store.version(), v1);
    store.put(&ObjectId::root(), "k", Scalar::Null).unwrap();
    store.commit();
    let v2 = store.version();
    assert_ne!(v2, v1);
    store.insert_text(1, "b").unwrap();
    store.abandon();
    assert_eq!(
        store.version(),
        v2,
        "an abandoned transaction moves nothing"
    );
}

/// A put of the scalar a key already holds is no change: no op, no
/// patch, and the version stays where it was, so a caller that asks "has
/// anything happened since" hears no. A different scalar is a change even
/// when it reads alike (`Uint(1)` over `Int(1)`). `F64` is left out: a
/// `NaN` or a zero of the other sign is store-defined (trait docs).
pub fn a_put_of_the_value_already_there_is_no_change(store: &mut dyn Store) {
    let l = layout(store);
    let held = [
        ("str", Scalar::from("same")),
        ("int", Scalar::Int(1)),
        ("uint", Scalar::Uint(1)),
        ("bool", Scalar::Bool(true)),
        ("bytes", Scalar::Bytes(vec![1, 2])),
        ("counter", Scalar::Counter(5)),
        ("time", Scalar::Timestamp(7)),
        ("null", Scalar::Null),
    ];
    for (k, v) in &held {
        store.put(&l.meta, k, v.clone()).unwrap();
    }
    store.commit();
    let v = store.version();
    let meta = store.hydrate(&l.meta).unwrap();

    for (k, v) in &held {
        store.put(&l.meta, k, v.clone()).unwrap();
    }
    store.commit();
    assert_eq!(store.version(), v, "putting what is there moves nothing");
    assert_eq!(store.hydrate(&l.meta), Ok(meta.clone()));

    store.begin_log();
    store.put(&l.meta, "str", Scalar::from("same")).unwrap();
    store.put(&l.meta, "int", Scalar::Uint(1)).unwrap();
    store.put(&l.meta, "bool", Scalar::Bool(true)).unwrap();
    let patches = store.take_patches();
    assert_eq!(patches.len(), 1, "{patches:?}");
    assert_eq!(patches[0].obj, l.meta);
    assert_eq!(
        patches[0].action,
        PatchAction::PutMap {
            key: "int".into(),
            value: Entry::Scalar(Scalar::Uint(1)),
        }
    );
    let v2 = store.version();
    assert_ne!(v2, v, "a different scalar is a change");

    store.begin_log();
    store.put(&l.meta, "str", Scalar::from("new")).unwrap();
    store.put(&l.meta, "str", Scalar::from("new")).unwrap();
    let patches = store.take_patches();
    assert_eq!(patches.len(), 1, "{patches:?}");
    assert_ne!(store.version(), v2);
}

/// `abandon` puts everything back as the last commit left it: content,
/// marks, maps, lists and the version. Identity only where the contract
/// promises it (see [`Store::abandon`]): what the transaction did not
/// delete keeps its id, and what it created is gone. The ids of what it
/// deleted (the `rows` list, two characters) may come back new; the
/// in-memory store and Automerge keep them, and pin that in their own
/// tests.
pub fn abandon_rolls_back_everything_since_the_last_commit(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello").unwrap();
    store.put(&l.meta, "keep", Scalar::from("yes")).unwrap();
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    store.list_insert(&rows, 0, Scalar::from("r0")).unwrap();
    store.commit();
    let v = store.version();
    let spans = store.spans();
    let meta = store.hydrate(&l.meta).unwrap();
    let objects = store.hydrate(&l.objects).unwrap();
    let h = store.cursor_at(1, Side::After).unwrap();
    let h_id = store.element_ids(1..2);

    store.insert_text(1, "XX").unwrap();
    store
        .mark(1..4, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    let (marker, _) = store.insert_block(4, &paragraph()).unwrap();
    store.delete(6, 2).unwrap();
    store.put(&l.meta, "keep", Scalar::from("no")).unwrap();
    store.put(&l.meta, "extra", Scalar::Int(1)).unwrap();
    let sub = store.put_object(&l.meta, "sub", Kind::Map).unwrap();
    store.put(&sub, "k", Scalar::Null).unwrap();
    store.list_insert(&rows, 1, Scalar::from("r1")).unwrap();
    store.delete_key(&rows, At::Index(0)).unwrap();
    store.delete_key(&l.objects, At::Key("rows")).unwrap();
    let tree = store
        .put_tree(&l.objects, "t", &Value::List(vec![Value::from(1i64)]))
        .unwrap();
    assert_ne!(store.spans(), spans);

    store.abandon();
    assert_eq!(store.spans(), spans);
    assert_eq!(store.hydrate(&l.meta), Ok(meta));
    assert_eq!(store.hydrate(&l.objects), Ok(objects));
    let rows_now = object_id(store, &l.objects, "rows");
    assert_eq!(
        store.list_ids(&rows_now).len(),
        1,
        "the list is back, whatever its id"
    );
    assert_eq!(store.list_ids(&rows_now).len(), 1);
    assert_eq!(store.version(), v);
    assert_eq!(store.position(&h), Ok(1), "a survivor's cursor");
    assert_eq!(store.element_ids(1..2), h_id, "a survivor's id");
    assert_eq!(store.path_of(&marker), None);
    assert_eq!(store.path_of(&sub), None);
    assert_eq!(store.path_of(&tree), None);
    assert_eq!(store.len(), 6);
    assert_eq!(effective(&store.marks_at(1)), MarkSet::new());
    store.insert_text(6, "!").unwrap();
    assert_eq!(text(store), "\u{fffc}hello!");
}

/// What `abandon` answers: every element and object the transaction
/// deleted either kept its id (it is where it was) or is named in the
/// answer with the copy that now stands in its place, and nothing the
/// transaction left alone is named. Here the deleted things are
/// characters on both sides of a block marker, the marker and the
/// objects in it, a list element, and a map holding a list with an
/// element. A store that keeps
/// ids (the in-memory store, Automerge) answers nothing.
pub fn abandon_reports_what_it_put_back_under_new_ids(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello").unwrap();
    let (marker, in_marker) = store.insert_block(6, &paragraph()).unwrap();
    store.insert_text(7, "world").unwrap();
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    store.list_insert(&rows, 0, Scalar::from("r0")).unwrap();
    store.list_insert(&rows, 1, Scalar::from("r1")).unwrap();
    let inner = store.put_object(&l.objects, "inner", Kind::Map).unwrap();
    let cells = store.put_object(&inner, "cells", Kind::List).unwrap();
    store.list_insert(&cells, 0, Scalar::from("c0")).unwrap();
    store.commit();
    let seq = store.element_ids(0..store.len());
    let row_ids = store.list_ids(&rows);
    let cell_ids = store.list_ids(&cells);

    store.delete(3, 6).unwrap();
    store.delete_key(&rows, At::Index(0)).unwrap();
    store.delete_key(&l.objects, At::Key("inner")).unwrap();
    let replaced = store.abandon();

    let deleted: Vec<&str> = seq[3..9]
        .iter()
        .map(|id| id.as_str())
        .chain([row_ids[0].as_str(), inner.as_str(), cells.as_str()])
        .chain([cell_ids[0].as_str(), marker.as_str()])
        .chain(in_marker.iter().map(|(_, id)| id.as_str()))
        .collect();
    let mut now: BTreeMap<&str, &str> = BTreeMap::new();
    for r in &replaced {
        let (old, new) = r.as_strs();
        assert!(
            deleted.contains(&old),
            "{old} is reported, which the transaction did not delete"
        );
        assert!(now.insert(old, new).is_none(), "{old} is reported twice");
    }
    let now = |id: &str| now.get(id).copied().unwrap_or(id).to_owned();
    let strings = |ids: Vec<ElementId>| -> Vec<String> {
        ids.iter().map(|id| id.as_str().to_owned()).collect()
    };
    assert_eq!(
        strings(store.element_ids(0..store.len())),
        seq.iter().map(|id| now(id.as_str())).collect::<Vec<_>>(),
        "each element of the sequence, or its copy, where it was"
    );
    assert_eq!(
        store.element_at(6).map(|(e, _)| e),
        Some(Element::Block(ObjectId::from(now(marker.as_str())))),
        "the marker's copy, as an object too"
    );
    assert_eq!(
        strings(store.list_ids(&rows)),
        row_ids
            .iter()
            .map(|id| now(id.as_str()))
            .collect::<Vec<_>>(),
        "the rows, or their copies"
    );
    let marker_now = ObjectId::from(now(marker.as_str()));
    for (key, id) in &in_marker {
        assert_eq!(
            object_id(store, &marker_now, key).as_str(),
            now(id.as_str()),
            "the marker's {key}, or its copy"
        );
    }
    let inner_now = object_id(store, &l.objects, "inner");
    assert_eq!(inner_now.as_str(), now(inner.as_str()), "the map's copy");
    let cells_now = object_id(store, &inner_now, "cells");
    assert_eq!(cells_now.as_str(), now(cells.as_str()), "its list's copy");
    assert_eq!(
        strings(store.list_ids(&cells_now)),
        vec![now(cell_ids[0].as_str())],
        "that list's element's copy"
    );
}

/// Patches are collected from `begin_log` to `take_patches` and at no
/// other time. Logging leaves the transaction alone: neither call
/// commits, so an `abandon` takes back what came before `begin_log`, and
/// what came after the take, with the rest.
pub fn patches_are_collected_only_between_begin_log_and_take(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "a").unwrap();
    assert!(
        store.take_patches().is_empty(),
        "nothing logged before begin_log"
    );
    let v = store.version();
    store.insert_text(2, "b").unwrap();
    store.begin_log();
    store.begin_log();
    store.insert_text(3, "c").unwrap();
    let patches = store.take_patches();
    assert_eq!(patches.len(), 1);
    assert_eq!(
        patches[0].action,
        PatchAction::SpliceText {
            index: 3,
            text: "c".into(),
            marks: MarkSet::new()
        }
    );
    assert_eq!(patches[0].obj, l.content);
    assert!(store.take_patches().is_empty(), "taken is taken");
    store.insert_text(4, "d").unwrap();
    assert!(
        store.take_patches().is_empty(),
        "logging stopped with the take"
    );
    assert_eq!(text(store), "\u{fffc}abcd");
    store.abandon();
    assert_eq!(
        text(store),
        "\u{fffc}a",
        "the b before begin_log, the c logged and the d after the take, all \
         in the one open transaction"
    );
    assert_eq!(store.version(), v);
}

#[derive(Clone, Debug, PartialEq)]
enum Slot {
    Char(char, MarkSet),
    Marker(ObjectId),
}

#[derive(Clone, Debug, PartialEq, Default)]
struct Mirror {
    seq: Vec<Slot>,
    objects: BTreeMap<ObjectId, Node>,
    texts: BTreeMap<ObjectId, Vec<char>>,
}

impl Mirror {
    fn read(store: &dyn Store) -> Mirror {
        let mut seq = Vec::new();
        let mut objects = BTreeMap::new();
        let mut keep = |id, node| {
            objects.insert(id, node);
        };
        for span in store.spans() {
            match span {
                Segment::Block { id, .. } => {
                    seq.push(Slot::Marker(id.clone()));
                    read_objects(store, &id, Kind::Map, &mut keep);
                }
                Segment::Text { text, marks } => {
                    seq.extend(text.chars().map(|c| Slot::Char(c, marks.clone())));
                }
            }
        }
        read_objects(store, &ObjectId::root(), Kind::Map, &mut keep);
        let content = store.root("content");
        let texts = objects
            .values()
            .filter_map(|node| match node {
                Node::Map(map) => Some(map.values()),
                Node::List(_) => None,
            })
            .flatten()
            .filter_map(|entry| entry.object_of(Kind::Text))
            .filter(|id| Some(*id) != content.as_ref())
            .filter_map(|id| {
                let text = store.text_object_read(id).ok()?;
                Some((id.clone(), text.chars().collect()))
            })
            .collect();
        Mirror {
            seq,
            objects,
            texts,
        }
    }

    fn reachable(&self) -> Mirror {
        fn keep(from: &Mirror, into: &mut Mirror, obj: &ObjectId) {
            if let Some(text) = from.texts.get(obj) {
                into.texts.insert(obj.clone(), text.clone());
                return;
            }
            let Some(node) = from.objects.get(obj) else {
                return;
            };
            into.objects.insert(obj.clone(), node.clone());
            let children: Vec<&Entry> = match node {
                Node::Map(map) => map.values().collect(),
                Node::List(items) => items.iter().map(|(e, _)| e).collect(),
            };
            for child in children {
                if let Some(id) = child.object() {
                    keep(from, into, id);
                }
            }
        }
        let mut out = Mirror {
            seq: self.seq.clone(),
            objects: BTreeMap::new(),
            texts: BTreeMap::new(),
        };
        keep(self, &mut out, &ObjectId::root());
        for slot in &self.seq {
            if let Slot::Marker(id) = slot {
                keep(self, &mut out, id);
            }
        }
        out
    }

    fn create(&mut self, id: &ObjectId, kind: Kind) {
        let node = match kind {
            Kind::Map => Node::Map(BTreeMap::new()),
            Kind::List => Node::List(Vec::new()),
            Kind::Text => {
                self.texts.entry(id.clone()).or_default();
                return;
            }
        };
        self.objects.entry(id.clone()).or_insert(node);
    }

    fn apply(&mut self, content: &ObjectId, patch: &Patch) {
        if patch.obj == *content {
            self.apply_to_sequence(patch);
        } else if self.texts.contains_key(&patch.obj)
            || matches!(patch.action, PatchAction::SpliceText { .. })
        {
            self.apply_to_text(patch);
        } else {
            self.apply_to_object(patch);
        }
    }

    fn apply_to_text(&mut self, patch: &Patch) {
        let text = self.texts.entry(patch.obj.clone()).or_default();
        let len = text.len();
        match &patch.action {
            PatchAction::SpliceText {
                index,
                text: s,
                marks,
            } => {
                assert!(*index <= len, "{patch:?} past the end ({len})");
                assert!(
                    effective(marks).is_empty(),
                    "marks on a field text: {patch:?}"
                );
                text.splice(index..index, s.chars());
            }
            PatchAction::DeleteSeq { index, len: n } => {
                assert!(index + n <= len, "{patch:?} past the end ({len})");
                text.drain(*index..index + n);
            }
            other => panic!("{other:?} on a field text"),
        }
    }

    fn apply_to_sequence(&mut self, patch: &Patch) {
        let len = self.seq.len();
        match &patch.action {
            PatchAction::SpliceText { index, text, marks } => {
                assert!(*index <= len, "{patch:?} past the end ({len})");
                let marks = effective(marks);
                let chars: Vec<Slot> = text.chars().map(|c| Slot::Char(c, marks.clone())).collect();
                self.seq.splice(index..index, chars);
            }
            PatchAction::Insert { index, values } => {
                assert!(*index <= len, "{patch:?} past the end ({len})");
                for (k, (entry, element)) in values.iter().enumerate() {
                    let Entry::Object(id, Kind::Map) = entry else {
                        panic!("only markers are inserted into the sequence: {patch:?}");
                    };
                    assert_eq!(
                        *element,
                        id.as_element(),
                        "a marker's element id is its own"
                    );
                    self.create(id, Kind::Map);
                    self.seq.insert(index + k, Slot::Marker(id.clone()));
                }
            }
            PatchAction::DeleteSeq { index, len: n } => {
                assert!(index + n <= len, "{patch:?} past the end ({len})");
                self.seq.drain(*index..index + n);
            }
            PatchAction::Mark { ranges } => {
                for (range, name, value) in ranges {
                    assert!(range.end <= len, "{patch:?} past the end ({len})");
                    for slot in &mut self.seq[range.clone()] {
                        if let Slot::Char(_, marks) = slot {
                            match value {
                                Some(v) if !v.is_null() => {
                                    marks.insert(name.clone(), v.clone());
                                }
                                _ => {
                                    marks.remove(name);
                                }
                            }
                        }
                    }
                }
            }
            other => panic!("{other:?} on the sequence"),
        }
    }

    fn apply_to_object(&mut self, patch: &Patch) {
        let created: Vec<(ObjectId, Kind)> = match &patch.action {
            PatchAction::PutMap {
                value: Entry::Object(id, kind),
                ..
            } => vec![(id.clone(), *kind)],
            PatchAction::Insert { values, .. } => values
                .iter()
                .filter_map(|(e, _)| match e {
                    Entry::Object(id, kind) => Some((id.clone(), *kind)),
                    Entry::Scalar(_) => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        for (id, kind) in &created {
            self.create(id, *kind);
        }
        let fresh = match &patch.action {
            PatchAction::PutMap { .. } | PatchAction::DeleteMap { .. } => {
                Node::Map(BTreeMap::new())
            }
            _ => Node::List(Vec::new()),
        };
        let node = self.objects.entry(patch.obj.clone()).or_insert(fresh);
        match (node, &patch.action) {
            (Node::Map(map), PatchAction::PutMap { key, value }) => {
                map.insert(key.clone(), value.clone());
            }
            (Node::Map(map), PatchAction::DeleteMap { key }) => {
                map.remove(key);
            }
            (Node::List(items), PatchAction::Insert { index, values }) => {
                assert!(
                    *index <= items.len(),
                    "{patch:?} past the end ({})",
                    items.len()
                );
                items.splice(index..index, values.iter().cloned());
            }
            (Node::List(items), PatchAction::DeleteSeq { index, len }) => {
                assert!(
                    index + len <= items.len(),
                    "{patch:?} past the end ({})",
                    items.len()
                );
                items.drain(*index..index + len);
            }
            (node, _) => panic!("{patch:?} does not apply to {node:?}"),
        }
    }
}

fn replay_to_truth(store: &dyn Store, before: &Mirror, content: &ObjectId, patches: &[Patch]) {
    let mut mirror = before.clone();
    for p in patches {
        mirror.apply(content, p);
    }
    let truth = Mirror::read(store);
    assert_eq!(
        mirror.reachable(),
        truth,
        "the patches, applied in order, do not reproduce the store: {patches:#?}"
    );
}

/// Each object's patches are in running coordinates, and applied in the
/// order given they leave a reader with exactly what the store reads.
///
/// Deliberately loose, so that no store's grouping is pinned: a store
/// may merge ops into fewer patches (Automerge sends `insert "abc"`,
/// `insert "xy"` at 2 and `delete 1` as one `SpliceText "xybc"`, across
/// commits inside one log too) and may give a spliced run the marks it
/// ended with rather than a `Mark` after it. Do not re-tighten this to
/// one patch per op: a model applies the patches, it does not count
/// them.
pub fn patches_arrive_in_running_coordinates(store: &mut dyn Store) {
    let l = layout(store);
    let before = Mirror::read(store);
    store.begin_log();
    store.insert_text(1, "abc").unwrap();
    store.insert_text(2, "xy").unwrap();
    store.delete(1, 1).unwrap();
    store
        .mark(1..3, "bold", Some(Scalar::Bool(true)), Expand::After)
        .unwrap();
    store.commit();
    store.insert_text(3, "Q").unwrap();
    store.delete(2, 2).unwrap();
    store
        .mark(2..4, "italic", Some(Scalar::Bool(true)), Expand::None)
        .unwrap();
    store.mark(1..2, "bold", None, Expand::After).unwrap();
    store.insert_text(4, "!").unwrap();
    let patches = store.take_patches();
    assert_eq!(text(store), "\u{fffc}xbc!");
    assert!(!patches.is_empty());
    for p in &patches {
        assert_eq!(p.obj, l.content, "only the sequence changed: {p:?}");
        assert_eq!(p.path, content_path(&l));
    }
    replay_to_truth(store, &before, &l.content, &patches);
}

/// Every patch says which object it landed on and how to reach it from
/// the root, so a reader can route a marker's attribute, a side object's
/// list and the content apart; applied in order they reproduce the store.
///
/// Deliberately loose about grouping, so that no store's is pinned:
/// Automerge orders one log's patches by object id rather than by op
/// (the content's marker insert first, then the `objects` root, the
/// root marker, its `attrs`, the table, the new marker), and sends
/// nothing for ops that cancel within the log (a list element inserted
/// and deleted), though it keeps a map put that a later delete undid. A
/// patch may even arrive before the one that created its object; the
/// mirror takes that. Do not re-tighten this to op order or to a patch
/// per op: a model routes each patch by its own `obj` and `path` and
/// needs nothing else.
pub fn patches_route_by_object_and_path(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "hello").unwrap();
    store.commit();
    let attrs = object_id(store, &l.root_block, "attrs");
    let before = Mirror::read(store);

    store.begin_log();
    store
        .put(&l.root_block, "type", Scalar::from("heading"))
        .unwrap();
    store.put(&attrs, "level", Scalar::Int(2)).unwrap();
    let table = store.put_object(&l.objects, "table:1", Kind::Map).unwrap();
    store.put(&table, "caption", Scalar::from("c")).unwrap();
    let rows = store.put_object(&table, "rows", Kind::List).unwrap();
    store.list_insert(&rows, 0, Scalar::from("r0")).unwrap();
    let r1 = store.list_insert(&rows, 1, Scalar::from("r1")).unwrap();
    store.delete_key(&table, At::Key("caption")).unwrap();
    store.delete_key(&rows, At::Index(0)).unwrap();
    let (marker, _) = store.insert_block(6, &paragraph()).unwrap();
    let patches = store.take_patches();

    for p in &patches {
        if let Some(now) = store.path_of(&p.obj) {
            assert_eq!(p.path, now, "the path to {}: {p:?}", p.obj);
        }
    }
    for obj in [
        &l.content,
        &l.root_block,
        &attrs,
        &l.objects,
        &table,
        &rows,
        &marker,
    ] {
        assert!(
            patches.iter().any(|p| p.obj == *obj),
            "no patch on {obj}: {patches:#?}"
        );
    }
    let row = patches
        .iter()
        .find(|p| {
            p.obj == rows
                && matches!(&p.action, PatchAction::Insert { values, .. }
                    if values.iter().any(|(_, id)| *id == r1))
        })
        .expect("the surviving row's insert");
    assert_eq!(row.path[0], (ObjectId::root(), key("objects")));
    assert!(
        row.path.contains(&(l.objects.clone(), key("table:1"))),
        "the path names the object: {row:?}"
    );
    for p in patches.iter().filter(|p| p.obj == marker) {
        assert_eq!(p.path, marker_path(&l, 6));
    }
    replay_to_truth(store, &before, &l.content, &patches);
}

/// `abandon` drops what was logged, the patches of ops committed while
/// logging included, and stops logging.
pub fn abandon_drops_the_log_and_stops_logging(store: &mut dyn Store) {
    layout(store);
    store.begin_log();
    store.insert_text(1, "gone").unwrap();
    store.abandon();
    assert_eq!(text(store), "\u{fffc}");
    store.insert_text(1, "kept").unwrap();
    assert!(
        store.take_patches().is_empty(),
        "an edit after the abandon, with no begin_log before it, is not logged"
    );
    assert_eq!(text(store), "\u{fffc}kept");
    store.commit();

    store.begin_log();
    store.insert_text(1, "a").unwrap();
    store.commit();
    store.insert_text(2, "b").unwrap();
    store.abandon();
    assert_eq!(text(store), "\u{fffc}akept", "the committed a stays");
    store.insert_text(1, "c").unwrap();
    assert!(
        store.take_patches().is_empty(),
        "the committed a's patch went with the log"
    );
}

/// What `capabilities` promises is what the store's [`Store::tier`]
/// holds and what `merge`, `fork` and `save` do: `merge` exactly on a
/// [`ReplicatedStore`], `persist` exactly on a
/// [`PersistentStore`](crate::adapter::store::PersistentStore), and a
/// delivery only from a replicated store. Without the merge capability
/// there is no `fork` either, since a replica that cannot be merged back
/// is not one.
pub fn capabilities_tell_the_truth(store: &mut dyn Store) {
    let caps = store.capabilities();
    assert_eq!(caps.merge, store.tier().replicated().is_some());
    assert_eq!(caps.persist, store.tier().persistent().is_some());
    if !caps.merge {
        assert_eq!(caps.delivery, Delivery::None);
    }
    layout(store);
    store.insert_text(1, "one").unwrap();
    if caps.merge {
        let mut other = store.fork().unwrap();
        other.insert_text(4, " two").unwrap();
        other.commit();
        store.merge(&mut *other).unwrap();
        assert_eq!(text(store), "\u{fffc}one two");
    } else {
        let mut other = store.clone_with_new_actor();
        assert!(matches!(
            store.merge(&mut *other),
            Err(StoreError::Unsupported(_))
        ));
        assert!(
            matches!(store.fork(), Err(StoreError::Unsupported(_))),
            "fork without the merge capability"
        );
    }
    if caps.persist {
        assert!(!store.save().unwrap().is_empty());
    } else {
        assert!(matches!(store.save(), Err(StoreError::Unsupported(_))));
    }
}

/// A fork holds the same document under another actor, and the two
/// edit independently; a new element's id names the actor that made it.
pub fn a_fork_has_the_same_content_and_its_own_actor(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "shared").unwrap();
    let ids = store.element_ids(0..7);
    let mut fork = match store.fork() {
        Ok(fork) => fork,
        Err(StoreError::Unsupported(_)) => return,
        Err(e) => panic!("fork failed: {e}"),
    };
    assert_ne!(fork.actor(), store.actor());
    assert_eq!(
        fork.version(),
        store.version(),
        "a fork's version is its original's until either commits"
    );
    assert_eq!(fork.spans(), store.spans());
    assert_eq!(
        fork.element_ids(0..7),
        ids,
        "the same elements, the same ids"
    );
    let new = fork.insert_text(7, "!").unwrap();
    assert!(
        new[0].to_string().ends_with(&fork.actor()),
        "{} was made by {}",
        new[0],
        fork.actor()
    );
    assert!(
        ids[1].to_string().ends_with(&store.actor()),
        "{} was made by {}",
        ids[1],
        store.actor()
    );
    assert_eq!(text(&*fork), "\u{fffc}shared!");
    assert_eq!(text(store), "\u{fffc}shared", "the original is untouched");
    store.insert_text(1, "un").unwrap();
    assert_eq!(text(&*fork), "\u{fffc}shared!", "and the fork is");
}

/// A merge commits both replicas' open transactions first: an `abandon`
/// after it takes nothing back, so neither this replica's edit made
/// before the merge nor any of the other's text is lost, beside text the
/// other kept or deleted. Only on a store with the merge capability.
pub fn a_merge_commits_the_open_transaction_first(store: &mut dyn Store) {
    if !store.capabilities().merge {
        return;
    }
    layout(store);
    store.insert_text(1, "hello").unwrap();
    store.commit();
    let mut other = store.fork().unwrap();
    other.insert_text(1, "XY").unwrap();
    other.commit();
    store.insert_text(6, "!").unwrap();
    store.merge(&mut *other).unwrap();
    store.abandon();
    assert_eq!(text(store), "\u{fffc}XYhello!");

    let mut third = store.fork().unwrap();
    third.delete(1, 7).unwrap();
    third.commit();
    let end = store.len();
    store.insert_text(end, "?").unwrap();
    store.merge(&mut *third).unwrap();
    store.abandon();
    assert_eq!(text(store), "\u{fffc}!?");

    let mut fourth = store.fork().unwrap();
    fourth.insert_text(1, "Z").unwrap();
    store.insert_text(1, "W").unwrap();
    store.merge(&mut *fourth).unwrap();
    fourth.abandon();
    assert_eq!(
        text(&*fourth),
        "\u{fffc}Z!?",
        "the other's own edit, committed"
    );
}

/// A copy's version is its original's until either commits; once both
/// have committed, their versions differ, and each refuses the other's
/// version in an at-version read (where it reads at versions at all).
pub fn a_copy_and_its_original_part_versions_once_both_commit(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "abc").unwrap();
    store.commit();
    let mut copy = store.clone_with_new_actor();
    assert_eq!(copy.version(), store.version());
    let c = store.cursor_at(1, Side::After).unwrap();
    store.insert_text(1, "XX").unwrap();
    store.commit();
    copy.delete(1, 3).unwrap();
    copy.commit();
    let (mine, theirs) = (store.version(), copy.version());
    assert_ne!(mine, theirs, "two documents, one version");
    if store.capabilities().history {
        assert!(matches!(
            store.position_at_version(&c, &theirs),
            Err(StoreError::Unsupported(_))
        ));
        assert!(matches!(
            copy.position_at_version(&c, &mine),
            Err(StoreError::Unsupported(_))
        ));
    }
}

/// A merge takes only a replica of the same document: two stores that
/// each wrote their own document, even from one empty start (one a copy
/// of the other made before either wrote), are `Mismatch`, and neither
/// changes. Only on a store with the merge capability.
pub fn a_merge_of_another_document_is_refused(store: &mut dyn Store) {
    if !store.capabilities().merge {
        return;
    }
    let mut other = store.clone_with_new_actor();
    layout(store);
    store.insert_text(1, "mine").unwrap();
    store.commit();
    layout(&mut *other);
    other.insert_text(1, "theirs").unwrap();
    other.commit();
    assert!(matches!(
        store.merge(&mut *other),
        Err(StoreError::Mismatch(_))
    ));
    assert!(matches!(other.merge(store), Err(StoreError::Mismatch(_))));
    assert_eq!(text(store), "\u{fffc}mine");
    assert_eq!(text(&*other), "\u{fffc}theirs");
    let mut fork = store.fork().unwrap();
    fork.insert_text(5, "!").unwrap();
    store.merge(&mut *fork).unwrap();
    assert_eq!(text(store), "\u{fffc}mine!", "a replica still merges");
}

/// A packet ([`ReplicatedStore::receive`]) is taken whole or not at all:
/// bytes cut short, and a whole packet with bytes after it that are not
/// one, are `InvalidData` and change nothing. A packet taken twice changes
/// nothing the second time and says it was held. A store that keeps no
/// replicas has no packets to take.
pub fn a_packet_is_taken_whole_or_not_at_all(store: &mut dyn Store) {
    let delivery = store.capabilities().delivery;
    if delivery == Delivery::None {
        return;
    }
    layout(store);
    store.insert_text(1, "ab").unwrap();
    store.commit();
    let mut peer = store.fork().unwrap();
    let since = peer.version();
    let end = peer.len();
    peer.insert_text(end, "cd").unwrap();
    peer.commit();
    let packet = match delivery {
        Delivery::Changes => peer.save_since(&since).unwrap(),
        _ => peer.save().unwrap(),
    };
    let before = store.version();
    let cut = packet[..packet.len() - 1].to_vec();
    let mut trailed = packet.clone();
    trailed.extend_from_slice(&[0x85, 0x6f, 0x4a, 0x83, 0, 0, 0, 0, 1, 9]);
    for broken in [cut, trailed] {
        assert!(matches!(
            store.receive(&broken),
            Err(StoreError::InvalidData(_))
        ));
        assert_eq!(
            store.version(),
            before,
            "nothing of a refused packet is taken"
        );
        assert_eq!(text(store), "\u{fffc}ab");
    }
    let first = store.receive(&packet).unwrap();
    assert!(first.applied > 0, "{first:?}");
    assert_eq!(first.waiting, 0);
    assert_eq!(text(store), "\u{fffc}abcd");
    let after = store.version();
    let again = store.receive(&packet).unwrap();
    assert_eq!((again.applied, again.waiting), (0, 0));
    assert!(again.already_held > 0, "{again:?}");
    assert_eq!(store.version(), after);
}

/// Writes into a block marker a merge deleted, and into the lists and
/// maps under it, go through as into ones still there (an undo puts back
/// a block's attributes after a peer deleted the block), change nothing
/// anyone reads (the marker stays deleted, with no path), and an abandon
/// takes them back. Only on a store with the merge capability.
pub fn writes_into_a_marker_a_merge_deleted_go_through(store: &mut dyn Store) {
    if !store.capabilities().merge {
        return;
    }
    layout(store);
    store.insert_text(1, "ab").unwrap();
    let (marker, created) = store.insert_block(3, &paragraph()).unwrap();
    store.insert_text(4, "cd").unwrap();
    store.commit();
    let parents = created
        .iter()
        .find(|(k, _)| k == "parents")
        .expect("the paragraph's parents list")
        .1
        .clone();
    store.list_insert(&parents, 0, Scalar::from("p0")).unwrap();
    store.commit();
    let mut peer = store.fork().unwrap();
    peer.delete(3, 1).unwrap();
    peer.commit();
    store.merge(&mut *peer).unwrap();
    let spans = store.spans();
    assert_eq!(store.path_of(&marker), None);

    store.put(&marker, "type", Scalar::from("heading")).unwrap();
    let list = store
        .put_tree(
            &marker,
            "parents",
            &Value::List(vec![Value::from("a"), Value::from("b"), Value::from("c")]),
        )
        .unwrap();
    let n = store.list_ids(&list).len();
    store.list_insert(&list, n, Scalar::from("d")).unwrap();
    let n = store.list_ids(&parents).len();
    store.list_insert(&parents, n, Scalar::from("p1")).unwrap();
    assert_eq!(store.spans(), spans, "nothing anyone reads changed");
    assert_eq!(store.path_of(&marker), None);
    store.abandon();
    store.put(&marker, "attrs", Scalar::Null).unwrap();
    store.commit();
    assert_eq!(store.spans(), spans);
}

/// A clone, made between transactions, has the same content under its
/// own actor, and the two edit independently.
///
/// Only between transactions: a model copies a document to try an edit
/// out, never with one open, and Automerge commits an open transaction
/// (under the old actor) when a copy gets its new actor, so what a copy
/// made mid-transaction holds is not pinned (see
/// [`Store::clone_with_new_actor`]).
pub fn a_clone_is_an_independent_copy_between_transactions(store: &mut dyn Store) {
    layout(store);
    store.insert_text(1, "open").unwrap();
    store.commit();
    let mut copy = store.clone_with_new_actor();
    assert_ne!(copy.actor(), store.actor());
    assert_eq!(
        copy.version(),
        store.version(),
        "a copy's version is its original's until either commits"
    );
    assert_eq!(copy.spans(), store.spans());
    assert_eq!(text(&*copy), "\u{fffc}open");
    copy.insert_text(1, "x").unwrap();
    copy.commit();
    assert_eq!(text(&*copy), "\u{fffc}xopen");
    assert_eq!(text(store), "\u{fffc}open", "the original is untouched");
    store.insert_text(5, "!").unwrap();
    store.commit();
    assert_eq!(text(&*copy), "\u{fffc}xopen", "and so is the copy");
    copy.insert_text(2, "y").unwrap();
    copy.abandon();
    assert_eq!(text(&*copy), "\u{fffc}xopen", "the copy's own transactions");
    assert_eq!(text(store), "\u{fffc}open!");
}

/// Random scripts on this store and on the in-memory store, compared after
/// every op: text, markers, deletions across markers, marks over markers,
/// map puts and deletes, list inserts and deletes, cursors, commits,
/// abandons and the change feed ([`random_scripts`] says what is compared
/// and where the contract lets the stores differ). Twelve seeds of 200
/// ops; an adapter runs a longer sweep with [`random_scripts`] directly.
pub fn random_scripts_read_as_on_the_memory_store(store: &mut dyn Store) {
    random_scripts(store, 1..13, 200);
}

/// Random edits on three replicas merged into one another, the change
/// feed on and off ([`random_merges`] says what is checked): each merge's
/// patches replay to what the store reads, and what it reads is what a
/// fresh copy of it reads. Eight seeds of 60 rounds; an adapter runs a
/// longer sweep with [`random_merges`] directly. Passes at once on a store
/// without the merge capability.
pub fn random_merges_patch_and_read_as_a_fresh_copy(store: &mut dyn Store) {
    random_merges(store, 1..9, 60);
}

fn card_with_label(store: &mut dyn Store, l: &Layout) -> Option<(ObjectId, ObjectId)> {
    let side = store.put_object(&l.objects, "card:1", Kind::Map).unwrap();
    if !store.capabilities().field_texts {
        assert!(matches!(
            store.text_object_create(&side, "label"),
            Err(StoreError::Unsupported(_))
        ));
        store.commit();
        return None;
    }
    let label = store.text_object_create(&side, "label").unwrap();
    store.commit();
    Some((side, label))
}

fn field_ids(store: &dyn Store, text: &ObjectId) -> Vec<ElementId> {
    store.text_object_ids(text, 0..usize::MAX)
}

/// A field text: a text object of its own under a side object, read and
/// spliced in code points; every character an id, which resolves where
/// it is, and once deleted to its next survivor; so an undo by identity
/// puts deleted text back in front of the character that followed it,
/// and takes inserted text back wherever it now is. It reads through the
/// ordinary object reads as a text where it sits.
pub fn a_field_text_is_read_and_spliced_by_identity(store: &mut dyn Store) {
    let l = layout(store);
    let Some((side, f)) = card_with_label(store, &l) else {
        return;
    };
    assert_eq!(
        store.get(&side, At::Key("label")),
        Some(Entry::Object(f.clone(), Kind::Text))
    );
    assert_eq!(store.object_kind(&f), Some(Kind::Text));
    assert_eq!(
        store.path_of(&f),
        Some(vec![
            (ObjectId::root(), key("objects")),
            (l.objects.clone(), key("card:1")),
            (side.clone(), key("label")),
        ])
    );
    assert_eq!(store.text_object_read(&f).unwrap(), "");
    let ids = store.text_object_splice(&f, 0, 0, "Hello").unwrap();
    assert_eq!(ids.len(), 5);
    assert_eq!(store.text_object_read(&f).unwrap(), "Hello");
    assert_eq!(field_ids(store, &f), ids);
    assert_eq!(store.text_object_ids(&f, 1..3), ids[1..3].to_vec());
    assert_eq!(store.text_object_ids(&f, 4..99), ids[4..].to_vec());
    for (k, id) in ids.iter().enumerate() {
        assert_eq!(
            store.text_object_position(&f, &Cursor::after(id)),
            Ok(k),
            "live id {id}"
        );
        assert_eq!(
            store.text_object_position(&f, &Cursor::At(id.clone(), Side::Before)),
            Ok(k)
        );
    }
    assert_eq!(store.text_object_position(&f, &Cursor::Start), Ok(0));
    assert_eq!(store.text_object_position(&f, &Cursor::End), Ok(5));
    let mut distinct: Vec<&ElementId> = ids.iter().collect();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 5, "an id per character");

    store.text_object_splice(&f, 5, 0, " 🌍e\u{301}").unwrap();
    assert_eq!(store.text_object_read(&f).unwrap(), "Hello 🌍e\u{301}");
    assert_eq!(field_ids(store, &f).len(), 9);
    let tail = field_ids(store, &f)[8].clone();
    assert_eq!(store.text_object_position(&f, &Cursor::after(&tail)), Ok(8));

    let gone = field_ids(store, &f)[1..4].to_vec();
    let after = field_ids(store, &f)[4].clone();
    store.text_object_splice(&f, 1, 3, "").unwrap();
    assert_eq!(store.text_object_read(&f).unwrap(), "Ho 🌍e\u{301}");
    for id in &gone {
        assert_eq!(
            store.text_object_position(&f, &Cursor::after(id)),
            Ok(1),
            "deleted id {id} resolves to its next survivor"
        );
    }
    store.text_object_splice(&f, 0, 0, ">").unwrap();
    let at = store
        .text_object_position(&f, &Cursor::after(&after))
        .unwrap();
    assert_eq!(at, 2);
    store.text_object_splice(&f, at, 0, "ell").unwrap();
    assert_eq!(store.text_object_read(&f).unwrap(), ">Hello 🌍e\u{301}");

    let inserted = store.text_object_splice(&f, 3, 0, "XY").unwrap();
    let places: Vec<usize> = inserted
        .iter()
        .map(|id| store.text_object_position(&f, &Cursor::after(id)).unwrap())
        .collect();
    assert_eq!(places, vec![3, 4]);
    store
        .text_object_splice(&f, places[0], places.len(), "")
        .unwrap();
    assert_eq!(store.text_object_read(&f).unwrap(), ">Hello 🌍e\u{301}");

    store.text_object_splice(&f, 0, 1, "<<").unwrap();
    assert_eq!(store.text_object_read(&f).unwrap(), "<<Hello 🌍e\u{301}");

    let all = field_ids(store, &f);
    store.text_object_splice(&f, 0, all.len(), "").unwrap();
    assert_eq!(store.text_object_read(&f).unwrap(), "");
    assert_eq!(
        store.text_object_position(&f, &Cursor::after(&all[3])),
        Ok(0)
    );
    assert!(field_ids(store, &f).is_empty());
    store.commit();
    assert_eq!(store.text_object_read(&f).unwrap(), "");
}

/// Splicing a field text leaves the sequence as it was: its spans, its
/// length and its ids.
pub fn a_field_text_leaves_the_sequence_alone(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "body text").unwrap();
    store.commit();
    let Some((_, f)) = card_with_label(store, &l) else {
        return;
    };
    let spans = store.spans();
    let ids = store.element_ids(0..store.len());
    store.text_object_splice(&f, 0, 0, "a caption").unwrap();
    store.text_object_splice(&f, 2, 4, "").unwrap();
    store.commit();
    store.text_object_splice(&f, 0, 1, "A").unwrap();
    assert_eq!(store.spans(), spans);
    assert_eq!(store.element_ids(0..store.len()), ids);
    assert_eq!(store.len(), 10);
    check_spans(store);
}

/// What a field text refuses: a cursor naming an element of anything else
/// (the sequence, another field, a list) or of nothing is
/// `InvalidCursor`, never a place and never a panic; the sequence and a
/// map are not field texts (`WrongKind`); the root is no place for one
/// (`Unsupported`); a splice past the end is `InvalidRange`.
pub fn a_field_text_refuses_what_is_not_its_own(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "body").unwrap();
    let Some((side, f)) = card_with_label(store, &l) else {
        return;
    };
    let other = store.text_object_create(&side, "alt").unwrap();
    let rows = store.put_object(&side, "rows", Kind::List).unwrap();
    let row = store.list_insert(&rows, 0, Scalar::from("r")).unwrap();
    store.text_object_splice(&f, 0, 0, "label").unwrap();
    let alt = store.text_object_splice(&other, 0, 0, "alt").unwrap();
    store.commit();
    let body = store.element_ids(1..3);
    let marker = l.root_block.as_element();
    for foreign in [&body[0], &body[1], &marker, &alt[1], &row] {
        for cursor in [
            Cursor::after(foreign),
            Cursor::At(foreign.clone(), Side::Before),
        ] {
            assert!(
                matches!(
                    store.text_object_position(&f, &cursor),
                    Err(StoreError::InvalidCursor(_))
                ),
                "{cursor} is not an element of the field"
            );
        }
    }
    let fresh_body = store.insert_text(1, "x").unwrap();
    let fresh_alt = store.text_object_splice(&other, 0, 0, "y").unwrap();
    for foreign in [&fresh_body[0], &fresh_alt[0]] {
        assert!(matches!(
            store.text_object_position(&f, &Cursor::after(foreign)),
            Err(StoreError::InvalidCursor(_))
        ));
    }
    store.commit();
    for bad in ["nothing@here", "9999@memory-0", "1@00"] {
        let id: ElementId = bad.parse().unwrap();
        assert!(
            matches!(
                store.text_object_position(&f, &Cursor::after(&id)),
                Err(StoreError::InvalidCursor(_))
            ),
            "{bad}"
        );
    }
    for not_a_field in [&l.content, &side, &rows] {
        assert!(matches!(
            store.text_object_read(not_a_field),
            Err(StoreError::WrongKind(_))
        ));
        assert!(matches!(
            store.text_object_splice(not_a_field, 0, 0, "x"),
            Err(StoreError::WrongKind(_))
        ));
        assert!(store.text_object_ids(not_a_field, 0..9).is_empty());
    }
    assert!(matches!(
        store.text_object_create(&ObjectId::root(), "title"),
        Err(StoreError::Unsupported(_))
    ));
    assert!(store.text_object_create(&rows, "x").is_err());
    assert!(matches!(
        store.text_object_splice(&f, 3, 3, ""),
        Err(StoreError::InvalidRange(_))
    ));
    assert!(matches!(
        store.text_object_splice(&f, 6, 0, "x"),
        Err(StoreError::InvalidRange(_))
    ));
    assert_eq!(store.text_object_read(&f).unwrap(), "label");
    assert!(matches!(
        store.put_object(&side, "text", Kind::Text),
        Err(StoreError::Unsupported(_))
    ));
}

/// A field text goes into a tree write and comes out of a whole read as
/// [`Value::Text`]: a fresh field text holding the string, read back as
/// one. A field text in a list is `Unsupported`.
pub fn a_tree_carries_its_field_texts(store: &mut dyn Store) {
    let l = layout(store);
    let mut card = Map::new();
    card.insert("tone".into(), Value::from("warn"));
    card.insert("label".into(), Value::Text("a caption 🌍".into()));
    card.insert("empty".into(), Value::Text(String::new()));
    let tree = Value::Map(card.clone());
    if !store.capabilities().field_texts {
        assert!(matches!(
            store.put_tree(&l.objects, "card:2", &tree),
            Err(StoreError::Unsupported(_))
        ));
        return;
    }
    let side = store.put_tree(&l.objects, "card:2", &tree).unwrap();
    store.commit();
    let label = match store.get(&side, At::Key("label")) {
        Some(Entry::Object(id, Kind::Text)) => id,
        other => panic!("the label is a field text: {other:?}"),
    };
    assert_eq!(store.text_object_read(&label).unwrap(), "a caption 🌍");
    assert_eq!(field_ids(store, &label).len(), 11);
    assert_eq!(store.hydrate(&side).unwrap(), tree);
    assert_eq!(
        store.hydrate(&label).unwrap(),
        Value::Text("a caption 🌍".into())
    );
    assert!(matches!(
        store.hydrate(&l.content),
        Err(StoreError::Unsupported(_))
    ));
    let alt = store
        .put_tree(&side, "alt", &Value::Text("alt".into()))
        .unwrap();
    assert_eq!(store.text_object_read(&alt).unwrap(), "alt");
    let copy = store.put_tree(&l.objects, "card:3", &tree).unwrap();
    let copied = object_id(store, &copy, "label");
    assert_ne!(copied, label);
    assert_eq!(store.text_object_read(&copied).unwrap(), "a caption 🌍");
    let listed = Value::List(vec![Value::Text("x".into())]);
    assert!(matches!(
        store.put_tree(&l.objects, "list", &listed),
        Err(StoreError::Unsupported(_))
    ));
    store.abandon();
    assert_eq!(store.get(&l.objects, At::Key("list")), None);
}

/// A field text's splices are logged on its own object, with its path,
/// in its own code points and running coordinates, and replayed in order
/// they rebuild it; its creation is a put of a text object.
pub fn a_field_texts_patches_land_on_the_field(store: &mut dyn Store) {
    let l = layout(store);
    let side = store.put_object(&l.objects, "card:1", Kind::Map).unwrap();
    store.commit();
    if !store.capabilities().field_texts {
        return;
    }
    store.begin_log();
    let f = store.text_object_create(&side, "label").unwrap();
    store.text_object_splice(&f, 0, 0, "héllo 🌍").unwrap();
    store.text_object_splice(&f, 1, 1, "e").unwrap();
    store.text_object_splice(&f, 6, 1, "world").unwrap();
    store.text_object_splice(&f, 0, 0, ">").unwrap();
    let patches = store.take_patches();
    let created = patches
        .iter()
        .find(|p| p.obj == side)
        .expect("the creation is a patch on the side object");
    assert!(
        matches!(&created.action, PatchAction::PutMap { key, value: Entry::Object(id, Kind::Text) }
            if key == "label" && *id == f),
        "{created:?}"
    );
    let path = store.path_of(&f).unwrap();
    let mut replay: Vec<char> = Vec::new();
    for p in patches.iter().filter(|p| p.obj == f) {
        assert_eq!(p.path, path, "the field's path");
        match &p.action {
            PatchAction::SpliceText { index, text, marks } => {
                assert!(marks.is_empty(), "a field text holds no marks");
                replay.splice(*index..*index, text.chars());
            }
            PatchAction::DeleteSeq { index, len } => {
                replay.drain(*index..*index + *len);
            }
            other => panic!("not a text patch: {other:?}"),
        }
    }
    assert_eq!(replay.iter().collect::<String>(), ">hello world");
    assert!(
        patches.iter().all(|p| p.obj == f || p.obj == side),
        "nothing else changed: {patches:#?}"
    );
}

/// `abandon` takes field texts back with everything else: a splice, a new
/// field text and a removed one; ids of characters it did not delete are
/// kept, and the ones it put back are its own or reported copies.
pub fn abandon_takes_field_texts_back(store: &mut dyn Store) {
    let l = layout(store);
    let Some((side, f)) = card_with_label(store, &l) else {
        return;
    };
    store.text_object_splice(&f, 0, 0, "caption").unwrap();
    let other = store.text_object_create(&side, "alt").unwrap();
    store.text_object_splice(&other, 0, 0, "alt").unwrap();
    store.commit();
    let ids = field_ids(store, &f);
    let alt_ids = field_ids(store, &other);
    let v = store.version();

    store.text_object_splice(&f, 1, 3, "XYZW").unwrap();
    store.text_object_create(&side, "new").unwrap();
    store.delete_key(&side, At::Key("alt")).unwrap();
    let replaced = store.abandon();
    let now: BTreeMap<String, String> = replaced
        .iter()
        .map(|r| {
            let (old, new) = r.as_strs();
            (old.to_owned(), new.to_owned())
        })
        .collect();
    let follow = |id: &str| now.get(id).cloned().unwrap_or_else(|| id.to_owned());
    assert_eq!(store.version(), v);
    assert_eq!(store.text_object_read(&f).unwrap(), "caption");
    assert_eq!(store.get(&side, At::Key("new")), None);
    let alt_now = object_id(store, &side, "alt");
    assert_eq!(alt_now.as_str(), follow(other.as_str()));
    assert_eq!(store.text_object_read(&alt_now).unwrap(), "alt");
    let strings = |ids: Vec<ElementId>| -> Vec<String> {
        ids.iter().map(|id| id.as_str().to_owned()).collect()
    };
    assert_eq!(
        strings(field_ids(store, &f)),
        ids.iter().map(|id| follow(id.as_str())).collect::<Vec<_>>(),
        "kept or reported"
    );
    assert_eq!(field_ids(store, &f)[0], ids[0], "not deleted: kept");
    assert_eq!(
        strings(field_ids(store, &alt_now)),
        alt_ids
            .iter()
            .map(|id| follow(id.as_str()))
            .collect::<Vec<_>>()
    );
}

/// Two replicas splicing one field text at once both keep their
/// characters, converge, and leave the sequence with only its own edit.
/// Where two inserts land at one place is the store's (Automerge and Yrs
/// order them differently); both are kept.
pub fn concurrent_field_splices_both_survive_a_merge(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "main text").unwrap();
    let Some((_, f)) = card_with_label(store, &l) else {
        return;
    };
    store.text_object_splice(&f, 0, 0, "caption").unwrap();
    store.commit();
    let mut other = match store.fork() {
        Ok(other) => other,
        Err(StoreError::Unsupported(_)) => return,
        Err(e) => panic!("fork failed: {e}"),
    };
    store.text_object_splice(&f, 0, 0, "A:").unwrap();
    store.commit();
    other.text_object_splice(&f, 7, 0, "!").unwrap();
    other.text_object_splice(&f, 0, 1, "C").unwrap();
    other.insert_text(1, ">").unwrap();
    other.commit();
    store.merge(&mut *other).unwrap();
    other.merge(store).unwrap();
    let mine = store.text_object_read(&f).unwrap();
    assert_eq!(mine, other.text_object_read(&f).unwrap(), "converged");
    assert_eq!(mine.chars().count(), 10, "{mine}");
    for kept in ["A:", "aption!", "C"] {
        assert!(mine.contains(kept), "{kept} kept in {mine}");
    }
    assert!(!mine.contains('c'), "the replaced c is gone: {mine}");
    assert_eq!(text(store), "\u{fffc}>main text");
    assert_eq!(field_ids(store, &f), field_ids(&*other, &f));
}

/// A cursor on an element deleted here resolves, after a merge, to the
/// place the element held among a peer's insertions: after what the peer
/// put right before it, before what the peer put right after it. This
/// holds in the sequence, in a field text and in a list. A store that
/// keeps no deleted list elements may refuse the list's cursor
/// ([`Store::list_position`]). Only on a store with the merge capability.
pub fn a_deleted_elements_cursor_keeps_its_place_among_a_peers_insertions(store: &mut dyn Store) {
    if !store.capabilities().merge {
        return;
    }
    let l = layout(store);
    store.insert_text(1, "abcd").unwrap();
    let field = card_with_label(store, &l).map(|(_, f)| f);
    if let Some(f) = &field {
        store.text_object_splice(f, 0, 0, "abcd").unwrap();
    }
    let rows = store.put_object(&l.objects, "rows", Kind::List).unwrap();
    for (i, item) in ["a", "b", "c", "d"].into_iter().enumerate() {
        store.list_insert(&rows, i, Scalar::from(item)).unwrap();
    }
    store.commit();
    let b = store.cursor_at(2, Side::After).unwrap();
    let field_b = field
        .as_ref()
        .map(|f| Cursor::after(&field_ids(store, f)[1]));
    let row_b = Cursor::after(&store.list_ids(&rows)[1]);
    let mut peer = store.fork().unwrap();
    store.delete(2, 2).unwrap();
    if let Some(f) = &field {
        store.text_object_splice(f, 1, 2, "").unwrap();
    }
    store.delete_key(&rows, At::Index(1)).unwrap();
    store.delete_key(&rows, At::Index(1)).unwrap();
    store.commit();
    peer.insert_text(4, "Y").unwrap();
    peer.insert_text(2, "X").unwrap();
    if let Some(f) = &field {
        peer.text_object_splice(f, 3, 0, "Y").unwrap();
        peer.text_object_splice(f, 1, 0, "X").unwrap();
    }
    peer.list_insert(&rows, 3, Scalar::from("Y")).unwrap();
    peer.list_insert(&rows, 1, Scalar::from("X")).unwrap();
    peer.commit();
    store.merge(&mut *peer).unwrap();
    assert_eq!(text(store), "\u{fffc}aXYd");
    assert_eq!(store.position(&b), Ok(3), "after the X, before the Y");
    if let (Some(f), Some(field_b)) = (&field, &field_b) {
        assert_eq!(store.text_object_read(f).unwrap(), "aXYd");
        assert_eq!(
            store.text_object_position(f, field_b),
            Ok(2),
            "in the field text, after the X, before the Y"
        );
    }
    let items: Vec<Option<Scalar>> = (0..store.list_ids(&rows).len())
        .map(|i| match store.get(&rows, At::Index(i)) {
            Some(Entry::Scalar(item)) => Some(item),
            _ => None,
        })
        .collect();
    let want = ["a", "X", "Y", "d"].map(|item| Some(Scalar::from(item)));
    assert_eq!(items, want);
    match store.list_position(&rows, &row_b) {
        Err(StoreError::InvalidCursor(_)) => {}
        got => assert_eq!(got, Ok(2), "in the list, after the X, before the Y"),
    }
}

/// A merge that brings in a peer's field edits is described on the field
/// text's own object, in its code points, never as a `Reset`; replayed
/// over the field as it was, the patches give the field as it is.
pub fn a_merged_field_edit_is_patched_on_the_field(store: &mut dyn Store) {
    let l = layout(store);
    store.insert_text(1, "main text").unwrap();
    let Some((side, f)) = card_with_label(store, &l) else {
        return;
    };
    store.text_object_splice(&f, 0, 0, "ab🌍cd").unwrap();
    store.commit();
    let mut other = match store.fork() {
        Ok(other) => other,
        Err(StoreError::Unsupported(_)) => return,
        Err(e) => panic!("fork failed: {e}"),
    };
    other.text_object_splice(&f, 1, 1, "").unwrap();
    other.text_object_splice(&f, 2, 0, "XY").unwrap();
    other.commit();
    other.text_object_create(&side, "alt").unwrap();
    let alt = object_id(&*other, &side, "alt");
    other.text_object_splice(&alt, 0, 0, "new").unwrap();
    other.commit();
    let before: Vec<char> = store.text_object_read(&f).unwrap().chars().collect();
    store.begin_log();
    store.merge(&mut *other).unwrap();
    let patches = store.take_patches();
    assert!(
        !patches
            .iter()
            .any(|p| matches!(p.action, PatchAction::Reset)),
        "a field edit is no reset: {patches:#?}"
    );
    let mut replay = before;
    for p in patches.iter().filter(|p| p.obj == f) {
        assert_eq!(Some(p.path.clone()), store.path_of(&f));
        match &p.action {
            PatchAction::SpliceText { index, text, .. } => {
                replay.splice(*index..*index, text.chars());
            }
            PatchAction::DeleteSeq { index, len } => {
                replay.drain(*index..*index + *len);
            }
            other => panic!("not a text patch: {other:?}"),
        }
    }
    assert_eq!(replay.iter().collect::<String>(), "a🌍XYcd");
    assert_eq!(store.text_object_read(&f).unwrap(), "a🌍XYcd");
    assert!(
        patches.iter().any(|p| p.obj == side),
        "the new field's put: {patches:#?}"
    );
    let alt_text: String = patches
        .iter()
        .filter(|p| p.obj == alt)
        .filter_map(|p| match &p.action {
            PatchAction::SpliceText { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(alt_text, "new", "the new field's text: {patches:#?}");
    assert!(
        patches.iter().all(|p| p.obj != l.content),
        "nothing on the sequence: {patches:#?}"
    );
}

/// One conformance case: takes a fresh, empty store, panics on the first
/// thing it finds wrong.
pub type ConformanceCase = fn(&mut dyn Store);

/// Every case, by name. A harness runs each on a fresh store.
pub fn all() -> Vec<(&'static str, ConformanceCase)> {
    vec![
        (
            "an_empty_store_has_a_root_and_nothing_else",
            an_empty_store_has_a_root_and_nothing_else,
        ),
        (
            "the_layout_is_built_through_the_trait",
            the_layout_is_built_through_the_trait,
        ),
        (
            "the_root_marker_is_position_zero",
            the_root_marker_is_position_zero,
        ),
        (
            "text_is_one_element_per_code_point",
            text_is_one_element_per_code_point,
        ),
        ("ids_are_stable_across_edits", ids_are_stable_across_edits),
        ("delete_takes_markers_with_it", delete_takes_markers_with_it),
        (
            "spans_group_by_marks_and_break_at_markers",
            spans_group_by_marks_and_break_at_markers,
        ),
        (
            "insert_block_creates_objects_by_key",
            insert_block_creates_objects_by_key,
        ),
        ("a_mark_covers_its_range", a_mark_covers_its_range),
        (
            "a_mark_over_a_marker_alone_is_on_that_marker",
            a_mark_over_a_marker_alone_is_on_that_marker,
        ),
        (
            "a_mark_across_a_marker_is_on_the_text_and_the_marker",
            a_mark_across_a_marker_is_on_the_text_and_the_marker,
        ),
        (
            "a_cleared_sub_range_across_a_marker_is_absent_from_it",
            a_cleared_sub_range_across_a_marker_is_absent_from_it,
        ),
        (
            "deleting_text_beside_a_marker_keeps_the_markers_marks",
            deleting_text_beside_a_marker_keeps_the_markers_marks,
        ),
        (
            "a_peers_mark_on_a_marker_survives_a_delete_beside_it",
            a_peers_mark_on_a_marker_survives_a_delete_beside_it,
        ),
        (
            "expand_none_keeps_boundary_inserts_outside",
            expand_none_keeps_boundary_inserts_outside,
        ),
        (
            "expand_before_joins_inserts_at_the_start",
            expand_before_joins_inserts_at_the_start,
        ),
        (
            "expand_after_joins_inserts_at_the_end",
            expand_after_joins_inserts_at_the_end,
        ),
        (
            "expand_both_joins_inserts_at_either_end",
            expand_both_joins_inserts_at_either_end,
        ),
        (
            "clearing_is_a_none_mark_in_patches_and_absent_in_reads",
            clearing_is_a_none_mark_in_patches_and_absent_in_reads,
        ),
        (
            "text_at_a_cleared_edge_joins_the_clearing",
            text_at_a_cleared_edge_joins_the_clearing,
        ),
        (
            "typing_at_a_seam_between_two_calls_with_the_same_value",
            typing_at_a_seam_between_two_calls_with_the_same_value,
        ),
        (
            "typing_where_a_later_value_or_clearing_meets_an_earlier_run",
            typing_where_a_later_value_or_clearing_meets_an_earlier_run,
        ),
        (
            "typing_where_a_name_changed_expansion_between_calls",
            typing_where_a_name_changed_expansion_between_calls,
        ),
        (
            "typing_where_deleted_elements_lie_between_the_neighbors",
            typing_where_deleted_elements_lie_between_the_neighbors,
        ),
        (
            "a_splice_patch_carries_the_marks_the_text_got",
            a_splice_patch_carries_the_marks_the_text_got,
        ),
        (
            "maps_hold_scalars_and_objects",
            maps_hold_scalars_and_objects,
        ),
        (
            "a_replaced_object_has_no_path",
            a_replaced_object_has_no_path,
        ),
        (
            "a_deleted_marker_and_what_hangs_from_it_have_no_path",
            a_deleted_marker_and_what_hangs_from_it_have_no_path,
        ),
        (
            "put_tree_creates_the_whole_tree",
            put_tree_creates_the_whole_tree,
        ),
        (
            "lists_keep_identity_across_neighbor_edits",
            lists_keep_identity_across_neighbor_edits,
        ),
        ("every_scalar_round_trips", every_scalar_round_trips),
        (
            "a_new_marker_takes_marks_as_inserted_text_does",
            a_new_marker_takes_marks_as_inserted_text_does,
        ),
        (
            "a_text_sequence_goes_only_at_a_key_of_the_root",
            a_text_sequence_goes_only_at_a_key_of_the_root,
        ),
        (
            "objects_nest_no_deeper_than_a_document_may",
            objects_nest_no_deeper_than_a_document_may,
        ),
        (
            "extreme_positions_and_lengths_are_refused",
            extreme_positions_and_lengths_are_refused,
        ),
        ("wrong_objects_are_refused", wrong_objects_are_refused),
        (
            "a_field_text_is_read_and_spliced_by_identity",
            a_field_text_is_read_and_spliced_by_identity,
        ),
        (
            "a_field_text_leaves_the_sequence_alone",
            a_field_text_leaves_the_sequence_alone,
        ),
        (
            "a_field_text_refuses_what_is_not_its_own",
            a_field_text_refuses_what_is_not_its_own,
        ),
        (
            "a_tree_carries_its_field_texts",
            a_tree_carries_its_field_texts,
        ),
        (
            "a_field_texts_patches_land_on_the_field",
            a_field_texts_patches_land_on_the_field,
        ),
        (
            "abandon_takes_field_texts_back",
            abandon_takes_field_texts_back,
        ),
        (
            "concurrent_field_splices_both_survive_a_merge",
            concurrent_field_splices_both_survive_a_merge,
        ),
        (
            "a_deleted_elements_cursor_keeps_its_place_among_a_peers_insertions",
            a_deleted_elements_cursor_keeps_its_place_among_a_peers_insertions,
        ),
        (
            "a_merged_field_edit_is_patched_on_the_field",
            a_merged_field_edit_is_patched_on_the_field,
        ),
        (
            "cursors_name_elements_and_survive_edits",
            cursors_name_elements_and_survive_edits,
        ),
        (
            "a_cursor_on_a_deleted_element_resolves_to_its_neighbor",
            a_cursor_on_a_deleted_element_resolves_to_its_neighbor,
        ),
        (
            "text_typed_at_a_deleted_place_sits_on_one_side_of_it",
            text_typed_at_a_deleted_place_sits_on_one_side_of_it,
        ),
        (
            "cursors_that_name_no_element_are_refused",
            cursors_that_name_no_element_are_refused,
        ),
        (
            "a_deleted_tail_reads_as_the_length_at_a_version",
            a_deleted_tail_reads_as_the_length_at_a_version,
        ),
        (
            "reads_at_the_current_version_match_the_present",
            reads_at_the_current_version_match_the_present,
        ),
        (
            "reads_at_an_earlier_version_see_the_sequence_as_it_was",
            reads_at_an_earlier_version_see_the_sequence_as_it_was,
        ),
        (
            "version_reads_answer_only_with_the_history_capability",
            version_reads_answer_only_with_the_history_capability,
        ),
        (
            "the_version_moves_only_with_a_commit_that_did_something",
            the_version_moves_only_with_a_commit_that_did_something,
        ),
        (
            "a_put_of_the_value_already_there_is_no_change",
            a_put_of_the_value_already_there_is_no_change,
        ),
        (
            "abandon_rolls_back_everything_since_the_last_commit",
            abandon_rolls_back_everything_since_the_last_commit,
        ),
        (
            "abandon_reports_what_it_put_back_under_new_ids",
            abandon_reports_what_it_put_back_under_new_ids,
        ),
        (
            "patches_are_collected_only_between_begin_log_and_take",
            patches_are_collected_only_between_begin_log_and_take,
        ),
        (
            "patches_arrive_in_running_coordinates",
            patches_arrive_in_running_coordinates,
        ),
        (
            "patches_route_by_object_and_path",
            patches_route_by_object_and_path,
        ),
        (
            "abandon_drops_the_log_and_stops_logging",
            abandon_drops_the_log_and_stops_logging,
        ),
        ("capabilities_tell_the_truth", capabilities_tell_the_truth),
        (
            "a_fork_has_the_same_content_and_its_own_actor",
            a_fork_has_the_same_content_and_its_own_actor,
        ),
        (
            "a_merge_commits_the_open_transaction_first",
            a_merge_commits_the_open_transaction_first,
        ),
        (
            "a_copy_and_its_original_part_versions_once_both_commit",
            a_copy_and_its_original_part_versions_once_both_commit,
        ),
        (
            "a_merge_of_another_document_is_refused",
            a_merge_of_another_document_is_refused,
        ),
        (
            "a_packet_is_taken_whole_or_not_at_all",
            a_packet_is_taken_whole_or_not_at_all,
        ),
        (
            "writes_into_a_marker_a_merge_deleted_go_through",
            writes_into_a_marker_a_merge_deleted_go_through,
        ),
        (
            "a_clone_is_an_independent_copy_between_transactions",
            a_clone_is_an_independent_copy_between_transactions,
        ),
        (
            "random_merges_patch_and_read_as_a_fresh_copy",
            random_merges_patch_and_read_as_a_fresh_copy,
        ),
        (
            "random_scripts_read_as_on_the_memory_store",
            random_scripts_read_as_on_the_memory_store,
        ),
    ]
}
