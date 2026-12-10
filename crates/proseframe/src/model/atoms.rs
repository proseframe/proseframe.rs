//! Inline atoms: indivisible one-character objects in the text (a
//! citation, a mention, an inline image, a footnote reference).
//!
//! An atom is exactly three things, and the schema declares the first:
//!
//! 1. one [`SENTINEL`] character (U+FFFC OBJECT REPLACEMENT CHARACTER) in
//!    the text, so every position, every range, every selection and every
//!    undo step keeps working unchanged — an atom is one position, like
//!    any other character;
//! 2. a mark named `<family>:<id>` covering exactly that
//!    character, of an instanced family the schema declares
//!    [`crate::model::MarkSpec::atomic`] (expansion [`crate::model::Expansion::None`],
//!    so text typed at either edge lands *outside* the atom);
//! 3. a side object of the same name `<family>:<id>` ([`crate::model::objects`])
//!    holding its metadata — never a shared per-family registry, which
//!    two replicas would conflict on (`SCHEMA.md` §10b).
//!
//! This is the *same* hybrid range annotations use ([`crate::model::annotations`]):
//! one mark per instance so concurrent instances never collide, marks
//! that follow the text through splits, merges and concurrent typing, and
//! metadata outside the text so an instance whose mark covers nothing is
//! reported as **dangling** with its metadata intact rather than silently
//! lost. What atoms add is that the mark covers exactly one sentinel, so
//! the "range" is a position.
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
//!
//! # Dangling
//!
//! Deleting the sentinel (Backspace over it, a paste replacing it, a concurrent edit) leaves the
//! metadata behind and the atom *dangling*, exactly as an annotation whose mark covers no text is.
//! Only [`AtomWriter::remove`](crate::document::AtomWriter::remove) takes both away. That is what
//! lets undo put an atom back whole, and what lets an application decide whether a citation whose
//! sentinel a co-author deleted should be restored or cleaned up.
//!
//! # One entry
//!
//! [`crate::document::Edit::insert_atom`] writes the sentinel, the mark and the object
//! in **one** Automerge change and **one** undo entry, through the
//! journal primitives in [`crate::model::undo`]; undo takes all three back, and
//! redo re-creates them with the alias map pointing at the fresh
//! sentinel and the fresh object, so an older entry that named either
//! still resolves.

use std::collections::{BTreeMap, BTreeSet};

use crate::store::{ObjectId, Scalar};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::instances::{InstanceId, Payload};
use crate::model::objects::ObjectValue;
use crate::model::range::Range;

/// The character an inline atom occupies: U+FFFC OBJECT REPLACEMENT
/// CHARACTER, the same one [`Contents::text`](crate::model::Contents::text) renders block markers as
/// (a marker is not *in* a block's text, so the two never meet inside one
/// block; see the note on [`Contents::text`](crate::model::Contents::text)).
pub const SENTINEL: char = '\u{fffc}';

pub_for_internals_item! {
    /// [`SENTINEL`] as a string, for `insert`-shaped calls.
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
        /// Insert an inline atom of `family` at `pos`: the sentinel, its
        /// mark and its metadata object, as one change and one undo
        /// entry.
        ///
        /// The family must be declared [`crate::model::MarkSpec::atomic`] in the
        /// document's schema, and `pos` must be a text position of a block
        /// that holds text (an atom block holds none).
        ///
        /// # Errors
        ///
        /// [`ModelError::NotAnAtomFamily`] for a family the schema does not declare,
        /// [`ModelError::InvalidPosition`] for a position that is not a text position,
        /// [`ModelError::AtomBlock`] in a block that holds no text,
        /// [`ModelError::InlineContent`] inside an inline container whose
        /// content expression does not take the family there, and the
        /// store's error.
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
        let root = self.objects_root()?;
        self.p_put_object(&root, &name, &value)?;
        self.pending_object(&name);
        Ok(id)
    }

    pub_for_internals_item! {
        /// Remove an atom: its sentinel (with the mark on it) and its
        /// metadata object, as one undo entry. A *dangling* atom has no
        /// sentinel left and only its metadata goes.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownAtom`] for an id with no
        /// sentinel and no metadata, and the store's error.
        fn remove_atom(&mut self, id: &InstanceId) -> Result<()> {
            let atom = self
                .atom(id)
                .ok_or_else(|| ModelError::UnknownAtom(id.clone()))?;
            let name = id.stored_name();
            let roots: Vec<ObjectId> = self.object_roots_holding(&name);
            let extent = self.cache.stored_extent(&name, &self.schema);
            self.record(|d| {
                if let Some(extent) = extent {
                    d.p_mark(extent, &name, None)?;
                }
                if let Some(range) = atom.range {
                    d.p_delete(range.start, range.len())?;
                }
                for root in &roots {
                    d.p_delete_key(root, &name)?;
                }
                d.pending_object(&name);
                Ok(())
            })
        }
    }

    /// Every atom the document holds: those with a metadata object and
    /// those whose sentinel is still marked, dangling ones included.
    ///
    /// **In document order**, dangling ones last, so a view can walk them
    /// beside the text; ties (only possible between dangling atoms) go by
    /// id, so the order is the same on every replica.
    ///
    /// Cheap, and the **batch** answer: the claim the positions come from
    /// is one pass over the span cache, memoized there until the runs
    /// change, so asking for all of them costs no more than asking for
    /// one ([`Contents::atom`](crate::model::Contents::atom)).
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
        sort_atoms(&mut atoms);
        atoms
    }

    /// One atom by id, or `None` when neither its object nor its
    /// sentinel is there.
    ///
    /// The claim behind the position is memoized in the span cache and
    /// this reads one entry of it, so it really is a lookup rather than
    /// a pass or a copy of every atom's range; [`Contents::atoms`](crate::model::Contents::atoms) is
    /// still the way to ask about all of them at once.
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
        /// Set one metadata key on an atom, as one undo entry. The value may
        /// be a scalar, a nested map or a list of scalars.
        ///
        /// An atom whose sentinel is there but whose metadata object is not
        /// — only a merge with a replica that removed the object can produce
        /// that — has the object made first, in the same entry, so a live
        /// atom is always writable.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownAtom`] for an id with no
        /// sentinel and no metadata, and the store's error.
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
            self.grouped(|d| d.write_atom_meta(&name, key, &value))
        }
    }

    fn write_atom_meta(&mut self, name: &str, key: &str, value: &ObjectValue) -> Result<()> {
        if !self.has_object(name) {
            self.create_object(name)?;
        }
        self.object_set(&[name, key], value)
    }

    pub_for_internals_item! {
        /// Remove one metadata key from an atom. Answers whether it was
        /// there; an atom with no metadata object at all answers `false`.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownAtom`] for an id with no
        /// sentinel and no metadata, and the store's error.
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

fn sort_atoms(atoms: &mut [Atom]) {
    atoms.sort_by(|a, b| {
        (a.range.is_none(), a.range.map(|r| r.start), &a.id).cmp(&(
            b.range.is_none(),
            b.range.map(|r| r.start),
            &b.id,
        ))
    });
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
