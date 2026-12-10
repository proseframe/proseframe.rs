//! Fields: strings that belong to a node but are not part of the flow,
//! which merge character by character and undo with the document.
//!
//! A caption, a callout's title, a card's label: the user edits it in
//! place, but the document owns it. Undo is the document's (typing in
//! the field groups like typing anywhere), collaboration is the
//! document's (two people typing in it at once both keep their
//! characters), and a copy or a move of the node carries it.
//!
//! A field is a **text object of its own** in a side object
//! ([`crate::model::objects`]), not a string scalar, which would keep one
//! person's whole value, and not a list of characters, which nothing else
//! would read as text. A text under the root is the document's sequence;
//! a text under any other map is a field
//! ([`crate::store::Store::text_object_create`]). Two kinds of field:
//!
//! - an instanced container's **text attribute**
//!   ([`crate::model::AttrKind::Text`]), made with the container's side
//!   object and named `AttrRef::container(&id, key)`;
//! - a text a host keeps in a **named side object** of its own, made with
//!   [`crate::document::ObjectWriter::put_text`] and named `AttrRef::object(name, key)`:
//!   a document's title, say.
//!
//! A field is read whole ([`Contents::text_attr`](crate::model::Contents::text_attr)) and edited by
//! [`Splice`]s in its own character positions
//! ([`crate::document::Edit::edit_text_attr`]): one change and one undo entry, which
//! the undo history groups by its own rule (`crate::model::undo`,
//! "Grouping"): consecutive splices that touch, on the same field, inside
//! the delay, join; a field's splice never joins an edit of the body or of
//! another field, nor a body edit a field's.
//!
//! A field's text object is made in the same change as the map holding
//! it, never on its first edit: two replicas that each made it at one key
//! could keep only one of the two (a Yjs map keeps one value per key).
//! An edit of a field that is not there is refused
//! ([`ModelError::UnknownField`]).

use std::fmt;

use crate::store::{At, Cursor, Entry, Kind, ObjectId, StoreError};

use crate::model::containers::ContainerId;
use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::range::Range;
use crate::model::schema::{AttrKind, AttrSpec, SchemaError};
use crate::model::undo::{Step, Touched};

/// Which field: a key of a side object that holds a field text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AttrRef {
    object: String,
    key: String,
}

impl AttrRef {
    /// The text attribute `key` of a container instance: the key of the
    /// instance's side object, checked against the container's spec
    /// ([`crate::model::AttrSpec::single_line`],
    /// [`crate::model::AttrSpec::max_len`]) on every edit.
    pub fn container(container: &ContainerId, key: impl Into<String>) -> AttrRef {
        AttrRef {
            object: container.entry(),
            key: key.into(),
        }
    }

    /// The field at `key` of the side object named `name`
    /// ([`ObjectWriter::put_text`](crate::document::ObjectWriter::put_text)), which no spec checks.
    pub fn object(name: impl Into<String>, key: impl Into<String>) -> AttrRef {
        AttrRef {
            object: name.into(),
            key: key.into(),
        }
    }

    /// The side object's name.
    pub fn object_name(&self) -> &str {
        &self.object
    }

    /// The key in it.
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Display for AttrRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.object, self.key)
    }
}

/// One edit of a field, in the field's own character positions (code
/// points): `delete` characters at `at` replaced with `insert`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Splice {
    /// Where the edit starts.
    pub at: usize,
    /// How many characters it removes there.
    pub delete: usize,
    /// What it puts in their place.
    pub insert: String,
}

impl Splice {
    /// Put `text` in at `at`.
    pub fn insert(at: usize, text: impl Into<String>) -> Splice {
        Splice {
            at,
            delete: 0,
            insert: text.into(),
        }
    }

    /// Remove `len` characters at `at`.
    pub fn delete(at: usize, len: usize) -> Splice {
        Splice {
            at,
            delete: len,
            insert: String::new(),
        }
    }

    /// Replace `delete` characters at `at` with `text`.
    pub fn replace(at: usize, delete: usize, text: impl Into<String>) -> Splice {
        Splice {
            at,
            delete,
            insert: text.into(),
        }
    }

