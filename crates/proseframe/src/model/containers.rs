//! Containers with identity: the instances of an
//! [instanced](crate::model::BlockSpec::instanced) container type.
//!
//! A container has no marker of its own. It is the run of blocks whose
//! parent chains name it, so a container that is only a *type name*
//! (`blockquote`) cannot be told from the one next to it: two adjacent
//! quotes are one quote. An instanced container is named in the chain
//! with an id as well, `<name>:<id>` (`aside:7f3c`), the convention
//! instanced marks use ([`crate::model::InstanceId`]). The entry is what
//! separates two adjacent instances, and a nested instance names itself
//! at its own level, which a per-block attribute could not do.
//!
//! # Which blocks an instance is
//!
//! An instance is **every block whose chain names it, in document order**, the rule a table's cells
//! follow (`crate::model::tables`, "The cell-start rule"). The editor keeps an instance one
//! unbroken run: a command that would cut one in two gives the part after the cut a fresh id (after
//! every command), as a tree editor's split makes a second node. A **merge** never does: two
//! replicas that each moved blocks of one instance can leave it in two runs, and that is read, not
//! repaired. The model reads such an instance as one thing, one id and one set of attributes
//! ([`Contents::container_blocks`](crate::model::Contents::container_blocks) lists all its blocks);
//! the editor's tree reads each run as a node of its own (a caret, a join and a node selection work
//! run by run), and a view draws each run as a box of its own.
//!
//! # Attributes
//!
//! An instance's attributes live in the side object named like its entry
//! (`aside:7f3c`, [`crate::model::objects`]), one key per attribute, so
//! two replicas that set two different attributes at once keep both. The
//! container's spec declares them ([`crate::model::BlockSpec::attr`]) and
//! every write is checked against it.
//!
//! A side object whose blocks are all gone is an **orphan**: derived and
//! never repaired by writing, exactly as a dangling annotation is. That
//! is what lets an undo bring the blocks back with their attributes.
//!
//! A **text attribute** ([`crate::model::AttrKind::Text`]) is a field
//! text of the side object (`crate::model::fields`), made in the same
//! change as the side object: by a wrap, a paste's fresh instance, and the
//! part a command cut off, which gets a copy of each field's text as it
//! gets a copy of each scalar.
//!
//! # Other tools reading the document
//!
//! A chain entry `aside:7f3c` is a name the Automerge ProseMirror bridge
//! does not know, as any application's container type is: a tool that
//! reads the stored chains sees one entry per instance, the type name
//! before the `:`, and finds the attributes in the side object of that
//! name. Nothing about an instanced container is stored anywhere else.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range as Indices;

use crate::store::{At, Entry, Kind, ObjectId, Value};

use crate::model::blocks::Block;
use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::fields::{AttrRef, Splice};
use crate::model::range::Range;
use crate::model::schema::{AttrKind, AttrValue, BlockContent};
use crate::model::undo::Touched;

/// Identity of one container instance: its type name and an id, which
/// spell the one parent-chain entry, `<name>:<id>`, that every block
/// inside it carries and that names its side object.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContainerId {
    name: String,
    id: String,
}

impl ContainerId {
    /// A fresh instance of the container type `name`, with a random id.
    pub fn new(name: impl Into<String>) -> ContainerId {
        ContainerId {
            name: name.into(),
            id: uuid::Uuid::new_v4().simple().to_string(),
        }
    }

    /// An id with both parts given (for ids received from elsewhere).
    pub fn from_parts(name: impl Into<String>, id: impl Into<String>) -> ContainerId {
        ContainerId {
            name: name.into(),
            id: id.into(),
        }
    }

    /// Read a parent-chain entry `<name>:<id>`: the inverse of
    /// [`Self::entry`]. `None` when there is no `:` or either half is
    /// empty. Whether the schema declares `name` instanced is
    /// `Schema::container_instance`'s question.
    pub fn parse(entry: &str) -> Option<ContainerId> {
        let (name, id) = entry.split_once(':')?;
        (!name.is_empty() && !id.is_empty()).then(|| ContainerId::from_parts(name, id))
    }

