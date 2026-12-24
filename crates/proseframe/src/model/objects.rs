//! Side objects: named structures beside the text, for what a document
//! carries that is not a run of characters.
//!
//! ```
//! # #[cfg(feature = "automerge")] {
//! # use proseframe::model::Document;
//! let mut doc = Document::new();
//! doc.create_object("table-1").unwrap();
//! doc.object_put(&["table-1", "caption"], "Findings").unwrap();
//! doc.object_put_map(&["table-1", "style"]).unwrap();
//! doc.object_put(&["table-1", "style", "striped"], true).unwrap();
//! doc.object_put_list(&["table-1", "rows"]).unwrap();
//! doc.list_push(&["table-1", "rows"], "row-a").unwrap();
//! doc.list_push(&["table-1", "rows"], "row-b").unwrap();
//!
//! assert_eq!(doc.object_get(&["table-1", "caption"]).unwrap().as_str(), Some("Findings"));
//! assert_eq!(doc.list(&["table-1", "rows"]).unwrap().len(), 2);
//! # }
//! ```

use std::collections::BTreeMap;

use crate::store::{At, Entry, Kind, ObjectId, Value};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::range::Range;
use crate::model::schema::{AttrSpec, AttrValue};

const OBJECTS: &str = "objects";

/// What a path in a side object holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectValue {
    /// A string, an integer or a boolean.
    Scalar(AttrValue),
    /// A nested map, its keys sorted.
    Map(BTreeMap<String, ObjectValue>),
    /// An ordered list of scalars.
    List(Vec<AttrValue>),
    /// A field text's string: a text that merges character by character
    /// (`crate::model::fields`). Written into a map
    /// ([`ObjectWriter::set`](crate::document::ObjectWriter::set)), a fresh field text holding it.
    Text(String),
}

impl ObjectValue {
    /// The scalar, if this is one.
    pub fn as_scalar(&self) -> Option<&AttrValue> {
        match self {
            ObjectValue::Scalar(v) => Some(v),
            _ => None,
        }
    }

    /// The string, if this is a string scalar.
    pub fn as_str(&self) -> Option<&str> {
        self.as_scalar().and_then(AttrValue::as_str)
    }

    /// The integer, if this is an integer scalar.
    pub fn as_int(&self) -> Option<i64> {
        self.as_scalar().and_then(AttrValue::as_int)
    }

    /// The boolean, if this is a boolean scalar.
    pub fn as_bool(&self) -> Option<bool> {
        self.as_scalar().and_then(AttrValue::as_bool)
    }

    /// The nested map, if this is one.
    pub fn as_map(&self) -> Option<&BTreeMap<String, ObjectValue>> {
        match self {
            ObjectValue::Map(map) => Some(map),
            _ => None,
        }
    }

    /// The list, if this is one.
    pub fn as_list(&self) -> Option<&[AttrValue]> {
        match self {
            ObjectValue::List(items) => Some(items),
            _ => None,
        }
    }

    /// The field text's string, if this is one.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ObjectValue::Text(text) => Some(text),
            _ => None,
        }
    }
}

impl<T: Into<AttrValue>> From<T> for ObjectValue {
    fn from(value: T) -> ObjectValue {
        ObjectValue::Scalar(value.into())
    }
}

impl From<BTreeMap<String, ObjectValue>> for ObjectValue {
    fn from(map: BTreeMap<String, ObjectValue>) -> ObjectValue {
        ObjectValue::Map(map)
    }
}

impl From<Vec<AttrValue>> for ObjectValue {
    fn from(items: Vec<AttrValue>) -> ObjectValue {
        ObjectValue::List(items)
    }
}

impl ObjectValue {
    pub(crate) fn to_value(&self) -> Value {
        match self {
            ObjectValue::Scalar(v) => Value::Scalar(v.to_scalar()),
            ObjectValue::Map(map) => Value::Map(
                map.iter()
                    .map(|(key, value)| (key.clone(), value.to_value()))
                    .collect(),
            ),
            ObjectValue::List(items) => {
                Value::List(items.iter().map(|v| Value::Scalar(v.to_scalar())).collect())
            }
            ObjectValue::Text(text) => Value::Text(text.clone()),
        }
    }
}

impl Document {
    /// The names of the side objects, sorted. Every root is read (see
    /// `Self::objects_roots`), so a name only one of two conflicting
    /// roots holds is still listed.
    pub fn object_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .object_roots()
            .iter()
            .flat_map(|root| self.store.keys(root))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// True when a side object of this name exists.
    pub fn has_object(&self, name: &str) -> bool {
        self.object_path_id(&[name]).is_some()
    }

