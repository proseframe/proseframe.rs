//! Inline atoms: indivisible one-character objects in the text (a
//! citation, a mention, an inline image, a footnote reference).
//!
//! ```
//! # #[cfg(feature = "automerge")] {
//! # use proseframe::model::{Payload, Document, MarkSpec, Schema, builtin, BlockSpec};
//! let mut schema = Schema::builtin();
//! schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
//! let mut doc = Document::with_schema(schema);
//! doc.insert(1, "Ask  about it.").unwrap();
//! let id = doc
//!     .insert_atom(5, "mention", &Payload::new().with("text", "@kim").with("user", "u17"))
//!     .unwrap();
//!
//! assert_eq!(doc.atom(&id).unwrap().position(), Some(5));
//! assert_eq!(doc.atom_meta(&id).unwrap().str("user"), Some("u17"));
//! assert_eq!(doc.atoms_at(5), vec![id.clone()]);
//! // The sentinel is one character: deleting it leaves the atom dangling.
//! // (A new undo entry: right after the insertion, the deletion would
//! // join it, as any change that touches the last one does.)
//! doc.close_history();
//! doc.delete(5..6).unwrap();
//! assert!(doc.atom(&id).unwrap().is_dangling());
//! doc.undo().unwrap();
//! assert_eq!(doc.atom(&id).unwrap().position(), Some(5));
//! # }
//! ```

use std::collections::{BTreeMap, BTreeSet};

use crate::store::Scalar;

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::instances::{InstanceId, Payload, sort_by_place};
use crate::model::objects::ObjectValue;
use crate::model::range::Range;

/// The character an inline atom occupies: U+FFFC OBJECT REPLACEMENT
/// CHARACTER, the same one [`Contents::text`](crate::model::Contents::text) renders block markers as
/// (a marker is not *in* a block's text, so the two never meet inside one
/// block; see the note on [`Contents::text`](crate::model::Contents::text)).
pub const SENTINEL: char = '\u{fffc}';

pub_for_internals_item! {
    pub const SENTINEL_STR: &str = "\u{fffc}";
}

pub(crate) const TEXT_KEY: &str = "text";

pub(crate) fn fallback_text(meta: &Payload, family: &str) -> String {
    meta.text()
        .map(str::to_owned)
        .unwrap_or_else(|| family.to_owned())
}

/// One inline atom: its identity, its metadata and where its sentinel
/// currently is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Atom {
    /// The atom's id.
    pub id: InstanceId,
    /// Its metadata (empty when the object is gone but the sentinel is
    /// not — only a merge can produce that).
    pub meta: Payload,
    /// The one position the sentinel covers, or `None` when the sentinel
    /// is gone (*dangling*: the metadata is kept until
    /// [`AtomWriter::remove`](crate::document::AtomWriter::remove)).
    pub range: Option<Range>,
}

impl Atom {
    /// The sentinel's position, if it is still there.
    pub fn position(&self) -> Option<usize> {
        self.range.map(|r| r.start)
    }

    /// True when the sentinel is gone and only the metadata is left.
    pub fn is_dangling(&self) -> bool {
        self.range.is_none()
    }

    /// The fallback text: see `fallback_text`.
    pub fn fallback_text(&self) -> String {
        fallback_text(&self.meta, self.id.family())
    }
}

impl Document {
    pub_for_internals_item! {
        fn insert_atom(&mut self, pos: usize, family: &str, meta: &Payload) -> Result<InstanceId> {
            self.check_pos(pos)?;
            self.check_text_allowed(pos.saturating_sub(1))?;
            if self.schema.atomic_mark(family).is_none() {
                return Err(ModelError::NotAnAtomFamily(family.to_owned()));
            }
            self.check_inline_edit(Range::new(pos, pos), &[family.to_owned()])?;
            self.record(|d| d.p_insert_atom(pos, family, meta))
        }
    }

    pub(crate) fn p_insert_atom(
        &mut self,
        pos: usize,
        family: &str,
        meta: &Payload,
    ) -> Result<InstanceId> {
        let id = InstanceId::new(family);
        let name = id.stored_name();
        let value = meta.to_object_value().to_value();
        self.p_insert_text(pos, SENTINEL_STR)?;
        self.p_mark(Range::new(pos, pos + 1), &name, Some(Scalar::Bool(true)))?;
        self.p_put_side_object(&name, &value)?;
        Ok(id)
    }

    pub_for_internals_item! {
        fn remove_atom(&mut self, id: &InstanceId) -> Result<()> {
            let atom = self
                .atom(id)
                .ok_or_else(|| ModelError::UnknownAtom(id.clone()))?;
            self.remove_instances(vec![id.stored_name()], atom.range.into_iter().collect())
        }
    }

    /// Every atom the document holds: those with a metadata object and
    /// those whose sentinel is still marked, dangling ones included.
    pub fn atoms(&self) -> Vec<Atom> {
        self.atoms_from(&self.cache.atom_ranges())
    }