    /// The smallest splice that turns `old` into `new`: what the two
    /// share at the start and at the end is kept, and the rest replaced.
    /// `None` when they are equal.
    pub fn between(old: &str, new: &str) -> Option<Splice> {
        if old == new {
            return None;
        }
        let a: Vec<char> = old.chars().collect();
        let b: Vec<char> = new.chars().collect();
        let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
        let room = a.len().min(b.len()) - prefix;
        let suffix = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take(room)
            .take_while(|(x, y)| x == y)
            .count();
        Some(Splice {
            at: prefix,
            delete: a.len() - prefix - suffix,
            insert: b[prefix..b.len() - suffix].iter().collect(),
        })
    }

    /// True when it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.delete == 0 && self.insert.is_empty()
    }

    /// The characters it inserts.
    pub fn insert_len(&self) -> usize {
        self.insert.chars().count()
    }

    /// `text` with this splice applied; `None` when the splice reaches
    /// past its end.
    pub fn apply(&self, text: &str) -> Option<String> {
        let chars: Vec<char> = text.chars().collect();
        let end = self.at.checked_add(self.delete)?;
        if end > chars.len() {
            return None;
        }
        let mut out: String = chars[..self.at].iter().collect();
        out.push_str(&self.insert);
        out.extend(&chars[end..]);
        Some(out)
    }
}

impl Document {
    /// The field's text; empty when it is not there.
    pub fn text_attr(&self, attr: &AttrRef) -> String {
        self.field_text(attr)
            .and_then(|text| self.store.text_object_read(&text).ok())
            .unwrap_or_default()
    }

    /// True when the field is there: its side object holds a field text
    /// at its key.
    pub fn has_text_attr(&self, attr: &AttrRef) -> bool {
        self.field_text(attr).is_some()
    }

    pub_for_internals_item! {
        /// Edit the field by `splices`, applied in order, each in the
        /// positions the one before left: one change and one undo entry,
        /// grouped by the field's own rule (module docs). A field of a
        /// container is checked against the attribute's spec as it ends up
        /// (one line, a length) before anything is written.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownField`] when the field is not there,
        /// [`ModelError::InvalidRange`] for a splice past its end,
        /// [`ModelError::Schema`] for a result the spec refuses, and the
        /// store's error.
        fn edit_text_attr(&mut self, attr: &AttrRef, splices: &[Splice]) -> Result<()> {
            let text = self
                .field_text(attr)
                .ok_or_else(|| ModelError::UnknownField(attr.to_string()))?;
            let mut value = self.store.text_object_read(&text)?;
            for splice in splices {
                value = splice
                    .apply(&value)
                    .ok_or(ModelError::InvalidRange(Range::new(
                        splice.at,
                        splice.at.saturating_add(splice.delete),
                    )))?;
            }
            if let Some(spec) = self.text_attr_spec(attr) {
                spec.check_text(&value).map_err(|reason| {
                    ModelError::Schema(SchemaError::InvalidAttr {
                        owner: attr.object.clone(),
                        key: attr.key.clone(),
                        reason,
                    })
                })?;
            }
            if splices.iter().all(Splice::is_empty) {
                return Ok(());
            }
            self.record(|d| {
                for splice in splices {
                    d.p_text_splice(&text, splice.at, splice.delete, &splice.insert)?;
                }
                Ok(())
            })
        }
    }

    pub_for_internals_item! {
        /// Put a new field text holding `initial` at a path of a side object
        /// ([`crate::model::objects`]), replacing whatever was there: what a
        /// host's own field (a document's title) is made with, read and edited
        /// as `AttrRef::object(path[0], key)` for a key straight under the
        /// object. One change and one undo entry.
        ///
        /// Make a field once, with the map that holds it where you can
        /// ([`ObjectWriter::set`](crate::document::ObjectWriter::set) with an
        /// [`crate::model::ObjectValue::Text`] inside a map): two replicas that each make one at
        /// one key may keep only one of them.
        ///
        /// # Errors
        ///
        /// [`ModelError::Invariant`] when the path does not lead to a map,
        /// [`ModelError::Unsupported`] on a store without field texts, and the
        /// store's error.
        fn object_put_text(&mut self, path: &[&str], initial: &str) -> Result<()> {
            let (owner, key) = self.writable_path(path)?;
            let object = path[0].to_owned();
            self.record(|d| {
                d.p_put_object(&owner, &key, &crate::store::Value::Text(initial.to_owned()))?;
                d.pending_object(&object);
                Ok(())
            })
        }
    }

