use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::store::ids::ObjectId;

/// One leaf value.
///
/// `F64` compares and hashes by its bit pattern, so a `Scalar` is `Eq`
/// and can key a map; `NaN` therefore equals itself here.
#[derive(Clone, Debug)]
pub enum Scalar {
    /// A string.
    Str(String),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer.
    Uint(u64),
    /// A float.
    F64(f64),
    /// A boolean.
    Bool(bool),
    /// Bytes.
    Bytes(Vec<u8>),
    /// A store's counter (Automerge's), read as its current value. The
    /// socket has no increment: to it this is a number that remembers it
    /// was a counter.
    Counter(i64),
    /// Milliseconds since the Unix epoch, as Automerge stores it.
    Timestamp(i64),
    /// Absence. A cleared mark is a `Null`-valued one in a patch.
    Null,
}

impl Scalar {
    /// The string, if this is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Scalar::Str(s) => Some(s),
            _ => None,
        }
    }

    /// True for [`Scalar::Null`].
    pub fn is_null(&self) -> bool {
        matches!(self, Scalar::Null)
    }
}

impl PartialEq for Scalar {
    fn eq(&self, other: &Scalar) -> bool {
        match (self, other) {
            (Scalar::Str(a), Scalar::Str(b)) => a == b,
            (Scalar::Int(a), Scalar::Int(b)) => a == b,
            (Scalar::Uint(a), Scalar::Uint(b)) => a == b,
            (Scalar::F64(a), Scalar::F64(b)) => a.to_bits() == b.to_bits(),
            (Scalar::Bool(a), Scalar::Bool(b)) => a == b,
            (Scalar::Bytes(a), Scalar::Bytes(b)) => a == b,
            (Scalar::Counter(a), Scalar::Counter(b)) => a == b,
            (Scalar::Timestamp(a), Scalar::Timestamp(b)) => a == b,
            (Scalar::Null, Scalar::Null) => true,
            _ => false,
        }
    }
}

impl Eq for Scalar {}

impl Hash for Scalar {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Scalar::Str(s) => s.hash(state),
            Scalar::Int(i) | Scalar::Counter(i) | Scalar::Timestamp(i) => i.hash(state),
            Scalar::Uint(u) => u.hash(state),
            Scalar::F64(f) => f.to_bits().hash(state),
            Scalar::Bool(b) => b.hash(state),
            Scalar::Bytes(b) => b.hash(state),
            Scalar::Null => {}
        }
    }
}

impl From<&str> for Scalar {
    fn from(s: &str) -> Scalar {
        Scalar::Str(s.to_owned())
    }
}

impl From<String> for Scalar {
    fn from(s: String) -> Scalar {
        Scalar::Str(s)
    }
}

impl From<&String> for Scalar {
    fn from(s: &String) -> Scalar {
        Scalar::Str(s.clone())
    }
}

impl From<i64> for Scalar {
    fn from(i: i64) -> Scalar {
        Scalar::Int(i)
    }
}

impl From<u64> for Scalar {
    fn from(u: u64) -> Scalar {
        Scalar::Uint(u)
    }
}

impl From<f64> for Scalar {
    fn from(f: f64) -> Scalar {
        Scalar::F64(f)
    }
}

impl From<bool> for Scalar {
    fn from(b: bool) -> Scalar {
        Scalar::Bool(b)
    }
}

/// A map read whole, ordered by key.
pub type Map = BTreeMap<String, Value>;

/// A value tree: what a whole object reads back as and what a
/// whole-object write takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A leaf.
    Scalar(Scalar),
    /// A map, read whole.
    Map(Map),
    /// A list, read whole.
    List(Vec<Value>),
    /// A **field text** read whole: a text object of its own under a map
    /// other than the root, which merges character by character
    /// ([`Store::text_object_create`](crate::store::Store::text_object_create)).
    /// A write of one ([`Store::put_tree`](crate::store::Store::put_tree))
    /// makes a fresh field text holding the string. The document's
    /// sequence is never read as one.
    Text(String),
}

impl Value {
    /// The scalar, if this is one.
    pub fn as_scalar(&self) -> Option<&Scalar> {
        match self {
            Value::Scalar(s) => Some(s),
            _ => None,
        }
    }

    /// The map, if this is one.
    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    /// The list, if this is one.
    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(l) => Some(l),
            _ => None,
        }
    }

    /// The field text's string, if this is one.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// An empty map.
    pub fn empty_map() -> Value {
        Value::Map(Map::new())
    }

    /// An empty list.
    pub fn empty_list() -> Value {
        Value::List(Vec::new())
    }
}

impl<T: Into<Scalar>> From<T> for Value {
    fn from(s: T) -> Value {
        Value::Scalar(s.into())
    }
}

