use std::collections::BTreeMap;

use crate::store::read::value_of;
use crate::store::{At, Entry, Kind, MarkSet, ObjectId, Scalar, Segment, Store, Value};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};

const LAYOUT_KEYS: [&str; 4] = ["id", "content", "meta", "objects"];

impl Document {
    pub_for_internals_item! {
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

            self.wrap_like(store)
        }
    }

    fn copy_sequence(&self, target: &mut dyn Store) -> Result<()> {
        let mut runs = Runs::default();
        let mut pos = 0;
        for span in &self.store.spans() {
            match span {
                Segment::Block { map, marks, .. } => {
                    runs.step(marks, pos);
                    target.insert_block(pos, map)?;
                    pos += 1;
                }
                Segment::Text { text, marks } => {
                    runs.step(marks, pos);
                    target.insert_text(pos, text)?;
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
