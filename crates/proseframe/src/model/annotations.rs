//! Range annotations: something said *about* a range of the document's
//! own text — a comment, a highlight, a suggestion.
//!
//! ```
//! # #[cfg(feature = "automerge")] {
//! # use proseframe::model::{Annotation, Document, MarkSpec, Payload, Schema};
//! let mut schema = Schema::builtin();
//! schema.add_mark(MarkSpec::flag("comment").annotated()).unwrap();
//! let mut doc = Document::with_schema(schema);
//! doc.insert(1, "The stonework ran long.").unwrap();
//!
//! let id = doc
//!     .annotate(5..14, &Annotation::new("comment", Payload::new().with("body", "whose?")))
//!     .unwrap();
//! assert_eq!(doc.annotation(&id).unwrap().kind(), "comment");
//! assert_eq!(doc.annotation(&id).unwrap().payload().str("body"), Some("whose?"));
//! assert_eq!(doc.annotations_at(6), vec![id.clone()]);
//! # }
//! ```

use std::collections::{BTreeMap, BTreeSet};

use crate::store::{At, ObjectId, Scalar};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::instances::{InstanceId, sort_by_place};
use crate::model::marks::Mark;
use crate::model::objects::ObjectValue;
use crate::model::range::Range;
use crate::model::{InstanceKind, Payload};

/// What to annotate a range with: a kind and a payload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Annotation {
    /// The kind: the schema's annotated mark family (`comment`,
    /// `suggestion`).
    pub kind: String,
    /// Everything the annotation says.
    pub payload: Payload,
}

impl Annotation {
    /// An annotation of `kind` carrying `payload`.
    pub fn new(kind: impl Into<String>, payload: Payload) -> Annotation {
        Annotation {
            kind: kind.into(),
            payload,
        }
    }

    /// An annotation of `kind` with an empty payload.
    pub fn of_kind(kind: impl Into<String>) -> Annotation {
        Annotation::new(kind, Payload::new())
    }

    /// This annotation with one more payload entry (builder style).
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<ObjectValue>) -> Annotation {
        self.payload.insert(key, value);
        self
    }
}

/// One annotation in a document: what it is, and the range its mark
/// currently covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotated {
    /// The annotation's id; its family is [`Self::kind`].
    pub id: InstanceId,
    /// Its kind and payload.
    pub annotation: Annotation,
    /// The text covered, or `None` when the mark no longer covers any
    /// text (*dangling*: the payload is kept until
    /// [`AnnotationWriter::remove`](crate::document::AnnotationWriter::remove)).
    pub range: Option<Range>,
}

impl Annotated {
    /// The kind.
    pub fn kind(&self) -> &str {
        &self.annotation.kind
    }

    /// The payload.
    pub fn payload(&self) -> &Payload {
        &self.annotation.payload
    }

    /// True when the mark covers no text.
    pub fn is_dangling(&self) -> bool {
        self.range.is_none()
    }
}

impl Document {
    pub_for_internals_item! {
        fn annotate(
            &mut self,
            range: impl Into<Range>,
            annotation: &Annotation,
        ) -> Result<InstanceId> {
            let id = InstanceId::new(&annotation.kind);
            self.restore_annotation(&id, Some(range.into()), annotation)?;
            Ok(id)
        }
    }

    pub_for_internals_item! {
        fn restore_annotation(
            &mut self,
            id: &InstanceId,
            range: Option<Range>,
            annotation: &Annotation,
        ) -> Result<()> {
            if let Some(range) = range {
                self.check_mark_range(&range)?;
            }
            if self.schema.annotation_mark(&annotation.kind).is_none() {
                return Err(ModelError::NotAnAnnotationFamily(annotation.kind.clone()));
            }
            if id.family() != annotation.kind || self.annotation(id).is_some() {
                return Err(ModelError::Invariant(
                    "annotation id is mismatched or already exists".into(),
                ));
            }
            let name = id.stored_name();
            let value = annotation.payload.to_object_value().to_value();
            self.written_payloads
                .push((id.clone(), annotation.payload.clone()));
            self.record(|d| {
                if let Some(range) = range {
                    d.p_mark(range, &name, Some(Scalar::Bool(true)))?;
                }
                d.p_put_side_object(&name, &value).map(drop)
            })?;
            Ok(())
        }
    }

    /// Every annotation the document holds: those with a payload and
    /// those whose mark is still on the text, dangling ones last.
    pub fn annotations(&self) -> Vec<Annotated> {
        let ranges = self.range_instances();
        self.collect_annotations(&ranges, |id| self.annotation_payload_of(id))
    }

    /// Where every annotation whose mark is on the text is, without what
    /// it says: each one's id and the text it covers, in document order,
    /// then by id.
    pub fn annotation_ranges(&self) -> Vec<(InstanceId, Range)> {
        in_document_order(self.range_instances())
    }

