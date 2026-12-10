use std::collections::{BTreeSet, HashMap, HashSet};

use automerge::legacy::{self, ElementId as LegacyElement, Key, OpType};
use automerge::{
    AutoCommit, Change, ChangeHash, ObjId as ExId, ObjType, Prop, ROOT, ReadDoc, hydrate,
};

use super::convert;
use crate::store::{Map, ObjectId, Result, StoreError, Value};

const CONTENT: &str = "content";
const META: &str = "meta";
const OBJECTS: &str = "objects";
const LAYOUT: [&str; 4] = ["id", CONTENT, META, OBJECTS];

/// A read of a Proseframe document straight from an Automerge document,
/// with no store, model or editor around it: for an index or a search
/// that keeps documents as Automerge bytes and reads many of them.
///
/// It borrows the document and reads the layout a Proseframe document
/// writes: the text under `content`, its block markers, the `meta` map and
/// the side objects under `objects`. Where two replicas each created an
/// `objects` map before they merged, every one of them is read, the
/// winner first, as the model reads them.
///
/// [`Self::touched`] says what a batch of changes touched, so a reader can
/// refresh only that.
#[derive(Debug)]
pub struct Inspection<'a> {
    doc: &'a AutoCommit,
    content: ExId,
    meta: Option<ExId>,
    roots: Vec<ExId>,
}

/// A block as [`Inspection::blocks`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InspectedBlock {
    /// The block marker's id.
    pub id: ObjectId,
    /// Its marker's fields, as the store reads them: `type`, `parents`
    /// and `attrs`.
    pub marker: Map,
    /// Its text, without the marker.
    pub text: String,
}

/// What a batch of changes touched ([`Inspection::touched`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Touched {
    /// The text changed: a character, a block marker or a block's
    /// attributes. Marks alone leave it false.
    pub text: bool,
    /// The blocks whose text or attributes changed, by their marker's id,
    /// including blocks the changes made, split from or joined away.
    pub blocks: BTreeSet<ObjectId>,
    /// The names of the marks set or cleared.
    pub marks: BTreeSet<String>,
    /// The side objects written, by name.
    pub objects: BTreeSet<String>,
    /// The metadata keys written.
    pub metadata: BTreeSet<String>,
    /// Something the changes did could not be classified: a part of the
    /// layout (`content`, `meta`, `objects`, the id) was replaced, or an
    /// op names an object or an element this read cannot place. A reader
    /// that sees it reads the document whole.
    pub unknown: bool,
}

#[derive(Clone)]
enum Place {
    Root,
    Content,
    InBlock(ExId),
    Meta,
    InMeta(String),
    Objects,
    InObject(String),
    Elsewhere,
    Unknown,
}

struct Walk {
    block_of: HashMap<ExId, ExId>,
    before_marker: HashMap<ExId, ExId>,
}

impl<'a> Inspection<'a> {
    /// A read of `doc`.
    ///
    /// # Errors
    ///
    /// [`StoreError::InvalidData`] for a document with no `content` text.
    pub fn new(doc: &'a AutoCommit) -> Result<Inspection<'a>> {
        let content = match doc.get(ROOT, CONTENT) {
            Ok(Some((automerge::Value::Object(ObjType::Text), id))) => id,
            _ => {
                return Err(StoreError::InvalidData(
                    "a document with no `content` text".into(),
                ));
            }
        };
        let meta = match doc.get(ROOT, META) {
            Ok(Some((automerge::Value::Object(ObjType::Map), id))) => Some(id),
            _ => None,
        };
        let mut roots = Vec::new();
        for (value, id) in doc.get_all(ROOT, OBJECTS).unwrap_or_default() {
            if matches!(value, automerge::Value::Object(ObjType::Map)) && !roots.contains(&id) {
                roots.push(id);
            }
        }
        if let Ok(Some((automerge::Value::Object(ObjType::Map), winner))) = doc.get(ROOT, OBJECTS)
            && let Some(at) = roots.iter().position(|id| *id == winner)
        {
            roots[..=at].rotate_right(1);
        }
        Ok(Inspection {
            doc,
            content,
            meta,
            roots,
        })
    }

    /// The Automerge document read.
    pub fn native(&self) -> &'a AutoCommit {
        self.doc
    }

    /// The `content` text's id, for Automerge's own reads of it (cursors,
    /// spans, marks at a revision).
    pub fn content(&self) -> &ExId {
        &self.content
    }

    /// Every map under `objects`, the winner first.
    pub fn objects_roots(&self) -> &[ExId] {
        &self.roots
    }