impl From<Map> for Value {
    fn from(m: Map) -> Value {
        Value::Map(m)
    }
}

impl From<Vec<Value>> for Value {
    fn from(l: Vec<Value>) -> Value {
        Value::List(l)
    }
}

/// The marks on one element or run: mark name to value, ordered by name.
/// A cleared mark is absent (a store may hand a `Null` value through in
/// a patch; readers treat that as absent too).
pub type MarkSet = BTreeMap<String, Scalar>;

/// How a mark grows when text is inserted at its boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Expand {
    /// Text inserted at either boundary stays outside.
    None,
    /// Text inserted at the start joins the mark.
    Before,
    /// Text inserted at the end joins the mark.
    After,
    /// Text inserted at either boundary joins the mark.
    Both,
}

/// The kind of an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// Keys to values.
    Map,
    /// An ordered list of values.
    List,
    /// A text object: the sequence of characters and block markers (a
    /// document has one, at a key of the root), or a **field text**, a
    /// text of characters alone under any other map
    /// ([`Store::text_object_create`](crate::store::Store::text_object_create)).
    /// Where it sits tells the two apart.
    Text,
}

/// One element of the sequence, without its identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Element {
    /// One code point.
    Char(char),
    /// A block marker: the map object that holds the block's attributes.
    Block(ObjectId),
}

/// What a map key or a list index holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A leaf value.
    Scalar(Scalar),
    /// An object, with its kind so the caller need not ask again.
    Object(ObjectId, Kind),
}

impl Entry {
    /// The object id, if this is an object.
    pub fn object(&self) -> Option<&ObjectId> {
        match self {
            Entry::Object(id, _) => Some(id),
            Entry::Scalar(_) => None,
        }
    }

    /// The object id, if this is an object of `kind`.
    pub fn object_of(&self, kind: Kind) -> Option<&ObjectId> {
        match self {
            Entry::Object(id, k) if *k == kind => Some(id),
            _ => None,
        }
    }

    /// The scalar, if this is one.
    pub fn scalar(&self) -> Option<&Scalar> {
        match self {
            Entry::Scalar(s) => Some(s),
            Entry::Object(..) => None,
        }
    }
}

/// One step down a path from the root: the key or index taken.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PathKey {
    /// A map's key.
    Key(String),
    /// A list's or the sequence's index.
    Index(usize),
}

impl PathKey {
    /// The step as the object calls take it.
    pub fn at(&self) -> At<'_> {
        match self {
            PathKey::Key(key) => At::Key(key),
            PathKey::Index(index) => At::Index(*index),
        }
    }
}

/// Where in an object a read or a delete goes: a map's key or a list's
/// index ([`Store::get`](crate::store::Store::get),
/// [`Store::get_all`](crate::store::Store::get_all),
/// [`Store::delete_key`](crate::store::Store::delete_key)). A key on a
/// list, or an index on a map, finds nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum At<'a> {
    /// A map's key.
    Key(&'a str),
    /// A list's index.
    Index(usize),
}

impl<'a> From<&'a str> for At<'a> {
    fn from(key: &'a str) -> At<'a> {
        At::Key(key)
    }
}

impl<'a> From<&'a String> for At<'a> {
    fn from(key: &'a String) -> At<'a> {
        At::Key(key)
    }
}

impl From<usize> for At<'_> {
    fn from(index: usize) -> Self {
        At::Index(index)
    }
}

/// One piece of the whole-document read [`Store::spans`](crate::store::Store::spans)
/// answers: a block marker with its map and marks, or a run of text
/// whose every element carries the same marks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// A block marker (one position): its object, its map read whole,
    /// and the marks on the marker itself. A marker is an element like
    /// any character: a mark over a range that holds it covers it, a
    /// mark can cover a marker alone, and its marks take part in
    /// expansion (see [`Store::mark`](crate::store::Store::mark)) as a
    /// character's do. Cleared marks are absent, as on text.
    Block {
        /// The marker's object.
        id: ObjectId,
        /// Its map, read whole.
        map: Map,
        /// The marks on the marker.
        marks: MarkSet,
    },
    /// A run of characters with the marks they all share. Never empty;
    /// two consecutive runs never have equal marks.
    Text {
        /// The characters.
        text: String,
        /// The marks they all share.
        marks: MarkSet,
    },
}

impl Segment {
    /// Positions covered: one for a marker, the code point count for text.
    pub fn len(&self) -> usize {
        match self {
            Segment::Block { .. } => 1,
            Segment::Text { text, .. } => text.chars().count(),
        }
    }

    /// Never true: a span covers at least one position.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(any(test, feature = "testing", feature = "yrs"))]
pub(crate) type ListItem = (Entry, crate::store::ids::ElementId);
