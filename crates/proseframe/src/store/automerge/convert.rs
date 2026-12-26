use crate::store::{
    Cursor, ElementId, Entry, Expand, Kind, Map, MarkSet, ObjectId, PathKey, Result, Scalar, Side,
    StoreError, Value,
};
use automerge::{ActorId, ObjId as ExId, ObjType, Prop, ScalarValue, hydrate};

pub(crate) fn object_id(id: &ExId) -> ObjectId {
    with_id_str(id, |s: &str| ObjectId::from(s))
}

pub(crate) fn element_id(id: &ExId) -> ElementId {
    with_id_str(id, |s: &str| ElementId::from(s))
}

pub(crate) fn element_ids_from(mut first: ExId, n: usize) -> Vec<ElementId> {
    (0..n)
        .map(|_| {
            let id = element_id(&first);
            if let ExId::Id(ctr, ..) = &mut first {
                *ctr += 1;
            }
            id
        })
        .collect()
}

const HEX: &[u8; 16] = b"0123456789abcdef";

fn with_id_str<T>(id: &ExId, make: impl FnOnce(&str) -> T) -> T {
    let ExId::Id(ctr, actor, _) = id else {
        return make("_root");
    };
    let bytes = actor.to_bytes();
    let mut buf = [0u8; 128];
    let mut n = 0;
    let mut digits = [0u8; 20];
    let mut d = 0;
    let mut c = *ctr;
    loop {
        digits[d] = b'0' + (c % 10) as u8;
        d += 1;
        c /= 10;
        if c == 0 {
            break;
        }
    }
    if d + 1 + bytes.len() * 2 > buf.len() {
        return make(&id.to_string());
    }
    while d > 0 {
        d -= 1;
        buf[n] = digits[d];
        n += 1;
    }
    buf[n] = b'@';
    n += 1;
    for b in bytes {
        buf[n] = HEX[(b >> 4) as usize];
        buf[n + 1] = HEX[(b & 0xf) as usize];
        n += 2;
    }
    make(std::str::from_utf8(&buf[..n]).expect("digits, '@' and hex are ASCII"))
}

pub(crate) fn exid(s: &str) -> Option<ExId> {
    if s == "_root" {
        return Some(ExId::Root);
    }
    let (ctr, actor) = s.split_once('@')?;
    let ctr: u64 = ctr.parse().ok()?;
    let actor = ActorId::try_from(actor).ok()?;
    Some(ExId::Id(ctr, actor, 0))
}

pub(crate) fn path_key(prop: &Prop) -> PathKey {
    match prop {
        Prop::Map(key) => PathKey::Key(key.clone()),
        Prop::Seq(index) => PathKey::Index(*index),
    }
}

pub(crate) fn path(path: &[(ExId, Prop)]) -> Vec<(ObjectId, PathKey)> {
    path.iter()
        .map(|(obj, prop)| (object_id(obj), path_key(prop)))
        .collect()
}

pub(crate) fn am_cursor(id: &ElementId, side: Side) -> Result<(ExId, automerge::Cursor)> {
    let cursor = Cursor::At(id.clone(), side);
    let invalid = || StoreError::InvalidCursor(cursor.to_string());
    let Some(element @ ExId::Id(..)) = exid(id.as_str()) else {
        return Err(invalid());
    };
    let am = automerge::Cursor::try_from(cursor.to_string().as_str()).map_err(|_| invalid())?;
    Ok((element, am))
}

pub(crate) fn cursor(cursor: &automerge::Cursor) -> Result<Cursor> {
    let s = cursor.to_string();
    s.parse()
        .map_err(|_| StoreError::Invariant(format!("an Automerge cursor that does not parse: {s}")))
}

pub(crate) fn move_cursor(side: Side) -> automerge::MoveCursor {
    match side {
        Side::Before => automerge::MoveCursor::Before,
        Side::After => automerge::MoveCursor::After,
    }
}

pub(crate) fn expand(expand: Expand) -> automerge::marks::ExpandMark {
    use automerge::marks::ExpandMark;
    match expand {
        Expand::None => ExpandMark::None,
        Expand::Before => ExpandMark::Before,
        Expand::After => ExpandMark::After,
        Expand::Both => ExpandMark::Both,
    }
}