    /// The document's id, as the model keeps it.
    pub fn id(&self) -> Option<String> {
        match self.doc.get(ROOT, "id") {
            Ok(Some((automerge::Value::Scalar(s), _))) => s.as_str().map(str::to_owned),
            _ => None,
        }
    }

    /// The whole text, as Automerge reads it: each block marker is one
    /// character.
    ///
    /// # Errors
    ///
    /// Automerge's error, as [`StoreError::Invariant`].
    pub fn text(&self) -> Result<String> {
        self.doc
            .text(&self.content)
            .map_err(|e| StoreError::Invariant(format!("automerge refused: {e}")))
    }

    /// The blocks in order, each with its marker's id and its text. Text
    /// before the first marker, which the model gives a block when it
    /// opens the document, is not listed.
    pub fn blocks(&self) -> Vec<InspectedBlock> {
        let mut out: Vec<InspectedBlock> = Vec::new();
        for (value, id) in self.doc.values(&self.content) {
            if super::is_mark_op(&value) {
                continue;
            }
            match value {
                automerge::Value::Object(ObjType::Map) => {
                    let marker = match self.doc.hydrate(&id, None) {
                        Ok(hydrate::Value::Map(map)) => convert::map(&map).unwrap_or_default(),
                        _ => Map::new(),
                    };
                    out.push(InspectedBlock {
                        id: convert::object_id(&id),
                        marker,
                        text: String::new(),
                    });
                }
                automerge::Value::Scalar(s) => {
                    if let (Some(block), Some(text)) = (out.last_mut(), s.as_str()) {
                        block.text.push_str(text);
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The metadata, by key.
    pub fn metadata(&self) -> Map {
        self.meta
            .as_ref()
            .and_then(|meta| self.value_of(meta))
            .and_then(|value| match value {
                Value::Map(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The names of the side objects, sorted, from every root.
    pub fn object_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .roots
            .iter()
            .flat_map(|root| self.doc.keys(root))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// The side object `name`, from the first root that holds it, as the
    /// store reads it.
    pub fn object(&self, name: &str) -> Option<Value> {
        self.roots
            .iter()
            .find_map(|root| match self.doc.get(root, name) {
                Ok(Some((automerge::Value::Object(_), id))) => self.value_of(&id),
                Ok(Some((automerge::Value::Scalar(s), _))) => {
                    Some(Value::Scalar(convert::scalar(&s)))
                }
                _ => None,
            })
    }

    /// What `changes` touched. They must already be in the document read,
    /// as they are once applied; it reads the document as it stands now
    /// and, for what the changes deleted, as it stood before them.
    pub fn touched(&self, changes: &[Change]) -> Touched {
        let mut out = Touched::default();
        let mut places: HashMap<ExId, Place> = HashMap::new();
        let mut inserted: HashMap<ExId, Option<ExId>> = HashMap::new();
        let mut elements: Vec<(ExId, bool)> = Vec::new();
        for change in changes {
            let expanded = change.decode();
            let actor = expanded.actor_id.clone();
            for (k, op) in expanded.operations.iter().enumerate() {
                let ctr = expanded.start_op.get() + k as u64;
                let obj = match &op.obj {
                    legacy::ObjectId::Root => ROOT,
                    legacy::ObjectId::Id(legacy::OpId(c, a)) => ExId::Id(*c, a.clone(), 0),
                };
                let place = places
                    .entry(obj.clone())
                    .or_insert_with(|| self.place_of(&obj))
                    .clone();
                match place {
                    Place::Root => {
                        if matches!(&op.key, Key::Map(key) if LAYOUT.contains(&key.as_str())) {
                            out.unknown = true;
                        }
                    }
                    Place::Content => match &op.action {
                        OpType::MarkBegin(mark) => {
                            out.marks.insert(mark.name.to_string());
                        }
                        OpType::MarkEnd(_) => {}
                        action => {
                            out.text = true;
                            let Key::Seq(at) = &op.key else {
                                out.unknown = true;
                                continue;
                            };
                            let at = match at {
                                LegacyElement::Head => None,
                                LegacyElement::Id(legacy::OpId(c, a)) => {
                                    Some(ExId::Id(*c, a.clone(), 0))
                                }
                            };
                            if op.insert {
                                let made = ExId::Id(ctr, actor.clone(), 0);
                                inserted.insert(made.clone(), at.clone());
                                elements.push((made, true));
                            } else if let Some(at) = at {
                                elements.push((at, matches!(action, OpType::Delete)));
                            } else {
                                out.unknown = true;
                            }
                        }
                    },
                    Place::InBlock(marker) => {
                        out.text = true;
                        out.blocks.insert(convert::object_id(&marker));
                    }
                    Place::Meta => {
                        if let Key::Map(key) = &op.key {
                            out.metadata.insert(key.to_string());
                        }
                    }
                    Place::InMeta(key) => {
                        out.metadata.insert(key);
                    }
                    Place::Objects => {
                        if let Key::Map(name) = &op.key {
                            out.objects.insert(name.to_string());
                        }
                    }
                    Place::InObject(name) => {
                        out.objects.insert(name);
                    }
                    Place::Elsewhere => {}
                    Place::Unknown => out.unknown = true,
                }
            }
        }
        if !elements.is_empty() {
            self.name_blocks(changes, &elements, &inserted, &mut out);
        }
        out
    }

    fn name_blocks(
        &self,
        changes: &[Change],
        elements: &[(ExId, bool)],
        inserted: &HashMap<ExId, Option<ExId>>,
        out: &mut Touched,
    ) {
        let now = self.walk(None);
        let before = self.walk(Some(&before_heads(changes)));
        let block_of = |element: &ExId| -> Option<ExId> {
            let mut at = Some(element.clone());
            let mut seen = HashSet::new();
            while let Some(element) = at {
                if let Some(block) = now.block_of.get(&element).or(before.block_of.get(&element)) {
                    return Some(block.clone());
                }
                if !seen.insert(element.clone()) {
                    return None;
                }
                at = inserted.get(&element)?.clone();
            }
            None
        };
        for (element, made_or_deleted) in elements {
            let is_marker = now.block_of.get(element) == Some(element)
                || before.block_of.get(element) == Some(element);
            if is_marker && *made_or_deleted {
                out.blocks.insert(convert::object_id(element));
                let neighbor = match inserted.get(element) {
                    Some(Some(after)) => block_of(after),
                    Some(None) => None,
                    None => before.before_marker.get(element).cloned(),
                };
                if let Some(neighbor) = neighbor {
                    out.blocks.insert(convert::object_id(&neighbor));
                }
                continue;
            }
            match block_of(element) {
                Some(block) => {
                    out.blocks.insert(convert::object_id(&block));
                }
                None => out.unknown = true,
            }
        }
    }

    fn walk(&self, heads: Option<&[ChangeHash]>) -> Walk {
        let mut walk = Walk {
            block_of: HashMap::new(),
            before_marker: HashMap::new(),
        };
        let values = match heads {
            Some(heads) => self.doc.values_at(&self.content, heads),
            None => self.doc.values(&self.content),
        };
        let mut block: Option<ExId> = None;
        for (value, id) in values {
            if matches!(value, automerge::Value::Object(ObjType::Map)) {
                if let Some(previous) = &block {
                    walk.before_marker.insert(id.clone(), previous.clone());
                }
                block = Some(id.clone());
            }
            if let Some(block) = &block {
                walk.block_of.insert(id, block.clone());
            }
        }
        walk
    }

    fn place_of(&self, obj: &ExId) -> Place {
        if *obj == ROOT {
            return Place::Root;
        }
        if *obj == self.content {
            return Place::Content;
        }
        if self.meta.as_ref() == Some(obj) {
            return Place::Meta;
        }
        if self.roots.contains(obj) {
            return Place::Objects;
        }
        let Ok(parents) = self.doc.parents(obj) else {
            return Place::Unknown;
        };
        let mut child = obj.clone();
        for parent in parents {
            if parent.obj == self.content {
                return Place::InBlock(child);
            }
            if self.meta.as_ref() == Some(&parent.obj) {
                return match parent.prop {
                    Prop::Map(key) => Place::InMeta(key),
                    Prop::Seq(_) => Place::Unknown,
                };
            }
            if self.roots.contains(&parent.obj) {
                return match parent.prop {
                    Prop::Map(name) => Place::InObject(name),
                    Prop::Seq(_) => Place::Unknown,
                };
            }
            child = parent.obj;
        }
        Place::Elsewhere
    }

    fn value_of(&self, obj: &ExId) -> Option<Value> {
        convert::value(&self.doc.hydrate(obj, None).ok()?).ok()
    }
}

fn before_heads(changes: &[Change]) -> Vec<ChangeHash> {
    let ours: HashSet<ChangeHash> = changes.iter().map(Change::hash).collect();
    let mut heads: Vec<ChangeHash> = changes
        .iter()
        .flat_map(|c| c.deps().iter().copied())
        .filter(|d| !ours.contains(d))
        .collect();
    heads.sort();
    heads.dedup();
    heads
}
