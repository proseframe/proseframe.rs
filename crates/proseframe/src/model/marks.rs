//! Formatting marks: the open [`Mark`] value and the mark API on
//! [`Document`].

use std::collections::{BTreeMap, BTreeSet};

use crate::store::{Expand, Scalar};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::range::Range;
use crate::model::schema::{AttrKind, AttrValue, Schema};

/// The attribute under which the value of a mark unknown to the schema is
/// kept.
pub const UNKNOWN_MARK_ATTR: &str = "value";

/// A mark by name with its attributes: the open form.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mark {
    /// The mark type's name (a [`crate::model::MarkSpec`] in the schema).
    pub name: String,
    /// Its attributes (at most one in this version, see `MarkSpec::attr`).
    pub attrs: BTreeMap<String, AttrValue>,
}

impl Mark {
    /// A mark with no attributes.
    pub fn flag(name: impl Into<String>) -> Mark {
        Mark {
            name: name.into(),
            attrs: BTreeMap::new(),
        }
    }

    /// A mark with one attribute.
    pub fn with_attr(
        name: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<AttrValue>,
    ) -> Mark {
        let mut mark = Mark::flag(name);
        mark.attrs.insert(key.into(), value.into());
        mark
    }

    /// An attribute's value.
    pub fn attr(&self, key: &str) -> Option<&AttrValue> {
        self.attrs.get(key)
    }

    /// A string attribute.
    pub fn str_attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).and_then(AttrValue::as_str)
    }

    pub(crate) fn encode(&self, schema: &Schema) -> Scalar {
        let key = match schema.mark(&self.name) {
            Some(spec) => spec.attr.as_ref().map(|a| a.key.as_str()),
            None => Some(UNKNOWN_MARK_ATTR),
        };
        let value = key.and_then(|k| {
            self.attrs.get(k).cloned().or_else(|| {
                schema
                    .mark(&self.name)
                    .and_then(|s| s.attr.as_ref())
                    .and_then(|a| a.default.clone())
            })
        });
        match value {
            Some(v) => v.to_scalar(),
            None => Scalar::Bool(true),
        }
    }

    pub(crate) fn decode(name: &str, value: &Scalar, schema: &Schema) -> Option<Mark> {
        if value.is_null() || name.contains(':') {
            return None;
        }
        let mut mark = Mark::flag(name);
        let spec = schema.mark(name);
        let key = match spec {
            Some(spec) => spec.attr.as_ref().map(|a| a.key.clone()),
            None => Some(UNKNOWN_MARK_ATTR.to_owned()),
        };
        let declared = spec.and_then(|s| s.attr.as_ref());
        let declared_bool = declared.is_some_and(|a| matches!(a.kind, AttrKind::Bool));
        if let Some(key) = key
            && (declared_bool || !matches!(value, Scalar::Bool(true)))
        {
            let attr = AttrValue::from_scalar(value)
                .unwrap_or_else(|| AttrValue::Str(scalar_string(value)));
            if declared.and_then(|a| a.default.as_ref()) != Some(&attr) {
                mark.attrs.insert(key, attr);
            }
        }
        Some(mark)
    }
}

fn scalar_string(value: &Scalar) -> String {
    match value {
        Scalar::Str(s) => s.clone(),
        Scalar::Bytes(b) => format!("\"{b:?}\""),
        Scalar::Int(i) => i.to_string(),
        Scalar::Uint(u) => u.to_string(),
        Scalar::F64(n) => format!("{n:.324}"),
        Scalar::Counter(c) => format!("Counter: {c}"),
        Scalar::Timestamp(t) => format!("Timestamp: {t}"),
        Scalar::Bool(b) => b.to_string(),
        Scalar::Null => "null".to_owned(),
    }
}

/// How a mark grows when text is typed at its boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expansion {
    /// Boundary typing stays outside the mark.
    None,
    /// Typing at the start joins the mark.
    Before,
    /// Typing at the end joins the mark (the default for formatting).
    After,
    /// Typing at either end joins the mark.
    Both,
}