    /// The container's type name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The instance id, without the name.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The parent-chain entry, `<name>:<id>`: what a block inside the
    /// instance names in its `parents`, and the side object's name.
    pub fn entry(&self) -> String {
        format!("{}:{}", self.name, self.id)
    }
}

impl fmt::Display for ContainerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.name, self.id)
    }
}

/// One container where it stands: what [`Contents::container_at`](crate::model::Contents::container_at)
/// answers. An instanced container and an anonymous one (a quote) alike.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContainerRef {
    /// The parent-chain entry: `<name>:<id>` for an instance, the type
    /// name for an anonymous container.
    pub entry: String,
    /// The level of the chain it stands at: `parents[level]` of each of
    /// its blocks, 0 outermost.
    pub level: usize,
    /// Its blocks, by index: the unbroken run that names it at `level`.
    pub blocks: Indices<usize>,
    /// Its positions, from the first block's marker to the end of the
    /// last block.
    pub range: Range,
}

impl ContainerRef {
    /// The container's type name.
    pub fn name(&self) -> &str {
        self.entry
            .split_once(':')
            .map_or(self.entry.as_str(), |(name, _)| name)
    }

    /// The instance, when the container is one; `None` for an anonymous
    /// container.
    pub fn id(&self) -> Option<ContainerId> {
        self.entry
            .contains(':')
            .then(|| ContainerId::parse(&self.entry))
            .flatten()
    }
}

impl Document {
    /// The container at chain level `level` of the block holding `pos`
    /// (its marker or its text): the unbroken run of blocks that name the
    /// same entry there, under the same chain above it. `None` when the
    /// block's chain is not that long, or names a list item there rather
    /// than a container.
    ///
    /// The run is the editor's node: an instance a merge left in two runs
    /// ([module docs](self)) answers the run `pos` is in.
    pub fn container_at(&self, pos: usize, level: usize) -> Option<ContainerRef> {
        if pos > self.len() {
            return None;
        }
        let index = self.block_at(pos).index;
        let block = self.block(index)?.block;
        let entry = block.parents.get(level)?.clone();
        let spec = self.schema.parent_spec(&entry)?;
        if spec.content != BlockContent::Container {
            return None;
        }
        let prefix = &block.parents[..=level];
        let table = spec.table.then(|| block.cell_table().map(str::to_owned));
        let same = |j: usize| {
            self.block(j).is_some_and(|b| {
                b.block.parents.starts_with(prefix)
                    && table
                        .as_ref()
                        .is_none_or(|t| b.block.cell_table() == t.as_deref())
            })
        };
        let mut start = index;
        while start > 0 && same(start - 1) {
            start -= 1;
        }
        let mut end = index + 1;
        while end < self.block_count() && same(end) {
            end += 1;
        }
        let first = self.block(start)?.range.start;
        let last = self.block(end - 1)?.range.end;
        Some(ContainerRef {
            entry,
            level,
            blocks: start..end,
            range: Range::new(first, last),
        })
    }

    /// Every block whose chain names the instance, at any level, in
    /// document order: the instance itself ([module docs](self)), which a
    /// merge may have left in more than one run.
    pub fn container_blocks(&self, container: &ContainerId) -> Vec<usize> {
        let entry = container.entry();
        self.blocks()
            .filter(|info| info.block.parents.contains(&entry))
            .map(|info| info.index)
            .collect()
    }