pub(crate) fn kind(t: ObjType) -> Kind {
    match t {
        ObjType::Map | ObjType::Table => Kind::Map,
        ObjType::List => Kind::List,
        ObjType::Text => Kind::Text,
    }
}

pub(crate) fn obj_type(k: Kind) -> ObjType {
    match k {
        Kind::Map => ObjType::Map,
        Kind::List => ObjType::List,
        Kind::Text => ObjType::Text,
    }
}

pub(crate) fn scalar(s: &ScalarValue) -> Scalar {
    match s {
        ScalarValue::Bytes(b) => Scalar::Bytes(b.clone()),
        ScalarValue::Str(s) => Scalar::Str(s.to_string()),
        ScalarValue::Int(i) => Scalar::Int(*i),
        ScalarValue::Uint(u) => Scalar::Uint(*u),
        ScalarValue::F64(f) => Scalar::F64(*f),
        ScalarValue::Counter(c) => Scalar::Counter(i64::from(c)),
        ScalarValue::Timestamp(t) => Scalar::Timestamp(*t),
        ScalarValue::Boolean(b) => Scalar::Bool(*b),
        ScalarValue::Unknown { bytes, .. } => Scalar::Bytes(bytes.clone()),
        ScalarValue::Null => Scalar::Null,
    }
}

pub(crate) fn scalar_value(s: &Scalar) -> ScalarValue {
    match s {
        Scalar::Str(s) => ScalarValue::Str(s.as_str().into()),
        Scalar::Int(i) => ScalarValue::Int(*i),
        Scalar::Uint(u) => ScalarValue::Uint(*u),
        Scalar::F64(f) => ScalarValue::F64(*f),
        Scalar::Bool(b) => ScalarValue::Boolean(*b),
        Scalar::Bytes(b) => ScalarValue::Bytes(b.clone()),
        Scalar::Counter(c) => ScalarValue::Counter((*c).into()),
        Scalar::Timestamp(t) => ScalarValue::Timestamp(*t),
        Scalar::Null => ScalarValue::Null,
    }
}

pub(crate) fn entry(value: &automerge::Value<'_>, id: &ExId) -> Entry {
    match value {
        automerge::Value::Object(t) => Entry::Object(object_id(id), kind(*t)),
        automerge::Value::Scalar(s) => Entry::Scalar(scalar(s)),
    }
}

pub(crate) fn mark_set(marks: Option<&automerge::marks::MarkSet>) -> MarkSet {
    let mut out = MarkSet::new();
    if let Some(marks) = marks {
        for (name, value) in marks.iter() {
            if !matches!(value, ScalarValue::Null) {
                out.insert(name.to_owned(), scalar(value));
            }
        }
    }
    out
}

pub(crate) fn value(v: &hydrate::Value) -> Result<Value> {
    Ok(match v {
        hydrate::Value::Scalar(s) => Value::Scalar(scalar(s)),
        hydrate::Value::Map(m) => Value::Map(map(m)?),
        hydrate::Value::List(l) => Value::List(
            l.iter()
                .map(|item| match &item.value {
                    hydrate::Value::Text(_) => Err(StoreError::Unsupported(
                        "a text object inside a list; field texts sit in maps",
                    )),
                    other => value(other),
                })
                .collect::<Result<_>>()?,
        ),
        hydrate::Value::Text(t) => Value::Text(String::from(t)),
    })
}

pub(crate) fn map(m: &hydrate::Map) -> Result<Map> {
    let mut out = Map::new();
    for (key, mv) in m.iter() {
        out.insert(key.clone(), value(&mv.value)?);
    }
    Ok(out)
}

pub(crate) fn map_without_texts(m: &hydrate::Map) -> Map {
    m.iter()
        .filter_map(|(key, mv)| Some((key.clone(), value_without_texts(&mv.value)?)))
        .collect()
}