    pub(crate) fn field_text(&self, attr: &AttrRef) -> Option<ObjectId> {
        self.object_maps(&attr.object).into_iter().find_map(|map| {
            match self.store.get(&map, At::Key(&attr.key)) {
                Some(Entry::Object(id, Kind::Text)) => Some(id),
                _ => None,
            }
        })
    }

    fn text_attr_spec(&self, attr: &AttrRef) -> Option<&AttrSpec> {
        let (name, _) = self.schema.container_instance(&attr.object)?;
        self.schema
            .block(name)?
            .attr_spec(&attr.key)
            .filter(|spec| spec.kind == AttrKind::Text)
    }

    pub(crate) fn p_text_splice(
        &mut self,
        text: &ObjectId,
        at: usize,
        delete: usize,
        insert: &str,
    ) -> Result<()> {
        if delete == 0 && insert.is_empty() {
            return Ok(());
        }
        let field = self.undo.field_tag(text);
        if delete > 0 {
            let ids = self.store.text_object_ids(text, at..at + delete);
            let before = at.checked_sub(1).and_then(|prev| {
                self.store
                    .text_object_ids(text, prev..at)
                    .into_iter()
                    .next()
            });
            let deleted: String = self
                .store
                .text_object_read(text)?
                .chars()
                .skip(at)
                .take(delete)
                .collect();
            self.store.text_object_splice(text, at, delete, "")?;
            self.note_store_write();
            let after = self
                .store
                .text_object_ids(text, at..at + 1)
                .into_iter()
                .next();
            self.journal.push(Step::TextDelete {
                text: text.clone(),
                before,
                after,
                deleted,
                ids,
            });
        }
        let n = insert.chars().count();
        if n > 0 {
            let ids = self.store.text_object_splice(text, at, 0, insert)?;
            self.note_store_write();
            self.journal.push(Step::TextInsert {
                text: text.clone(),
                ids,
            });
        }
        self.step_maps.push(Some(Touched {
            old: (at, at + delete),
            new: (at, at + n),
            replace: true,
            outside: false,
            field,
        }));
        self.note_field_change(text);
        Ok(())
    }

    pub(crate) fn field_position(
        &self,
        text: &ObjectId,
        id: &crate::store::ElementId,
    ) -> Result<Option<usize>> {
        let id = self.aliased(id);
        match self.store.text_object_position(text, &Cursor::after(&id)) {
            Ok(at) => Ok(Some(at)),
            Err(StoreError::InvalidCursor(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub(crate) fn note_field_change(&mut self, text: &ObjectId) {
        let Some(path) = self.store.path_of(text) else {
            return;
        };
        let roots = self.object_roots();
        if let Some(name) =
            path.iter()
                .find(|(obj, _)| roots.contains(obj))
                .and_then(|(_, prop)| match prop {
                    crate::store::PathKey::Key(key) => Some(key.clone()),
                    crate::store::PathKey::Index(_) => None,
                })
        {
            self.pending_object(&name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_smallest_splice_keeps_what_the_two_share() {
        assert_eq!(Splice::between("same", "same"), None);
        assert_eq!(
            Splice::between("hello", "help"),
            Some(Splice::replace(3, 2, "p"))
        );
        assert_eq!(
            Splice::between("caption", "a caption"),
            Some(Splice::insert(0, "a "))
        );
        assert_eq!(
            Splice::between("aaa", "aa"),
            Some(Splice::delete(2, 1)),
            "the prefix is taken first"
        );
        assert_eq!(
            Splice::between("🌍x", "🌍yx"),
            Some(Splice::insert(1, "y")),
            "in code points"
        );
        for (old, new) in [("", "abc"), ("abc", ""), ("abcabc", "abc"), ("x🌍y", "y")] {
            let splice = Splice::between(old, new).unwrap();
            assert_eq!(splice.apply(old).as_deref(), Some(new));
        }
        assert_eq!(Splice::delete(2, 5).apply("abc"), None);
    }
}