    fn atoms_from(&self, ranges: &BTreeMap<InstanceId, Range>) -> Vec<Atom> {
        let mut ids: BTreeSet<InstanceId> = self
            .object_names()
            .into_iter()
            .filter_map(|name| self.atom_id_of(&name))
            .collect();
        ids.extend(ranges.keys().cloned());
        let mut atoms: Vec<Atom> = ids
            .into_iter()
            .map(|id| Atom {
                meta: self.atom_meta(&id).unwrap_or_default(),
                range: ranges.get(&id).copied(),
                id,
            })
            .collect();
        sort_by_place(&mut atoms, |atom| (atom.range, &atom.id));
        atoms
    }

    /// One atom by id, or `None` when neither its object nor its
    /// sentinel is there.
    pub fn atom(&self, id: &InstanceId) -> Option<Atom> {
        let range = self.cache.atom_range(id);
        let meta = self.atom_meta(id);
        if range.is_none() && meta.is_none() {
            return None;
        }
        Some(Atom {
            id: id.clone(),
            meta: meta.unwrap_or_default(),
            range,
        })
    }

    /// The atoms computed from a fresh read of the store, bypassing the
    /// caches. Slow on large documents; exists for verification.
    ///
    /// # Errors
    ///
    /// The store's error when it cannot be read.
    #[cfg(any(test, feature = "internals"))]
    pub fn atoms_uncached(&self) -> Result<Vec<Atom>> {
        let ranges = crate::model::spans::SpanCache::rebuild(self.store.as_ref(), &self.schema)?
            .atom_ranges();
        Ok(self.atoms_from(&ranges))
    }

    /// The atoms whose sentinel is at `pos` (at most one under the
    /// invariant that a sentinel carries one atomic mark; a merge of two
    /// concurrent atoms onto one character is the only way to get more,
    /// and they are answered in a stable order).
    pub fn atoms_at(&self, pos: usize) -> Vec<InstanceId> {
        self.cache.atoms_at(pos)
    }

    /// True when `pos` holds an atom's sentinel.
    pub fn is_atom_at(&self, pos: usize) -> bool {
        !self.cache.atoms_at(pos).is_empty()
    }

    /// An atom's metadata, straight from its side object. `None` when
    /// there is no object of that name.
    pub fn atom_meta(&self, id: &InstanceId) -> Option<Payload> {
        let name = id.stored_name();
        match self.object_get(&[name.as_str()])? {
            ObjectValue::Map(map) => Some(Payload::from(map)),
            _ => None,
        }
    }

    pub_for_internals_item! {
        fn set_atom_meta(
            &mut self,
            id: &InstanceId,
            key: &str,
            value: impl Into<ObjectValue>,
        ) -> Result<()> {
            if self.atom(id).is_none() {
                return Err(ModelError::UnknownAtom(id.clone()));
            }
            let name = id.stored_name();
            let value = value.into();
            self.grouped(|d| d.write_object_key(&name, key, &value))
        }
    }

    pub_for_internals_item! {
        fn remove_atom_meta(&mut self, id: &InstanceId, key: &str) -> Result<bool> {
            if self.atom(id).is_none() {
                return Err(ModelError::UnknownAtom(id.clone()));
            }
            let name = id.stored_name();
            if !self.has_object(&name) {
                return Ok(false);
            }
            self.object_delete(&[name.as_str(), key])
        }
    }

    fn atom_id_of(&self, name: &str) -> Option<InstanceId> {
        let (family, id) = self.schema.atomic_instance(name)?;
        Some(InstanceId::from_parts(family, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::schema::{MarkSpec, Schema};

    fn schema() -> Schema {
        let mut schema = Schema::builtin();
        schema
            .add_mark(MarkSpec::flag("citation").atomic())
            .unwrap();
        schema
    }

    #[test]
    fn ids_round_trip_through_their_stored_name() {
        let id = InstanceId::from_parts("citation", "abc");
        assert_eq!(id.stored_name(), "citation:abc");
        assert_eq!(InstanceId::parse("citation:abc"), Some(id));
        assert_eq!(InstanceId::parse("citation"), None);
        assert_eq!(InstanceId::parse(":abc"), None);
        assert_eq!(InstanceId::parse("citation:"), None);
    }

    #[test]
    fn an_unknown_family_is_refused() {
        let mut doc = crate::model::testing::fresh_with_schema(schema());
        doc.insert(1, "hello").unwrap();
        assert!(matches!(
            doc.insert_atom(3, "mention", &Payload::new()),
            Err(ModelError::NotAnAtomFamily(_))
        ));
        assert!(matches!(
            doc.insert_atom(3, "code", &Payload::new()),
            Err(ModelError::NotAnAtomFamily(_))
        ));
    }
}