fn value_without_texts(v: &hydrate::Value) -> Option<Value> {
    Some(match v {
        hydrate::Value::Scalar(s) => Value::Scalar(scalar(s)),
        hydrate::Value::Map(m) => Value::Map(map_without_texts(m)),
        hydrate::Value::List(l) => Value::List(
            l.iter()
                .filter_map(|item| value_without_texts(&item.value))
                .collect(),
        ),
        hydrate::Value::Text(_) => return None,
    })
}

pub(crate) fn hydrate_value(v: &Value) -> hydrate::Value {
    match v {
        Value::Scalar(s) => hydrate::Value::Scalar(scalar_value(s)),
        Value::Map(m) => hydrate::Value::Map(hydrate_map(m)),
        Value::List(items) => {
            hydrate::Value::List(items.iter().map(hydrate_value).collect::<Vec<_>>().into())
        }
        Value::Text(t) => hydrate::Value::text(automerge::TextEncoding::UnicodeCodePoint, t),
    }
}

pub(crate) fn text_in_list(v: &Value) -> bool {
    match v {
        Value::Scalar(_) | Value::Text(_) => false,
        Value::Map(m) => m.values().any(text_in_list),
        Value::List(items) => items
            .iter()
            .any(|item| matches!(item, Value::Text(_)) || text_in_list(item)),
    }
}

pub(crate) fn hydrate_map(m: &Map) -> hydrate::Map {
    m.iter()
        .map(|(k, v)| (k.clone(), hydrate_value(v)))
        .collect::<std::collections::HashMap<String, hydrate::Value>>()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_automerge_scalar_has_a_neutral_twin() {
        let all = [
            ScalarValue::Bytes(vec![9]),
            ScalarValue::Str("x".into()),
            ScalarValue::Int(-1),
            ScalarValue::Uint(1),
            ScalarValue::F64(0.25),
            ScalarValue::Counter(5.into()),
            ScalarValue::Timestamp(12),
            ScalarValue::Boolean(true),
            ScalarValue::Null,
        ];
        for s in all {
            assert_eq!(scalar_value(&scalar(&s)), s);
        }
        let unknown = ScalarValue::Unknown {
            type_code: 42,
            bytes: vec![1, 2],
        };
        assert_eq!(scalar(&unknown), Scalar::Bytes(vec![1, 2]));
    }

    #[test]
    fn a_value_tree_round_trips_through_hydrate() {
        let mut inner = Map::new();
        inner.insert("deep".into(), Value::from(true));
        let mut m = Map::new();
        m.insert("a".into(), Value::from(1i64));
        m.insert("inner".into(), Value::Map(inner));
        m.insert(
            "list".into(),
            Value::List(vec![Value::from("x"), Value::empty_map()]),
        );
        let v = Value::Map(m);
        assert_eq!(value(&hydrate_value(&v)).unwrap(), v);
    }

    #[test]
    fn ids_are_written_exactly_as_automerge_displays_them() {
        for (ctr, actor) in [
            (0u64, ActorId::random()),
            (17, ActorId::random()),
            (u64::MAX, ActorId::from(vec![0u8, 15, 255])),
            (1, ActorId::from(vec![0xab; 60])),
            (1, ActorId::from(Vec::<u8>::new())),
        ] {
            let id = ExId::Id(ctr, actor, 0);
            assert_eq!(object_id(&id).as_str(), id.to_string());
            assert_eq!(element_id(&id).as_str(), id.to_string());
        }
        assert_eq!(object_id(&ExId::Root).as_str(), "_root");
    }

    #[test]
    fn ids_parse_back_from_their_display_form() {
        let actor = ActorId::random();
        let id = ExId::Id(17, actor.clone(), 3);
        let back = exid(&id.to_string()).unwrap();
        assert_eq!(back, id, "equality ignores the actor index hint");
        assert_eq!(exid("_root"), Some(ExId::Root));
        assert_eq!(object_id(&ExId::Root), ObjectId::root());
        assert_eq!(exid("999@nobody"), None, "an actor that is not hex");
        assert_eq!(exid("x@00"), None);
        assert_eq!(exid("7"), None);
    }
}