    /// Everything at a path: a scalar, a nested map (whole) or a list.
    /// `None` when the path does not resolve.
    pub fn object_get(&self, path: &[&str]) -> Option<ObjectValue> {
        let (owner, last) = self.resolve_path(path)?;
        self.value_at(&owner, last)
    }

    /// The list at a path, as scalars. `None` when the path does not
    /// resolve or holds something else.
    pub fn list(&self, path: &[&str]) -> Option<Vec<AttrValue>> {
        match self.object_get(path)? {
            ObjectValue::List(items) => Some(items),
            _ => None,
        }
    }

    /// How long the list at a path is. `None` when it is not a list.
    pub fn list_len(&self, path: &[&str]) -> Option<usize> {
        let id = self.object_path_id(path)?;
        (self.store.object_kind(&id) == Some(Kind::List)).then(|| self.store.list_ids(&id).len())
    }

    pub_for_internals_item! {
        fn create_object(&mut self, name: &str) -> Result<()> {
            if self.has_object(name) {
                return Err(ModelError::Invariant(format!(
                    "a side object named {name} already exists"
                )));
            }
            self.record(|d| d.p_put_side_object(name, &Value::empty_map()).map(drop))
        }
    }

    pub_for_internals_item! {
        fn remove_object(&mut self, name: &str) -> Result<bool> {
            if !self.has_object(name) {
                return Ok(false);
            }
            let roots: Vec<ObjectId> = self.object_roots_holding(name);
            self.record(|d| {
                for root in &roots {
                    d.p_delete_key(root, name)?;
                }
                d.pending_object(name);
                Ok(true)
            })
        }
    }

    pub_for_internals_item! {
        fn object_put(&mut self, path: &[&str], value: impl Into<AttrValue>) -> Result<()> {
            self.write_path(path, &Value::Scalar(value.into().to_scalar()))
        }
    }

    pub_for_internals_item! {
        fn object_put_map(&mut self, path: &[&str]) -> Result<()> {
            self.write_path(path, &Value::empty_map())
        }
    }

    pub_for_internals_item! {
        fn object_put_list(&mut self, path: &[&str]) -> Result<()> {
            self.write_path(path, &Value::empty_list())
        }
    }

    pub_for_internals_item! {
        fn object_set(&mut self, path: &[&str], value: &ObjectValue) -> Result<()> {
            if let ObjectValue::Scalar(v) = value {
                return self.object_put(path, v.clone());
            }
            self.grouped(|d| d.object_set_inner(path, value))
        }
    }

    pub(crate) fn write_path(&mut self, path: &[&str], value: &Value) -> Result<()> {
        let (owner, key) = self.writable(path)?;
        let object = path[0];
        self.record(|d| {
            match value {
                Value::Scalar(scalar) => d.p_put(&owner, &key, scalar.clone())?,
                value => {
                    d.p_put_object(&owner, &key, value)?;
                }
            }
            d.pending_object(object);
            Ok(())
        })
    }

    fn object_set_inner(&mut self, path: &[&str], value: &ObjectValue) -> Result<()> {
        match value {
            ObjectValue::Scalar(v) => self.object_put(path, v.clone()),
            ObjectValue::Text(text) => self.object_put_text(path, text),
            ObjectValue::List(items) => {
                self.object_put_list(path)?;
                for item in items {
                    self.list_push(path, item.clone())?;
                }
                Ok(())
            }
            ObjectValue::Map(map) => {
                self.object_put_map(path)?;
                for (key, child) in map {
                    let mut child_path: Vec<&str> = path.to_vec();
                    child_path.push(key.as_str());
                    self.object_set_inner(&child_path, child)?;
                }
                Ok(())
            }
        }
    }

    pub_for_internals_item! {
        fn object_delete(&mut self, path: &[&str]) -> Result<bool> {
            let (owner, key) = self.writable(path)?;
            if self.store.get(&owner, At::Key(key.as_str())).is_none() {
                return Ok(false);
            }
            let object = path[0];
            self.record(|d| {
                d.p_delete_key(&owner, &key)?;
                d.pending_object(object);
                Ok(true)
            })
        }
    }

    pub_for_internals_item! {
        fn list_insert(
            &mut self,
            path: &[&str],
            index: usize,
            value: impl Into<AttrValue>,
        ) -> Result<()> {
            let list = self.list_id(path)?;
            let index = index.min(self.store.list_ids(&list).len());
            let value = value.into().to_scalar();
            self.record(|d| d.p_list_insert(&list, index, value))
        }
    }

