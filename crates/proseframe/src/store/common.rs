use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::store::read::{check_depth, depth_of, nesting, value_without_texts};
use crate::store::{
    At, Cursor, Element, ElementId, Entry, Expand, Kind, Map, MarkSet, ObjectId, Patch,
    PatchAction, PathKey, Result, Scalar, Segment, Side, Store, StoreError, Value,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ElemKind {
    Char(char),
    Block(ObjectId),
}

impl ElemKind {
    pub(crate) fn element(&self) -> Element {
        match self {
            ElemKind::Char(c) => Element::Char(*c),
            ElemKind::Block(id) => Element::Block(id.clone()),
        }
    }
}

pub(crate) trait StoredMark: Clone {
    fn same_value(&self, other: &Self) -> bool;
    fn expand(&self) -> Expand;
    fn shown(&self) -> Option<&Scalar>;
}

pub(crate) fn visible<M: StoredMark>(marks: &BTreeMap<String, M>) -> MarkSet {
    marks
        .iter()
        .filter_map(|(k, m)| Some((k.clone(), m.shown().filter(|v| !v.is_null())?.clone())))
        .collect()
}

pub(crate) fn check_position(pos: usize, len: usize) -> Result<()> {
    if pos > len {
        return Err(StoreError::InvalidPosition(pos));
    }
    Ok(())
}

pub(crate) fn check_span(at: usize, n: usize, len: usize) -> Result<()> {
    if at.checked_add(n).is_none_or(|end| end > len) {
        return Err(StoreError::InvalidRange(at..at.saturating_add(n)));
    }
    Ok(())
}

pub(crate) fn check_range(range: &Range<usize>, len: usize) -> Result<()> {
    if range.start > range.end || range.end > len {
        return Err(StoreError::InvalidRange(range.clone()));
    }
    Ok(())
}

pub(crate) fn check_put_object<S: Store + ?Sized>(
    store: &S,
    obj: &ObjectId,
    kind: Kind,
    has_sequence: bool,
) -> Result<()> {
    if kind != Kind::Text {
        return check_depth(depth_of(store, obj), 1);
    }
    if !obj.is_root() {
        return Err(StoreError::Unsupported(
            "a text sequence under a map other than the root",
        ));
    }
    if has_sequence {
        return Err(StoreError::Unsupported(
            "a second text sequence; a document has one",
        ));
    }
    Ok(())
}

pub(crate) fn check_field_text<S: Store + ?Sized>(store: &S, obj: &ObjectId) -> Result<()> {
    if obj.is_root() {
        return Err(StoreError::Unsupported(
            "a field text at a key of the root, where the sequence goes",
        ));
    }
    check_depth(depth_of(store, obj), 1)
}

pub(crate) fn check_list_object<S: Store + ?Sized>(
    store: &S,
    list: &ObjectId,
    kind: Kind,
) -> Result<()> {
    if kind == Kind::Text {
        return Err(StoreError::Unsupported("a text in a list"));
    }
    check_depth(depth_of(store, list), 1)
}

pub(crate) fn resolve(
    cursor: &Cursor,
    len: impl FnOnce() -> usize,
    at: impl FnOnce(&ElementId, Side) -> Result<usize>,
) -> Result<usize> {
    match cursor {
        Cursor::Start => Ok(0),
        Cursor::End => Ok(len()),
        Cursor::At(id, side) => at(id, *side),
    }
}

pub(crate) fn beside(place: usize, side: Side) -> usize {
    match side {
        Side::After => place,
        Side::Before => place.saturating_sub(1),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Parent {
    Map(ObjectId, String),
    List(ObjectId),
    Content,
}

pub(crate) trait Tree: Store {
    fn parent(&self, obj: &ObjectId) -> Option<&Parent>;
    fn list_index(&self, list: &ObjectId, obj: &ObjectId) -> Option<usize>;
    fn marker_index(&self, marker: &ObjectId) -> Option<(ObjectId, usize)>;
    fn objects(&self) -> usize;
}

pub(crate) fn path_of<T: Tree + ?Sized>(
    tree: &T,
    obj: &ObjectId,
) -> Option<Vec<(ObjectId, PathKey)>> {
    let mut chain = Vec::new();
    let mut cur = obj.clone();
    while !cur.is_root() {
        if chain.len() > tree.objects() {
            return None;
        }
        let step = match tree.parent(&cur)? {
            Parent::Map(p, key) => match tree.get(p, At::Key(key)) {
                Some(Entry::Object(id, _)) if id == cur => (p.clone(), PathKey::Key(key.clone())),
                _ => return None,
            },
            Parent::List(p) => (p.clone(), PathKey::Index(tree.list_index(p, &cur)?)),
            Parent::Content => {
                let (content, index) = tree.marker_index(&cur)?;
                (content, PathKey::Index(index))
            }
        };
        cur = step.0.clone();
        chain.push(step);
    }
    chain.reverse();
    Some(chain)
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PatchLog {
    on: bool,
    reset: bool,
    patches: Vec<Patch>,
}

impl PatchLog {
    pub(crate) fn begin(&mut self) {
        self.on = true;
    }

    pub(crate) fn take(&mut self) -> Vec<Patch> {
        self.on = false;
        self.reset = false;
        std::mem::take(&mut self.patches)
    }

    pub(crate) fn wants(&self) -> bool {
        self.on && !self.reset
    }

    #[cfg(feature = "yrs")]
    pub(crate) fn extend(&mut self, patches: impl IntoIterator<Item = Patch>) {
        if self.wants() {
            self.patches.extend(patches);
        }
    }

    pub(crate) fn push(&mut self, patch: Patch) {
        if self.wants() {
            self.patches.push(patch);
        }
    }

    #[cfg(feature = "yrs")]
    pub(crate) fn reset(&mut self) {
        if self.on {
            self.patches.clear();
            self.patches.push(Patch {
                obj: ObjectId::root(),
                path: Vec::new(),
                action: PatchAction::Reset,
            });
            self.reset = true;
        }
    }

    #[cfg(feature = "yrs")]
    pub(crate) fn emptied(&self) -> PatchLog {
        PatchLog {
            patches: Vec::new(),
            ..*self
        }
    }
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