    /// Every container instance some block names, sorted. A side object
    /// whose blocks are gone is not one of them.
    pub fn containers(&self) -> Vec<ContainerId> {
        if !self.schema.has_instanced_containers() {
            return Vec::new();
        }
        let mut out: Vec<ContainerId> = self
            .blocks()
            .flat_map(|info| info.block.parents)
            .filter_map(|entry| {
                self.schema
                    .container_instance(&entry)
                    .map(|(name, id)| ContainerId::from_parts(name, id))
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }
}

impl Document {
    /// An instance's attributes: every one its spec declares, as stored
    /// or else at its default (one with neither is left out). A key the
    /// spec does not declare, which a peer with another schema may have
    /// written, is read away, as the schema's reading of a block marker
    /// reads away a block's. For a type the schema does not declare
    /// instanced, the stored keys as they are.
    ///
    /// An orphan's ([module docs](self)) are read the same way. A text
    /// attribute reads as a string, its field's text
    /// ([`Contents::text_attr`](crate::model::Contents::text_attr)).
    pub fn container_attrs(&self, container: &ContainerId) -> BTreeMap<String, AttrValue> {
        let stored = self.object_scalars(&container.entry());
        let Some(spec) = self
            .schema
            .block(container.name())
            .filter(|spec| spec.instanced)
        else {
            return stored;
        };
        spec.attrs
            .iter()
            .filter_map(|attr| {
                if attr.kind == AttrKind::Text {
                    let field = AttrRef::container(container, &attr.key);
                    if self.has_text_attr(&field) {
                        return Some((attr.key.clone(), AttrValue::Str(self.text_attr(&field))));
                    }
                }
                let value = stored.get(&attr.key).or(attr.default.as_ref())?;
                Some((attr.key.clone(), value.clone()))
            })
            .collect()
    }

    fn new_instance_object(
        &self,
        container: &ContainerId,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Value {
        let mut map = crate::store::Map::new();
        let spec = self.schema.block(container.name());
        for (key, value) in attrs {
            let text = spec
                .and_then(|spec| spec.attr_spec(key))
                .is_some_and(|attr| attr.kind == AttrKind::Text);
            map.insert(
                key.clone(),
                match (text, value) {
                    (true, AttrValue::Str(s)) => Value::Text(s.clone()),
                    _ => Value::Scalar(value.to_scalar()),
                },
            );
        }
        for attr in spec.into_iter().flat_map(|spec| &spec.attrs) {
            if attr.kind == AttrKind::Text && !map.contains_key(&attr.key) {
                let initial = attr
                    .default
                    .as_ref()
                    .and_then(AttrValue::as_str)
                    .unwrap_or_default();
                map.insert(attr.key.clone(), Value::Text(initial.to_owned()));
            }
        }
        Value::Map(map)
    }

    fn write_new_instance(
        &mut self,
        container: &ContainerId,
        attrs: &BTreeMap<String, AttrValue>,
    ) -> Result<ObjectId> {
        let name = container.entry();
        let value = self.new_instance_object(container, attrs);
        let root = self.objects_root()?;
        let object = self.p_put_object(&root, &name, &value)?;
        self.pending_object(&name);
        Ok(object)
    }

    pub_for_internals_item! {
        /// Set some of an instance's attributes, each key on its own, so a
        /// peer's concurrent change to another key survives the merge. A key
        /// not named is left as it is; one already holding the value is not
        /// written. Checked against the container's spec first
        /// (`Schema::validate_container_attrs`).
        ///
        /// One change and one undo entry. For grouping it is a change to the
        /// container's own opening token, as ProseMirror's `setNodeMarkup` of
        /// a wrapper is (`crate::model::undo`, "Grouping"), so changes to one
        /// instance made in quick succession are one entry.
        ///
        /// The model takes a write for any instance of a type the schema
        /// declares instanced, blocks or not (a caller may be about to put
        /// them in); the editor's command refuses an instance no block names.
        ///
        /// # Errors
        ///
        /// [`ModelError::Schema`] for attributes the spec refuses, and the
        /// store's error.
        fn set_container_attrs(
            &mut self,
            container: &ContainerId,
            attrs: &BTreeMap<String, AttrValue>,
        ) -> Result<()> {
            self.schema
                .validate_container_attrs(container.name(), attrs, false)
                .map_err(ModelError::Schema)?;
            let name = container.entry();
            let spec = self.schema.block(container.name());
            let is_text = |key: &str| {
                spec.and_then(|spec| spec.attr_spec(key))
                    .is_some_and(|attr| attr.kind == AttrKind::Text)
            };
            let mut splices: Vec<(ObjectId, Splice)> = Vec::new();
            let mut scalars: BTreeMap<String, AttrValue> = BTreeMap::new();
            for (key, value) in attrs {
                match value {
                    AttrValue::Str(s) if is_text(key) => {
                        let field = AttrRef::container(container, key);
                        match self.field_text(&field) {
                            Some(text) => {
                                if let Some(splice) = Splice::between(&self.text_attr(&field), s) {
                                    splices.push((text, splice));
                                }
                            }
                            None if self.has_object(&name) => {
                                return Err(ModelError::UnknownField(field.to_string()));
                            }
                            None => {
                                scalars.insert(key.clone(), value.clone());
                            }
                        }
                    }
                    _ => {
                        scalars.insert(key.clone(), value.clone());
                    }
                }
            }
            let fresh = !self.has_object(&name);
            let stored = self.object_scalars(&name);
            let changed: Vec<(&String, &AttrValue)> = scalars
                .iter()
                .filter(|(key, value)| fresh || stored.get(*key) != Some(*value))
                .collect();
            let needs_fields =
                fresh && spec.is_some_and(|spec| spec.attrs.iter().any(|a| a.kind == AttrKind::Text));
            if changed.is_empty() && splices.is_empty() && !needs_fields {
                return Ok(());
            }
            let opening = self
                .container_blocks(container)
                .first()
                .and_then(|&index| self.block(index))
                .map(|info| info.range.start);
            self.record(|d| {
                if fresh {
                    d.write_new_instance(container, &scalars)?;
                } else {
                    let object = d.object_map_for_write(&name)?;
                    for (key, value) in &changed {
                        d.p_put(&object, key, value.to_scalar())?;
                    }
                }
                for (text, splice) in &splices {
                    d.p_text_splice(text, splice.at, splice.delete, &splice.insert)?;
                }
                d.pending_object(&name);
                if let Some(m) = opening {
                    d.step_maps.push(Some(Touched {
                        old: (m, m),
                        new: (m, m),
                        replace: false,
                        outside: false,
                        field: 0,
                    }));
                }
                Ok(())
            })
        }
    }

    pub_for_internals_item! {
        /// Wrap the blocks `blocks` in a new instance: `container`'s entry
        /// goes into each one's chain at `level`, in front of whatever stood
        /// there, and the instance's side object is made holding `attrs`.
        /// ProseMirror's `wrap` of a block range in one node.
        ///
        /// The blocks must be one run of whole siblings whose chains agree
        /// on their first `level` entries (the parent they stand in); the
        /// editor's [`crate::engine::Command::WrapInContainer`] works that
        /// out from the selection. One change and one undo entry.
        ///
        /// # Errors
        ///
        /// [`ModelError::Schema`] for attributes the spec refuses, a missing
        /// required one, or a block the schema refuses inside the instance;
        /// [`ModelError::Invariant`] when the side object's name is taken or
        /// a block's chain is shorter than `level`; [`ModelError::UnknownBlock`]
        /// for a block past the last; and the store's error.
        fn wrap_in_container(
            &mut self,
            blocks: Indices<usize>,
            level: usize,
            container: &ContainerId,
            attrs: &BTreeMap<String, AttrValue>,
        ) -> Result<()> {
            self.schema
                .validate_container_attrs(container.name(), attrs, true)
                .map_err(ModelError::Schema)?;
            let entry = container.entry();
            if self.has_object(&entry) || !self.container_blocks(container).is_empty() {
                return Err(ModelError::Invariant(format!(
                    "a container named {entry} already exists"
                )));
            }
            let mut writes = Vec::new();
            for index in blocks {
                let info = self.block(index).ok_or(ModelError::UnknownBlock(index))?;
                if info.block.parents.len() < level {
                    return Err(ModelError::Invariant(format!(
                        "block {index} stands outside level {level}"
                    )));
                }
                let mut wrapped = info.block.clone();
                wrapped.parents.insert(level, entry.clone());
                self.validate_block(&wrapped)?;
                writes.push((info.range.start, wrapped));
            }
            self.rewrite_markers(writes, |d| {
                d.write_new_instance(container, attrs)?;
                Ok(())
            })
        }
    }

    pub(crate) fn rewrite_markers(
        &mut self,
        writes: Vec<(usize, Block)>,
        then: impl FnOnce(&mut Document) -> Result<()>,
    ) -> Result<()> {
        let markers = writes
            .into_iter()
            .map(|(pos, block)| self.marker_at(pos).map(|m| (m, block)))
            .collect::<Result<Vec<_>>>()?;
        self.record(|d| {
            for (marker, block) in &markers {
                d.write_block(marker, block)?;
            }
            then(d)
        })
    }

    pub(crate) fn rename_container_run(
        &mut self,
        blocks: Indices<usize>,
        container: &str,
        renamed: &str,
        copy_attrs: bool,
    ) -> Result<()> {
        let mut writes = Vec::new();
        for index in blocks {
            let info = self.block(index).ok_or(ModelError::UnknownBlock(index))?;
            if !info.block.parents.iter().any(|p| p == container) {
                continue;
            }
            let mut block = info.block.clone();
            for entry in &mut block.parents {
                if entry == container {
                    *entry = renamed.to_owned();
                }
            }
            writes.push((info.range.start, block));
        }
        let copy = copy_attrs.then(|| self.copied_instance_object(container));
        self.rewrite_markers(writes, |d| {
            if let Some(copy) = &copy {
                let root = d.objects_root()?;
                d.p_put_object(&root, renamed, copy)?;
                d.pending_object(renamed);
            }
            Ok(())
        })
    }

    fn copied_instance_object(&self, name: &str) -> Value {
        let mut map: crate::store::Map = self
            .object_scalars(name)
            .into_iter()
            .map(|(key, value)| (key, Value::Scalar(value.to_scalar())))
            .collect();
        for object in self.object_maps(name) {
            for key in self.store.keys(&object) {
                if let Some(Entry::Object(text, Kind::Text)) =
                    self.store.get(&object, At::Key(&key))
                    && !map.contains_key(&key)
                    && let Ok(value) = self.store.text_object_read(&text)
                {
                    map.insert(key, Value::Text(value));
                }
            }
        }
        Value::Map(map)
    }
}

impl Document {
    pub(crate) fn instance_runs(&self) -> BTreeMap<String, usize> {
        let mut seen: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for index in 0..self.cache.block_count() {
            let (block, _) = self.cache.block_parts(index);
            for entry in &block.parents {
                if self.schema.container_instance(entry).is_none() {
                    continue;
                }
                let (last, runs) = seen.entry(entry.as_str()).or_insert((index, 0));
                if *runs == 0 || *last + 1 != index {
                    *runs += 1;
                }
                *last = index;
            }
        }
        seen.into_iter()
            .map(|(entry, (_, runs))| (entry.to_owned(), runs))
            .collect()
    }

    pub(crate) fn runs_of(&self, entry: &str) -> Vec<Indices<usize>> {
        let mut runs: Vec<Indices<usize>> = Vec::new();
        for index in 0..self.cache.block_count() {
            let (block, _) = self.cache.block_parts(index);
            if !block.parents.iter().any(|p| p == entry) {
                continue;
            }
            match runs.last_mut() {
                Some(run) if run.end == index => run.end += 1,
                _ => runs.push(index..index + 1),
            }
        }
        runs
    }
}