    pub_for_internals_item! {
        fn list_push(&mut self, path: &[&str], value: impl Into<AttrValue>) -> Result<()> {
            self.list_insert(path, usize::MAX, value)
        }
    }

    pub_for_internals_item! {
        fn list_delete(&mut self, path: &[&str], index: usize) -> Result<bool> {
            let list = self.list_id(path)?;
            if index >= self.store.list_ids(&list).len() {
                return Ok(false);
            }
            self.record(|d| d.p_list_delete(&list, index))
        }
    }

    pub(crate) fn maps_at(&self, owner: &ObjectId, key: &str) -> Vec<ObjectId> {
        let mut maps = Vec::new();
        if let Some(Entry::Object(id, Kind::Map)) = self.store.get(owner, At::Key(key)) {
            maps.push(id);
        }
        if maps.is_empty() {
            return maps;
        }
        for entry in self.store.get_all(owner, At::Key(key)) {
            if let Entry::Object(id, Kind::Map) = entry
                && !maps.contains(&id)
            {
                maps.push(id);
            }
        }
        maps
    }

    pub(crate) fn object_roots_holding(&self, name: &str) -> Vec<ObjectId> {
        self.object_roots()
            .into_iter()
            .filter(|root| self.store.get(root, At::Key(name)).is_some())
            .collect()
    }

    pub(crate) fn object_roots(&self) -> Vec<ObjectId> {
        let root = ObjectId::root();
        let mut roots = Vec::new();
        if let Some(Entry::Object(id, Kind::Map)) = self.store.get(&root, At::Key(OBJECTS)) {
            roots.push(id);
        }
        for entry in self.store.get_all(&root, At::Key(OBJECTS)) {
            if let Entry::Object(id, Kind::Map) = entry
                && !roots.contains(&id)
            {
                roots.push(id);
            }
        }
        roots
    }

    pub(crate) fn objects_root(&mut self) -> Result<ObjectId> {
        if let Some(id) = self.object_roots().into_iter().next() {
            return Ok(id);
        }
        self.p_put_object(&ObjectId::root(), OBJECTS, &Value::empty_map())
    }

    pub(crate) fn object_map_for_write(&mut self, name: &str) -> Result<ObjectId> {
        if let Some(id) = self.object_path_id(&[name])
            && self.store.object_kind(&id) == Some(Kind::Map)
        {
            return Ok(id);
        }
        self.p_put_side_object(name, &Value::empty_map())
    }

    pub(crate) fn p_put_side_object(&mut self, name: &str, value: &Value) -> Result<ObjectId> {
        let root = self.objects_root()?;
        let id = self.p_put_object(&root, name, value)?;
        self.pending_object(name);
        Ok(id)
    }

    pub(crate) fn write_object_key(
        &mut self,
        name: &str,
        key: &str,
        value: &ObjectValue,
    ) -> Result<()> {
        if !self.has_object(name) {
            self.create_object(name)?;
        }
        self.object_set(&[name, key], value)
    }

    pub(crate) fn remove_instances(
        &mut self,
        names: Vec<String>,
        mut deletions: Vec<Range>,
    ) -> Result<()> {
        let takes: Vec<(String, Option<Range>, Vec<ObjectId>)> = names
            .into_iter()
            .map(|name| {
                let extent = self.cache.stored_extent(&name, &self.schema);
                let roots = self.object_roots_holding(&name);
                (name, extent, roots)
            })
            .collect();
        deletions.sort_by_key(|range| range.start);
        self.record(|d| {
            for (name, extent, _) in &takes {
                if let Some(extent) = extent {
                    d.p_mark(*extent, name, None)?;
                }
            }
            for range in deletions.into_iter().rev() {
                d.p_delete(range.start, range.len())?;
            }
            for (name, _, roots) in &takes {
                for root in roots {
                    d.p_delete_key(root, name)?;
                }
                d.pending_object(name);
            }
            Ok(())
        })
    }

    pub(crate) fn object_attrs(
        &self,
        name: &str,
        specs: Option<&[AttrSpec]>,
    ) -> BTreeMap<String, AttrValue> {
        let stored = self.object_scalars(name);
        let Some(specs) = specs else {
            return stored;
        };
        specs
            .iter()
            .filter_map(|attr| {
                let value = stored.get(&attr.key).or(attr.default.as_ref())?;
                Some((attr.key.clone(), value.clone()))
            })
            .collect()
    }

