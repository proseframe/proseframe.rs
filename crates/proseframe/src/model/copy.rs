use std::collections::BTreeMap;
use std::sync::Arc;

use crate::store::read::value_of;
use crate::store::{At, Entry, Kind, MarkSet, ObjectId, Scalar, Segment, Store, Value};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};

const LAYOUT_KEYS: [&str; 4] = ["id", "content", "meta", "objects"];

impl Document {
    pub_for_internals_item! {
        /// This document, transferred into `store`, which must be empty (no
        /// keys at its root; [`ModelError::Invariant`] otherwise).
        ///
        /// What the copy holds is what the document *reads* as: the same
        /// [`crate::model::DocumentId`]; every block marker with its whole map (as the store holds
        /// it, keys the model does not read included); the text with its marks, instanced marks
        /// (`<family>:<id>`) included, each mark written once per maximal run with the expansion
        /// [`Contents::expansion_for`](crate::model::Contents::expansion_for) gives its name, so
        /// text typed at its edges later joins it or not as it would here; the `meta` map; every
        /// side object in `objects` read whole (maps, nested maps, lists); and any other key at the
        /// store's root.
        ///
        /// Where replicas left a key holding conflicting maps (a side object
        /// two replicas both created, two `objects` roots) the copy holds
        /// **one** map with the union of
        /// their keys, the winner's value first, which is what every read
        /// here answers; the conflict itself is not carried.
        ///
        /// Not carried: the undo history (the copy starts with none), the
        /// recorded selection, and anything that is the source store's own
        /// rather than the document's: its history and versions, its actor,
        /// cleared marks (a store remembers a clearing as a mark of its own;
        /// the copy simply has no mark there), and the seams between marks
        /// applied separately. The copy writes each mark once per maximal
        /// run, so two abutting calls with the same value become one run, a
        /// value nested in another's run becomes three runs side by side,
        /// and each run takes the name's expansion now. Where the source
        /// store decides typing by its calls (the cases [`Store::mark`] calls
        /// store-defined: `Expansion::None` or `Expansion::Both`, or a
        /// policy changed after marking), text typed at such a seam may get
        /// different marks in the source and in the copy; everywhere else it
        /// gets the same. The copy is edited under the
        /// same schema, with the same expansion overrides, clock, undo group
        /// window and history depth, as [`Document::fork`] carries them. It
        /// is a new document in the store's sense: a merge with the source,
        /// or with another copy, is refused ([`Document::merge`]) even when
        /// both stores could merge.
        ///
        /// # Errors
        ///
        /// [`ModelError::Invariant`] when `store` is not empty, and the store's error.
        fn copy_to(&self, mut store: Box<dyn Store>) -> Result<Document> {
            let root = ObjectId::root();
            if !store.keys(&root).is_empty() {
                return Err(ModelError::Invariant(
                    "copy_to needs an empty store: its root already has keys".into(),
                ));
            }
            store.put(&root, "id", Scalar::from(self.id().as_str()))?;
            store.put_object(&root, "content", Kind::Text)?;
            let meta = store.put_object(&root, "meta", Kind::Map)?;
            let objects = store.put_object(&root, "objects", Kind::Map)?;

            self.copy_sequence(store.as_mut())?;

            for key in self.store.keys(&self.meta) {
                if let Some(value) = self.read_union(&self.meta, &key) {
                    write(store.as_mut(), &meta, &key, &value)?;
                }
            }
            let roots = self.object_roots();
            for name in self.object_names() {
                let value = roots
                    .iter()
                    .find(|r| self.store.get(r, At::Key(&name)).is_some())
                    .and_then(|r| self.read_union(r, &name));
                if let Some(value) = value {
                    write(store.as_mut(), &objects, &name, &value)?;
                }
            }
            for key in self.store.keys(&root) {
                if LAYOUT_KEYS.contains(&key.as_str()) {
                    continue;
                }
                if let Some(value) = self.read_union(&root, &key) {
                    write(store.as_mut(), &root, &key, &value)?;
                }
            }
            store.commit();

            let mut copy = Document::wrap(store, Arc::clone(&self.schema))?;
            copy.expansion = self.expansion.clone();
            copy.group_window_ms = self.group_window_ms;
            copy.history_depth = self.history_depth;
            copy.now_ms = self.now_ms;
            Ok(copy)
        }
    }

    fn copy_sequence(&self, target: &mut dyn Store) -> Result<()> {
        let spans = self.store.spans();
        let mut pos = 0;
        for span in &spans {
            match span {
                Segment::Block { map, .. } => {
                    target.insert_block(pos, map)?;
                    pos += 1;
                }
                Segment::Text { text, .. } => {
                    target.insert_text(pos, text)?;
                    pos += text.chars().count();
                }
            }
        }

        let mut runs = Runs::default();
        let mut pos = 0;
        for span in &spans {
            match span {
                Segment::Block { marks, .. } => {
                    runs.step(marks, pos);
                    pos += 1;
                }
                Segment::Text { text, marks } => {
                    runs.step(marks, pos);
                    pos += text.chars().count();
                }
            }
        }
        for (range, name, value) in runs.finish(pos) {
            let expand = self.expand_for(&name);
            target.mark(range, &name, Some(value), expand)?;
        }
        Ok(())
    }

    fn read_union(&self, owner: &ObjectId, key: &str) -> Option<Value> {
        let store = self.store.as_ref();
        match store.get(owner, At::Key(key))? {
            Entry::Object(_, Kind::Map) => {
                let mut union = crate::store::Map::new();
                for map in self.maps_at(owner, key) {
                    if let Some(Value::Map(entries)) =
                        value_of(store, &Entry::Object(map, Kind::Map))
                    {
                        for (k, v) in entries {
                            union.entry(k).or_insert(v);
                        }
                    }
                }
                Some(Value::Map(union))
            }
            entry => value_of(store, &entry),
        }
    }
}

fn write(store: &mut dyn Store, owner: &ObjectId, key: &str, value: &Value) -> Result<()> {
    match value {
        Value::Scalar(s) => store.put(owner, key, s.clone())?,
        tree => {
            store.put_tree(owner, key, tree)?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct Runs {
    open: BTreeMap<String, (Scalar, usize)>,
    done: Vec<(std::ops::Range<usize>, String, Scalar)>,
}

impl Runs {
    fn step(&mut self, marks: &MarkSet, at: usize) {
        let done = &mut self.done;
        self.open.retain(|name, (value, start)| {
            if marks.get(name) == Some(value) {
                return true;
            }
            done.push((*start..at, name.clone(), value.clone()));
            false
        });
        for (name, value) in marks {
            if !value.is_null() {
                self.open
                    .entry(name.clone())
                    .or_insert_with(|| (value.clone(), at));
            }
        }
    }

    fn finish(mut self, end: usize) -> Vec<(std::ops::Range<usize>, String, Scalar)> {
        for (name, (value, start)) in std::mem::take(&mut self.open) {
            self.done.push((start..end, name, value));
        }
        self.done
    }
}