    /// [`Self::annotation_ranges`] for the annotations of `kinds` only.
    pub fn annotation_ranges_of(&self, kinds: &BTreeSet<String>) -> Vec<(InstanceId, Range)> {
        in_document_order(self.cache.range_instances_of_families(kinds))
    }

    /// Where the formatting marks named in `names` are on the text: each
    /// mark, with its value, and the range it covers, in document order.
    /// A mark carried by neighboring runs of one paragraph is one range;
    /// a mark never runs across paragraphs.
    pub fn mark_ranges_of(&self, names: &BTreeSet<String>) -> Vec<(Mark, Range)> {
        self.cache.mark_ranges_of(names)
    }

    /// One annotation by id, or `None` when neither its payload nor its
    /// mark is there.
    ///
    /// ```
    /// # #[cfg(feature = "automerge")] {
    /// use proseframe::model::{Annotation, Document, MarkSpec, Range, Schema};
    ///
    /// let mut schema = Schema::builtin();
    /// schema.add_mark(MarkSpec::flag("comment").annotated()).unwrap();
    /// let mut ours = Document::with_schema(schema);
    /// ours.insert(1, "The ferry leaves the north pier at six.").unwrap();
    /// let id = ours.annotate(5..10, &Annotation::of_kind("comment")).unwrap();
    /// let mut theirs = ours.fork().unwrap();
    ///
    /// ours.move_annotation(&id, 11..17).unwrap();
    /// theirs.move_annotation(&id, 28..32).unwrap();
    /// ours.merge(&mut theirs).unwrap();
    ///
    /// assert_eq!(ours.annotation(&id).unwrap().range, Some(Range::new(11, 32)));
    /// assert_eq!(ours.annotations_at(12), vec![id.clone()]);
    /// assert!(ours.annotations_at(25).is_empty());
    /// assert_eq!(ours.annotations_at(29), vec![id.clone()]);
    /// # }
    /// ```
    pub fn annotation(&self, id: &InstanceId) -> Option<Annotated> {
        let payload = self.annotation_payload_of(id);
        let range = self.cache.range_instance(id);
        if payload.is_none() && range.is_none() {
            return None;
        }
        Some(Annotated {
            annotation: Annotation::new(id.family(), payload.unwrap_or_default()),
            id: id.clone(),
            range,
        })
    }

    /// The annotations covering position `pos`, in id order.
    pub fn annotations_at(&self, pos: usize) -> Vec<InstanceId> {
        self.cache.annotations_at(pos)
    }

    /// One annotation's payload, without its range: its side object.
    /// `None` when it has none.
    pub fn annotation_payload(&self, id: &InstanceId) -> Option<Payload> {
        self.annotation_payload_of(id)
    }

    pub_for_internals_item! {
        fn remove_annotation(&mut self, id: &InstanceId) -> Result<()> {
            if self.annotation(id).is_none() {
                return Err(ModelError::UnknownAnnotation(id.clone()));
            }
            self.remove_instances(vec![id.stored_name()], Vec::new())
        }
    }

    pub_for_internals_item! {
        fn move_annotation(&mut self, id: &InstanceId, range: impl Into<Range>) -> Result<()> {
            let range = range.into();
            if self.annotation(id).is_none() {
                return Err(ModelError::UnknownAnnotation(id.clone()));
            }
            self.check_mark_range(&range)?;
            let name = id.stored_name();
            let extent = self.cache.stored_extent(&name, &self.schema);
            self.record(|d| {
                if let Some(extent) = extent {
                    d.p_mark(extent, &name, None)?;
                }
                d.p_mark(range, &name, Some(Scalar::Bool(true)))
            })
        }
    }

    pub_for_internals_item! {
        fn set_annotation_payload(
            &mut self,
            id: &InstanceId,
            key: &str,
            value: impl Into<ObjectValue>,
        ) -> Result<()> {
            if self.annotation(id).is_none() {
                return Err(ModelError::UnknownAnnotation(id.clone()));
            }
            let name = id.stored_name();
            let value = value.into();
            self.grouped(|d| d.write_object_key(&name, key, &value))
        }
    }

    pub_for_internals_item! {
        fn remove_annotation_payload(&mut self, id: &InstanceId, key: &str) -> Result<bool> {
            if self.annotation(id).is_none() {
                return Err(ModelError::UnknownAnnotation(id.clone()));
            }
            let name = id.stored_name();
            self.grouped(|d| d.clear_object_key(&name, key))
        }
    }

    fn clear_object_key(&mut self, name: &str, key: &str) -> Result<bool> {
        let maps: Vec<ObjectId> = self
            .object_roots()
            .iter()
            .flat_map(|root| self.maps_at(root, name))
            .filter(|map| self.store.get(map, At::Key(key)).is_some())
            .collect();
        if maps.is_empty() {
            return Ok(false);
        }
        let name = name.to_owned();
        let key = key.to_owned();
        self.record(|d| {
            for map in &maps {
                d.p_delete_key(map, &key)?;
            }
            d.pending_object(&name);
            Ok(true)
        })
    }

