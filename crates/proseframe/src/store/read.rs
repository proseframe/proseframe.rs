use crate::store::{At, Entry, Kind, Map, Store, Value};
#[cfg(any(test, feature = "testing", feature = "yrs"))]
use {
    crate::store::{ListItem, ObjectId},
    std::collections::BTreeMap,
};

pub(crate) const MAX_NESTING: usize = 128;

pub(crate) fn nesting(value: &Value) -> usize {
    let mut deepest = 0;
    let mut stack = vec![(value, 0usize)];
    while let Some((v, depth)) = stack.pop() {
        match v {
            Value::Scalar(_) => {}
            Value::Text(_) => deepest = deepest.max(depth + 1),
            Value::Map(m) => {
                deepest = deepest.max(depth + 1);
                stack.extend(m.values().map(|c| (c, depth + 1)));
            }
            Value::List(l) => {
                deepest = deepest.max(depth + 1);
                stack.extend(l.iter().map(|c| (c, depth + 1)));
            }
        }
    }
    deepest
}

pub(crate) fn check_depth(depth: usize, levels: usize) -> crate::store::Result<()> {
    if depth.saturating_add(levels) > MAX_NESTING {
        return Err(crate::store::StoreError::Unsupported(
            "an object nested deeper than a document may be",
        ));
    }
    Ok(())
}

pub(crate) fn depth_of<S: Store + ?Sized>(store: &S, obj: &crate::store::ObjectId) -> usize {
    store.path_of(obj).map_or(0, |path| path.len())
}

const MARKER_DEPTH: usize = 2;

pub(crate) fn check_marker_depth(map: &Map) -> crate::store::Result<()> {
    for value in map.values() {
        check_depth(MARKER_DEPTH, nesting(value))?;
    }
    Ok(())
}

pub(crate) fn value_of(store: &dyn Store, entry: &Entry) -> Option<Value> {
    value_read(store, entry, true, MAX_NESTING)
}

pub(crate) fn value_without_texts(store: &dyn Store, entry: &Entry) -> Option<Value> {
    value_read(store, entry, false, MAX_NESTING)
}

pub(crate) fn hydrate<S: Store + ?Sized>(
    store: &S,
    obj: &crate::store::ObjectId,
) -> crate::store::Result<Value> {
    let kind = store
        .object_kind(obj)
        .ok_or_else(|| crate::store::StoreError::NoSuchObject(obj.clone()))?;
    match kind {
        Kind::Text if store.path_of(obj).is_some_and(|path| path.len() == 1) => {
            Err(crate::store::StoreError::Unsupported(
                "hydrating the text sequence; read it with spans()",
            ))
        }
        Kind::Text => store.text_object_read(obj).map(Value::Text),
        Kind::Map | Kind::List => {
            value_read(store, &Entry::Object(obj.clone(), kind), true, MAX_NESTING)
                .ok_or_else(|| crate::store::StoreError::NoSuchObject(obj.clone()))
        }
    }
}

fn value_read<S: Store + ?Sized>(
    store: &S,
    entry: &Entry,
    texts: bool,
    levels: usize,
) -> Option<Value> {
    match entry {
        Entry::Scalar(s) => Some(Value::Scalar(s.clone())),
        Entry::Object(..) if levels == 0 => None,
        Entry::Object(id, Kind::Text) if texts => store.text_object_read(id).ok().map(Value::Text),
        Entry::Object(_, Kind::Text) => None,
        Entry::Object(id, Kind::Map) => Some(Value::Map(
            store
                .keys(id)
                .into_iter()
                .filter_map(|k| {
                    let value = value_read(store, &store.get(id, At::Key(&k))?, texts, levels - 1)?;
                    Some((k, value))
                })
                .collect(),
        )),
        Entry::Object(id, Kind::List) => Some(Value::List(
            (0..store.list_ids(id).len())
                .filter_map(|i| store.get(id, At::Index(i)))
                .filter_map(|item| match item {
                    Entry::Object(_, Kind::Text) => None,
                    item => value_read(store, &item, texts, levels - 1),
                })
                .collect(),
        )),
    }
}

#[cfg(any(test, feature = "testing", feature = "yrs"))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    Map(BTreeMap<String, Entry>),
    List(Vec<ListItem>),
}

#[cfg(any(test, feature = "testing", feature = "yrs"))]
pub(crate) fn read_objects(
    store: &dyn Store,
    obj: &ObjectId,
    kind: Kind,
    keep: &mut dyn FnMut(ObjectId, Node),
) {
    let node = match kind {
        Kind::Text => return,
        Kind::Map => {
            let mut map = BTreeMap::new();
            for k in store.keys(obj) {
                let Some(entry) = store.get(obj, At::Key(&k)) else {
                    continue;
                };
                if let Entry::Object(id, kind) = &entry {
                    read_objects(store, id, *kind, keep);
                }
                map.insert(k, entry);
            }
            Node::Map(map)
        }
        Kind::List => {
            let mut items = Vec::new();
            for (i, element) in store.list_ids(obj).into_iter().enumerate() {
                let Some(entry) = store.get(obj, At::Index(i)) else {
                    continue;
                };
                let item = (entry, element);
                if let Entry::Object(id, kind) = &item.0 {
                    read_objects(store, id, *kind, keep);
                }
                items.push(item);
            }
            Node::List(items)
        }
    };
    keep(obj.clone(), node);
}