impl From<Expansion> for Expand {
    fn from(e: Expansion) -> Expand {
        match e {
            Expansion::None => Expand::None,
            Expansion::Before => Expand::Before,
            Expansion::After => Expand::After,
            Expansion::Both => Expand::Both,
        }
    }
}

impl Document {
    pub_for_internals_item! {
        fn configure_expansion(&mut self, name: &str, expansion: Expansion) {
            self.expansion.insert(name.to_owned(), expansion);
        }
    }

    pub(crate) fn expand_for(&self, name: &str) -> Expand {
        self.expansion_for(name).into()
    }

    /// The expansion policy for a mark name: the document's override,
    /// else the schema's (an instance of a family the schema does not
    /// know never expands).
    pub fn expansion_for(&self, name: &str) -> Expansion {
        self.expansion
            .get(name)
            .copied()
            .unwrap_or_else(|| self.schema.expansion_for(name))
    }

    /// Check a mark against the document's schema.
    ///
    /// # Errors
    ///
    /// [`ModelError::Schema`] with the reason the schema refuses it.
    pub fn validate_mark(&self, mark: &Mark) -> Result<()> {
        self.schema.validate_mark(mark).map_err(ModelError::Schema)
    }

    pub_for_internals_item! {
        fn set_mark(&mut self, range: impl Into<Range>, mark: &Mark, on: bool) -> Result<()> {
            let range = range.into();
            self.check_mark_range(&range)?;
            self.validate_mark(mark)?;
            let value = on.then(|| mark.encode(&self.schema));
            let excluded: Vec<String> = if on {
                self.schema
                    .mark(&mark.name)
                    .map(|s| s.excludes.iter().cloned().collect())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let name = mark.name.clone();
            let parts = if on {
                self.markable(range, &name)
            } else {
                vec![range]
            };
            if parts.is_empty() {
                return Ok(());
            }
            self.record(|d| {
                for part in &parts {
                    for other in &excluded {
                        d.p_mark(*part, other, None)?;
                    }
                    d.p_mark(*part, &name, value.clone())?;
                }
                Ok(())
            })
        }
    }

    /// The formatting active at `pos` (the character at that position).
    pub fn marks_at(&self, pos: usize) -> BTreeSet<Mark> {
        self.cache.marks_at_pos(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::schema::{AttrSpec, MarkSpec, builtin};

    #[test]
    fn marks_round_trip_through_their_stored_value() {
        let schema = Schema::builtin();
        let marks = [
            Mark::flag(builtin::BOLD),
            Mark::flag(builtin::ITALIC),
            Mark::flag(builtin::UNDERLINE),
            Mark::flag(builtin::STRIKETHROUGH),
            Mark::flag(builtin::CODE),
            Mark::with_attr(builtin::LINK, "href", "https://a.test"),
            Mark::with_attr("highlight", UNKNOWN_MARK_ATTR, "yellow"),
        ];
        for mark in marks {
            let stored = mark.encode(&schema);
            let back = Mark::decode(&mark.name, &stored, &schema).unwrap();
            assert_eq!(back, mark, "{stored:?}");
        }
        assert_eq!(
            Mark::flag(builtin::BOLD).encode(&schema),
            Scalar::Bool(true)
        );
        assert_eq!(
            Mark::with_attr(builtin::LINK, "href", "x").encode(&schema),
            Scalar::Str("x".into())
        );
        let mut custom = Schema::builtin();
        custom
            .add_mark(MarkSpec::with_attr(
                "spoiler",
                AttrSpec::new("revealed", AttrKind::Bool),
            ))
            .unwrap();
        for value in [true, false] {
            let mark = Mark::with_attr("spoiler", "revealed", value);
            let stored = mark.encode(&custom);
            assert_eq!(stored, Scalar::Bool(value));
            let back = Mark::decode(&mark.name, &stored, &custom).unwrap();
            assert_eq!(back, mark, "{stored:?}");
            custom.validate_mark(&back).unwrap();
        }
        assert_eq!(
            Mark::decode(builtin::LINK, &Scalar::Bool(true), &schema),
            Some(Mark::flag(builtin::LINK))
        );

        assert_eq!(
            Mark::decode("code:abc", &Scalar::Str("c".into()), &schema),
            None
        );
    }
}
