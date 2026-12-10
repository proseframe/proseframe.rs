use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::store::{Expand, Kind, Scalar};
use yrs::any::Number;
use yrs::types::TypeRef;
use yrs::{Any, ClientID, ID, IdSet, Snapshot, StateVector};

pub(super) fn id_str(id: &ID) -> String {
    format!("{}@{}", id.clock, id.client.get())
}

pub(super) fn parse_id(s: &str) -> Option<ID> {
    let (clock, client) = s.split_once('@')?;
    let clock: u32 = clock.parse().ok()?;
    let client: u64 = client.parse().ok()?;
    if client == 0 || client >= (1 << 53) {
        return None;
    }
    Some(ID::new(ClientID::new(client), clock))
}

pub(super) fn kind(t: &TypeRef) -> Option<Kind> {
    match t {
        TypeRef::Map => Some(Kind::Map),
        TypeRef::Array => Some(Kind::List),
        TypeRef::Text => Some(Kind::Text),
        _ => None,
    }
}

const TAG: &str = "$t";
const VAL: &str = "v";

fn tagged(tag: &str, v: Any) -> Any {
    let mut m = HashMap::new();
    m.insert(TAG.to_owned(), Any::String(Arc::from(tag)));
    m.insert(VAL.to_owned(), v);
    Any::Map(Arc::new(m))
}

pub(super) fn scalar_to_any(s: &Scalar) -> Any {
    match s {
        Scalar::Str(t) => Any::String(Arc::from(t.as_str())),
        Scalar::Int(i) if (-0x7FFF_FFFF..=0x7FFF_FFFF).contains(i) => Any::Number(Number::Int(*i)),
        Scalar::Int(i) => tagged("int", Any::String(Arc::from(i.to_string()))),
        Scalar::Uint(u) => tagged("uint", Any::String(Arc::from(u.to_string()))),
        Scalar::F64(f) => Any::Number(Number::Float(*f)),
        Scalar::Bool(b) => Any::Bool(*b),
        Scalar::Bytes(b) => Any::Buffer(Arc::from(b.as_slice())),
        Scalar::Counter(c) => tagged("counter", Any::String(Arc::from(c.to_string()))),
        Scalar::Timestamp(t) => tagged("time", Any::String(Arc::from(t.to_string()))),
        Scalar::Null => Any::Null,
    }
}

pub(super) fn any_to_scalar(a: &Any) -> Scalar {
    match a {
        Any::Null | Any::Undefined => Scalar::Null,
        Any::Bool(b) => Scalar::Bool(*b),
        Any::Number(Number::Int(i)) => Scalar::Int(*i),
        Any::Number(Number::Float(f)) => Scalar::F64(*f),
        Any::String(s) => Scalar::Str(s.to_string()),
        Any::Buffer(b) => Scalar::Bytes(b.to_vec()),
        Any::Map(m) => {
            let tag = m.get(TAG).and_then(|t| match t {
                Any::String(s) => Some(s.to_string()),
                _ => None,
            });
            let v = m.get(VAL).and_then(|t| match t {
                Any::String(s) => Some(s.to_string()),
                _ => None,
            });
            match (tag.as_deref(), v) {
                (Some("int"), Some(v)) => v.parse().map(Scalar::Int).unwrap_or(Scalar::Null),
                (Some("uint"), Some(v)) => v.parse().map(Scalar::Uint).unwrap_or(Scalar::Null),
                (Some("counter"), Some(v)) => {
                    v.parse().map(Scalar::Counter).unwrap_or(Scalar::Null)
                }
                (Some("time"), Some(v)) => v.parse().map(Scalar::Timestamp).unwrap_or(Scalar::Null),
                _ => Scalar::Str(a.to_string()),
            }
        }
        Any::Array(_) => Scalar::Str(a.to_string()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MarkVal {
    /// `None` for a clearing.
    pub value: Option<Scalar>,
    pub expand: Expand,
}

pub(super) type Marks = BTreeMap<String, MarkVal>;

fn expand_code(e: Expand) -> &'static str {
    match e {
        Expand::None => "n",
        Expand::Before => "b",
        Expand::After => "a",
        Expand::Both => "B",
    }
}

pub(super) fn mark_to_any(m: &MarkVal) -> Any {
    let mut map = HashMap::new();
    map.insert(
        "e".to_owned(),
        Any::String(Arc::from(expand_code(m.expand))),
    );
    match &m.value {
        Some(v) => {
            map.insert("v".to_owned(), scalar_to_any(v));
        }
        None => {
            map.insert("c".to_owned(), Any::Bool(true));
        }
    }
    Any::Map(Arc::new(map))
}

pub(super) fn any_to_mark(a: &Any) -> MarkVal {
    if let Any::Map(m) = a
        && let Some(Any::String(e)) = m.get("e")
    {
        let expand = match e.as_ref() {
            "n" => Expand::None,
            "b" => Expand::Before,
            "B" => Expand::Both,
            _ => Expand::After,
        };
        let value = if m.contains_key("c") {
            None
        } else {
            Some(m.get("v").map(any_to_scalar).unwrap_or(Scalar::Null))
        };
        return MarkVal { value, expand };
    }
    MarkVal {
        value: Some(any_to_scalar(a)),
        expand: Expand::After,
    }
}

pub(super) fn visible(marks: &Marks) -> crate::store::MarkSet {
    marks
        .iter()
        .filter_map(|(k, m)| match &m.value {
            Some(v) if !v.is_null() => Some((k.clone(), v.clone())),
            _ => None,
        })
        .collect()
}

pub(super) fn everything(sv: StateVector) -> Snapshot {
    Snapshot::new(sv, IdSet::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        let id = ID::new(ClientID::new(12345), 7);
        assert_eq!(id_str(&id), "7@12345");
        assert_eq!(parse_id("7@12345"), Some(id));
        assert_eq!(parse_id("s"), None);
        assert_eq!(parse_id("999@nobody"), None);
    }

    #[test]
    fn scalars_round_trip() {
        for s in [
            Scalar::Str("s".into()),
            Scalar::Int(-7),
            Scalar::Int(1 << 40),
            Scalar::Uint(7),
            Scalar::F64(1.5),
            Scalar::Bool(false),
            Scalar::Bytes(vec![1, 2, 3]),
            Scalar::Counter(3),
            Scalar::Timestamp(1_700_000_000_000),
            Scalar::Null,
        ] {
            assert_eq!(any_to_scalar(&scalar_to_any(&s)), s);
        }
    }

    #[test]
    fn marks_round_trip() {
        for m in [
            MarkVal {
                value: Some(Scalar::Bool(true)),
                expand: Expand::After,
            },
            MarkVal {
                value: None,
                expand: Expand::None,
            },
            MarkVal {
                value: Some(Scalar::from("x")),
                expand: Expand::Both,
            },
        ] {
            assert_eq!(any_to_mark(&mark_to_any(&m)), m);
        }
    }
}