    /// The annotations computed from a fresh read of the store, bypassing
    /// the span cache. Slow on large documents; exists for verification.
    ///
    /// # Errors
    ///
    /// The store's error when it cannot be read.
    #[cfg(any(test, feature = "internals"))]
    pub fn annotations_uncached(&self) -> Result<Vec<Annotated>> {
        let ranges = Self::range_instances_of(&crate::model::spans::SpanCache::rebuild(
            self.store.as_ref(),
            &self.schema,
        )?);
        let names: Vec<InstanceId> = self
            .object_names()
            .into_iter()
            .filter_map(|name| match self.schema.instance_of(&name) {
                Some((family, instance, InstanceKind::Range)) => {
                    Some(InstanceId::from_parts(family, instance))
                }
                _ => None,
            })
            .collect();
        Ok(self
            .collect_annotations_from(&ranges, &names, |id| self.annotation_payload_uncached(id)))
    }

    fn range_instances(&self) -> BTreeMap<InstanceId, Range> {
        Self::range_instances_of(&self.cache)
    }

    fn range_instances_of(cache: &crate::model::spans::SpanCache) -> BTreeMap<InstanceId, Range> {
        cache
            .instance_ranges()
            .iter()
            .filter(|(_, (kind, _))| kind.is_range())
            .map(|(id, (_, range))| (id.clone(), *range))
            .collect()
    }

    fn collect_annotations(
        &self,
        ranges: &BTreeMap<InstanceId, Range>,
        payload: impl Fn(&InstanceId) -> Option<Payload>,
    ) -> Vec<Annotated> {
        let cached: Vec<InstanceId> = self.payloads.keys().cloned().collect();
        self.collect_annotations_from(ranges, &cached, payload)
    }

    fn collect_annotations_from(
        &self,
        ranges: &BTreeMap<InstanceId, Range>,
        with_payloads: &[InstanceId],
        payload: impl Fn(&InstanceId) -> Option<Payload>,
    ) -> Vec<Annotated> {
        let mut ids: BTreeSet<InstanceId> = with_payloads.iter().cloned().collect();
        let mut out: Vec<Annotated> = Vec::with_capacity(ids.len() + ranges.len());
        for (id, range) in ranges {
            ids.remove(id);
            out.push(Annotated {
                annotation: Annotation::new(id.family(), payload(id).unwrap_or_default()),
                range: Some(*range),
                id: id.clone(),
            });
        }
        out.extend(ids.into_iter().map(|id| Annotated {
            annotation: Annotation::new(id.family(), payload(&id).unwrap_or_default()),
            range: None,
            id,
        }));
        sort_by_place(&mut out, |annotated| (annotated.range, &annotated.id));
        out
    }

    fn annotation_payload_of(&self, id: &InstanceId) -> Option<Payload> {
        self.payloads.get(id).cloned()
    }

    pub(crate) fn load_payloads(&mut self) {
        let mut payloads = BTreeMap::new();
        for root in self.object_roots() {
            let names: Vec<String> = self.store.keys(&root);
            for name in names {
                let Some((family, instance, InstanceKind::Range)) = self.schema.instance_of(&name)
                else {
                    continue;
                };
                if let Some(payload) = self.payload_in(&root, &name) {
                    payloads.insert(InstanceId::from_parts(family, instance), payload);
                }
            }
        }
        self.payloads = payloads;
    }

    fn payload_in(&self, root: &ObjectId, name: &str) -> Option<Payload> {
        let maps = self.maps_at(root, name);
        if maps.is_empty() {
            return None;
        }
        if maps.len() == 1 {
            return Some(Payload::from(self.read_map(&maps[0])));
        }
        let mut payload: BTreeMap<String, ObjectValue> = BTreeMap::new();
        for obj in &maps {
            for (key, value) in self.read_map(obj) {
                payload.entry(key).or_insert(value);
            }
        }
        Some(Payload::from(payload))
    }

    pub(crate) fn reload_payload(&mut self, name: &str) {
        let Some((family, instance, InstanceKind::Range)) = self.schema.instance_of(name) else {
            return;
        };
        let id = InstanceId::from_parts(family, instance);
        match self.stored_payload(name) {
            Some(payload) => self.payloads.insert(id, payload),
            None => self.payloads.remove(&id),
        };
    }

    fn stored_payload(&self, name: &str) -> Option<Payload> {
        self.object_roots()
            .iter()
            .find_map(|root| self.payload_in(root, name))
    }

    #[cfg(any(test, feature = "internals"))]
    fn annotation_payload_uncached(&self, id: &InstanceId) -> Option<Payload> {
        self.stored_payload(&id.stored_name())
    }
}

fn in_document_order(ranges: BTreeMap<InstanceId, Range>) -> Vec<(InstanceId, Range)> {
    let mut out: Vec<(InstanceId, Range)> = ranges.into_iter().collect();
    sort_by_place(&mut out, |(id, range)| (Some(*range), id));
    out
}
