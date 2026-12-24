//! The one **instance** concept: an instanced mark family, one mark per
//! instance, and the instance's metadata outside the text.

use std::collections::BTreeMap;
use std::fmt;

use crate::model::objects::ObjectValue;
use crate::model::schema::AttrValue;

/// What one instance of an instanced mark family covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InstanceKind {
    /// A span of text: a comment, a highlight, a suggestion. The
    /// text is the document's; the instance only covers it.
    Range,
    /// Exactly one [`crate::model::atoms::SENTINEL`] character, which *is* the
    /// instance: an inline atom.
    Atomic,
    /// Exactly one [`crate::model::atoms::SENTINEL`] character that is one
    /// of the two **boundary tokens** of an inline container
    /// ([`crate::model::inline`]): its open or its close.
    Token(TokenRole),
}

impl InstanceKind {
    /// True for [`InstanceKind::Atomic`].
    pub fn is_atomic(self) -> bool {
        self == InstanceKind::Atomic
    }

    /// True for [`InstanceKind::Range`].
    pub fn is_range(self) -> bool {
        self == InstanceKind::Range
    }

    /// The role, for [`InstanceKind::Token`].
    pub fn token(self) -> Option<TokenRole> {
        match self {
            InstanceKind::Token(role) => Some(role),
            InstanceKind::Range | InstanceKind::Atomic => None,
        }
    }

    pub(crate) fn is_claimed(self) -> bool {
        !self.is_range()
    }

    pub(crate) fn stored_value(self) -> crate::store::Scalar {
        match self {
            InstanceKind::Range | InstanceKind::Atomic => crate::store::Scalar::Bool(true),
            InstanceKind::Token(role) => crate::store::Scalar::from(role.as_str()),
        }
    }
}

/// Which boundary of an inline container a token is
/// ([`crate::model::inline`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TokenRole {
    /// The token before the content, stored as `"open"`.
    Open,
    /// The token after the content, stored as `"close"`.
    Close,
}

impl TokenRole {
    /// The mark value that says this role.
    pub fn as_str(self) -> &'static str {
        match self {
            TokenRole::Open => "open",
            TokenRole::Close => "close",
        }
    }

    pub(crate) fn from_value(value: &crate::store::Scalar) -> Option<TokenRole> {
        match value {
            crate::store::Scalar::Str(s) if s == "open" => Some(TokenRole::Open),
            crate::store::Scalar::Str(s) if s == "close" => Some(TokenRole::Close),
            _ => None,
        }
    }
}

/// Identity of one instance: its **family** (the schema's instanced mark
/// name, which is also the instance's kind) and a unique instance id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InstanceId {
    family: String,
    id: String,
}

impl InstanceId {
    /// A fresh instance of `family`, with a random (v4) instance id.
    pub fn new(family: impl Into<String>) -> InstanceId {
        InstanceId {
            family: family.into(),
            id: uuid::Uuid::new_v4().to_string(),
        }
    }

    /// An id with both parts given (for ids received from elsewhere).
    pub fn from_parts(family: impl Into<String>, id: impl Into<String>) -> InstanceId {
        InstanceId {
            family: family.into(),
            id: id.into(),
        }
    }

    /// Parse a stored `<family>:<id>` name: the inverse of
    /// [`Self::stored_name`], for a caller holding a mark name or an
    /// object name from outside the model (a plugin reading
    /// [`crate::model::Change::objects`], an importer).
    pub fn parse(stored: &str) -> Option<InstanceId> {
        let (family, id) = stored.split_once(':')?;
        (!family.is_empty() && !id.is_empty()).then(|| InstanceId::from_parts(family, id))
    }

    /// The family: the schema's instanced mark name, which is the
    /// instance's kind.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The instance id, without the family.
    pub fn instance(&self) -> &str {
        &self.id
    }

    /// The stored name, `<family>:<id>`: the Automerge mark's name and
    /// the side object's name.
    pub fn stored_name(&self) -> String {
        format!("{}:{}", self.family, self.id)
    }
}

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.family, self.id)
    }
}

/// An instance's metadata: a map of [`ObjectValue`]s, which is exactly
/// what its side object holds (scalars, nested maps and lists of
/// scalars).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Payload(BTreeMap<String, ObjectValue>);

impl Payload {
    /// Empty metadata.
    pub fn new() -> Payload {
        Payload::default()
    }

    /// This map with one more entry (builder style).
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<ObjectValue>) -> Payload {
        self.0.insert(key.into(), value.into());
        self
    }

    /// Set one entry.
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<ObjectValue>) {
        self.0.insert(key.into(), value.into());
    }

    /// Remove one entry, answering what was there.
    pub fn remove(&mut self, key: &str) -> Option<ObjectValue> {
        self.0.remove(key)
    }

    /// The value under a key.
    pub fn get(&self, key: &str) -> Option<&ObjectValue> {
        self.0.get(key)
    }

    /// A string value.
    pub fn str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(ObjectValue::as_str)
    }

    /// An integer value.
    pub fn int(&self, key: &str) -> Option<i64> {
        self.0.get(key).and_then(ObjectValue::as_int)
    }

    /// A boolean value.
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.0.get(key).and_then(ObjectValue::as_bool)
    }

    /// A list value.
    pub fn list(&self, key: &str) -> Option<&[AttrValue]> {
        self.0.get(key).and_then(ObjectValue::as_list)
    }

    /// A nested map value.
    pub fn map(&self, key: &str) -> Option<&BTreeMap<String, ObjectValue>> {
        self.0.get(key).and_then(ObjectValue::as_map)
    }

    /// The fallback text (`crate::model::atoms::TEXT_KEY`), if there is one.
    pub fn text(&self) -> Option<&str> {
        self.str(crate::model::atoms::TEXT_KEY)
    }

    /// Every entry, by key.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ObjectValue)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// The scalar entries, by key: what a serializer with nowhere to put
    /// nesting (HTML `data-attr-*`) can carry.
    pub fn scalars(&self) -> impl Iterator<Item = (&str, &AttrValue)> {
        self.0
            .iter()
            .filter_map(|(k, v)| v.as_scalar().map(|s| (k.as_str(), s)))
    }

    /// True when there is nothing in it.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many entries there are.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The metadata as the map it is.
    pub fn as_map(&self) -> &BTreeMap<String, ObjectValue> {
        &self.0
    }

    pub(crate) fn to_object_value(&self) -> ObjectValue {
        ObjectValue::Map(self.0.clone())
    }
}

impl From<BTreeMap<String, ObjectValue>> for Payload {
    fn from(map: BTreeMap<String, ObjectValue>) -> Payload {
        Payload(map)
    }
}

impl FromIterator<(String, ObjectValue)> for Payload {
    fn from_iter<I: IntoIterator<Item = (String, ObjectValue)>>(iter: I) -> Payload {
        Payload(iter.into_iter().collect())
    }
}

pub(crate) fn sort_by_place<T>(
    items: &mut [T],
    place: impl Fn(&T) -> (Option<crate::model::range::Range>, &InstanceId),
) {
    items.sort_by(|a, b| {
        let ((ra, a), (rb, b)) = (place(a), place(b));
        (ra.is_none(), ra.map(|r| r.start), a).cmp(&(rb.is_none(), rb.map(|r| r.start), b))
    });
}