    pub(crate) fn changed_attrs<'a>(
        &self,
        name: &str,
        attrs: &'a BTreeMap<String, AttrValue>,
    ) -> Vec<(&'a String, &'a AttrValue)> {
        let fresh = !self.has_object(name);
        let stored = self.object_scalars(name);
        attrs
            .iter()
            .filter(|(key, value)| fresh || stored.get(*key) != Some(*value))
            .collect()
    }

    pub(crate) fn p_put_attrs(
        &mut self,
        name: &str,
        attrs: &[(&String, &AttrValue)],
    ) -> Result<()> {
        let object = self.object_map_for_write(name)?;
        for (key, value) in attrs {
            self.p_put(&object, key, value.to_scalar())?;
        }
        Ok(())
    }

    pub(crate) fn object_scalars(&self, name: &str) -> BTreeMap<String, AttrValue> {
        let mut out = BTreeMap::new();
        for root in self.object_roots() {
            for map in self.maps_at(&root, name) {
                for (key, value) in self.read_map(&map) {
                    if let ObjectValue::Scalar(value) = value {
                        out.entry(key).or_insert(value);
                    }
                }
            }
        }
        out
    }

    fn object_path_id(&self, path: &[&str]) -> Option<ObjectId> {
        let (owner, last) = self.resolve_path(path)?;
        match self.store.get(&owner, At::Key(last)) {
            Some(Entry::Object(id, _)) => Some(id),
            _ => None,
        }
    }

    fn resolve_path<'a>(&self, path: &'a [&'a str]) -> Option<(ObjectId, &'a str)> {
        let mut for_a_write = None;
        for root in self.object_roots() {
            let Some((owner, last)) = self.walk(&root, path) else {
                continue;
            };
            if self.store.get(&owner, At::Key(last)).is_some() {
                return Some((owner, last));
            }
            for_a_write.get_or_insert((owner, last));
        }
        for_a_write
    }

    fn walk<'a>(&self, root: &ObjectId, path: &'a [&'a str]) -> Option<(ObjectId, &'a str)> {
        let (last, parents) = path.split_last()?;
        let mut current = root.clone();
        for key in parents {
            match self.store.get(&current, At::Key(key)) {
                Some(Entry::Object(id, _)) => current = id,
                _ => return None,
            }
        }
        Some((current, last))
    }

    pub(crate) fn object_maps(&self, name: &str) -> Vec<ObjectId> {
        self.object_roots()
            .iter()
            .flat_map(|root| self.maps_at(root, name))
            .collect()
    }

    fn writable(&mut self, path: &[&str]) -> Result<(ObjectId, String)> {
        if path.len() < 2 {
            return Err(ModelError::Invariant(
                "a side-object path is an object name and at least one key".into(),
            ));
        }
        let (owner, key) = self
            .resolve_path(path)
            .ok_or_else(|| no_such_path(path, "no map there"))?;
        Ok((owner, key.to_owned()))
    }

    pub(crate) fn list_id(&self, path: &[&str]) -> Result<ObjectId> {
        let id = self
            .object_path_id(path)
            .ok_or_else(|| no_such_path(path, "nothing there"))?;
        if self.store.object_kind(&id) != Some(Kind::List) {
            return Err(no_such_path(path, "not a list"));
        }
        Ok(id)
    }

    fn value_at(&self, owner: &ObjectId, key: &str) -> Option<ObjectValue> {
        match self.store.get(owner, At::Key(key))? {
            Entry::Scalar(s) => AttrValue::from_scalar(&s).map(ObjectValue::Scalar),
            Entry::Object(id, Kind::List) => Some(ObjectValue::List(self.read_list(&id))),
            Entry::Object(id, Kind::Text) => {
                self.store.text_object_read(&id).ok().map(ObjectValue::Text)
            }
            Entry::Object(id, _) => Some(ObjectValue::Map(self.read_map(&id))),
        }
    }

    fn read_list(&self, id: &ObjectId) -> Vec<AttrValue> {
        (0..self.store.list_ids(id).len())
            .filter_map(|i| match self.store.get(id, At::Index(i))? {
                Entry::Scalar(s) => AttrValue::from_scalar(&s),
                Entry::Object(..) => None,
            })
            .collect()
    }

    pub(crate) fn read_map(&self, id: &ObjectId) -> BTreeMap<String, ObjectValue> {
        self.store
            .keys(id)
            .into_iter()
            .filter_map(|key| Some((key.clone(), self.value_at(id, &key)?)))
            .collect()
    }

    pub(crate) fn pending_object(&mut self, name: &str) {
        self.pending.note_object(name);
    }
}

fn no_such_path(path: &[&str], why: &str) -> ModelError {
    ModelError::Invariant(format!("side object {}: {why}", path.join(".")))
}
