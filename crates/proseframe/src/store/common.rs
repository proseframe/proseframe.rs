use std::collections::{BTreeMap, BTreeSet};

use crate::store::read::{check_depth, depth_of, nesting, value_without_texts};
use crate::store::{
    Entry, Expand, Kind, Map, MarkSet, ObjectId, Patch, PatchAction, Result, Segment, Store,
    StoreError, Value,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ElemKind {
    Char(char),
    Block(ObjectId),
}

pub(crate) trait StoredMark: Clone {
    fn same_value(&self, other: &Self) -> bool;
    fn expand(&self) -> Expand;
}

pub(crate) fn inherited<M: StoredMark>(
    left: Option<&BTreeMap<String, M>>,
    right: Option<&BTreeMap<String, M>>,
) -> BTreeMap<String, M> {
    let names: BTreeSet<&str> = left
        .into_iter()
        .chain(right)
        .flat_map(|m| m.keys().map(String::as_str))
        .collect();
    let mut out = BTreeMap::new();
    for name in names {
        let l = left.and_then(|m| m.get(name));
        let r = right.and_then(|m| m.get(name));
        let chosen = match (l, r) {
            (Some(l), Some(r)) if l.same_value(r) => Some(l),
            (l, r) => {
                let from_left = l.filter(|m| matches!(m.expand(), Expand::After | Expand::Both));
                let from_right = r.filter(|m| matches!(m.expand(), Expand::Before | Expand::Both));
                from_right.or(from_left)
            }
        };
        if let Some(m) = chosen {
            out.insert(name.to_owned(), m.clone());
        }
    }
    out
}

pub(crate) fn put_tree<S: Store + ?Sized>(
    store: &mut S,
    obj: &ObjectId,
    key: &str,
    value: &Value,
) -> Result<ObjectId> {
    let kind = match value {
        Value::Scalar(_) => return Err(StoreError::NotAnObject),
        Value::Text(text) => {
            check_depth(depth_of(store, obj), nesting(value))?;
            return put_text(store, obj, key, text);
        }
        Value::Map(_) => Kind::Map,
        Value::List(_) => Kind::List,
    };
    check_depth(depth_of(store, obj), nesting(value))?;
    let id = store.put_object(obj, key, kind)?;
    fill(store, &id, value)?;
    Ok(id)
}

pub(crate) fn put_text<S: Store + ?Sized>(
    store: &mut S,
    obj: &ObjectId,
    key: &str,
    text: &str,
) -> Result<ObjectId> {
    let id = store.text_object_create(obj, key)?;
    if !text.is_empty() {
        store.text_object_splice(&id, 0, 0, text)?;
    }
    Ok(id)
}

fn fill<S: Store + ?Sized>(store: &mut S, id: &ObjectId, value: &Value) -> Result<()> {
    match value {
        Value::Scalar(_) | Value::Text(_) => Err(StoreError::NotAnObject),
        Value::Map(map) => put_entries(store, id, map).map(drop),
        Value::List(items) => {
            for (index, item) in items.iter().enumerate() {
                match item {
                    Value::Scalar(s) => {
                        store.list_insert(id, index, s.clone())?;
                    }
                    Value::Text(_) => {
                        return Err(StoreError::Unsupported("a field text in a list"));
                    }
                    other => {
                        let kind = match other {
                            Value::Map(_) => Kind::Map,
                            _ => Kind::List,
                        };
                        let child = store.list_insert_object(id, index, kind)?;
                        fill(store, &child, other)?;
                    }
                }
            }
            Ok(())
        }
    }
}

pub(crate) fn put_entries<S: Store + ?Sized>(
    store: &mut S,
    obj: &ObjectId,
    map: &Map,
) -> Result<Vec<(String, ObjectId)>> {
    let mut created = Vec::new();
    for (key, value) in map {
        match value {
            Value::Scalar(s) => store.put(obj, key, s.clone())?,
            other => created.push((key.clone(), store.put_tree(obj, key, other)?)),
        }
    }
    Ok(created)
}

pub(crate) fn spans<'a>(
    store: &dyn Store,
    elems: impl Iterator<Item = (&'a ElemKind, MarkSet)>,
) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for (kind, marks) in elems {
        match kind {
            ElemKind::Block(id) => {
                let marker = Entry::Object(id.clone(), Kind::Map);
                let map = match value_without_texts(store, &marker) {
                    Some(Value::Map(map)) => map,
                    _ => Map::new(),
                };
                out.push(Segment::Block {
                    id: id.clone(),
                    map,
                    marks,
                });
            }
            ElemKind::Char(c) => match out.last_mut() {
                Some(Segment::Text { text, marks: m }) if *m == marks => text.push(*c),
                _ => out.push(Segment::Text {
                    text: c.to_string(),
                    marks,
                }),
            },
        }
    }
    out
}

pub(crate) fn patch_at(store: &dyn Store, obj: &ObjectId, action: PatchAction) -> Patch {
    Patch {
        obj: obj.clone(),
        path: store.path_of(obj).unwrap_or_default(),
        action,
    }
}

pub(crate) fn fresh_seed() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let pid = u64::from(std::process::id());
    let mut z = nanos ^ pid.rotate_left(32) ^ n.rotate_left(48);
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}
