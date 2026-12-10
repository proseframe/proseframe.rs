//! Blocks: the open [`Block`] value, the closed [`BlockType`] convenience,
//! and the block API on [`Document`].
//!
//! A block is a paragraph-level container. In the store's text
//! every block starts with a marker element (a map object) holding its
//! type, parent chain and attributes; the marker occupies exactly one
//! position. Position 0 always holds the first block's marker, so every
//! text position is inside a block. Every block keeps its own marker:
//! removing the first block removes its marker, and the next block's
//! marker becomes position 0; a block put before the first gets a marker
//! of its own in front of it.
//!
//! # Marker shape
//!
//! New markers follow the Automerge ProseMirror bridge's convention:
//!
//! ```text
//! { type: "heading", parents: [], attrs: { level: 2 } }
//! { type: "ordered-list-item", parents: ["unordered-list-item"], attrs: {} }
//! { type: "paragraph", parents: ["blockquote"], attrs: {} }
//! ```
//!
//! A marker without `parents` or `attrs` reads as having none, and a
//! retype leaves every other key a writer put on the marker alone.

use std::collections::BTreeMap;

use crate::store::{At, Element, Entry, Kind, Map, ObjectId, Scalar, Value};

use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
use crate::model::range::Range;
use crate::model::schema::{AttrValue, BlockContent, builtin};
use crate::model::spans::TextRun;

#[derive(Clone, Debug, PartialEq)]
struct MarkerTokens {
    names: Vec<String>,
    attrs: BTreeMap<String, AttrValue>,
}

/// A block's type, parent chain and attributes: the open form every block
/// marker is read into and written from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Block {
    /// The block type's name (a [`crate::model::BlockSpec`] in the schema).
    pub type_name: String,
    /// The containers this block is inside, outermost first. A nested list
    /// item's parents are the items above it; a quoted paragraph's parent
    /// is `blockquote`.
    pub parents: Vec<String>,
    /// The attributes, validated against the type's spec on write.
    pub attrs: BTreeMap<String, AttrValue>,
}

impl Block {
    /// A block of `type_name` with no parents and no attributes.
    pub fn new(type_name: impl Into<String>) -> Block {
        Block {
            type_name: type_name.into(),
            parents: Vec::new(),
            attrs: BTreeMap::new(),
        }
    }

    /// Add an innermost parent.
    #[must_use]
    pub fn within(mut self, parent: impl Into<String>) -> Block {
        self.parents.push(parent.into());
        self
    }

    /// Replace the parent chain.
    #[must_use]
    pub fn with_parents<I, S>(mut self, parents: I) -> Block
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.parents = parents.into_iter().map(Into::into).collect();
        self
    }

    /// Set an attribute.
    #[must_use]
    pub fn with_attr(mut self, key: impl Into<String>, value: impl Into<AttrValue>) -> Block {
        self.attrs.insert(key.into(), value.into());
        self
    }

    /// An attribute's value.
    pub fn attr(&self, key: &str) -> Option<&AttrValue> {
        self.attrs.get(key)
    }

    /// An integer attribute.
    pub fn int_attr(&self, key: &str) -> Option<i64> {
        self.attrs.get(key).and_then(AttrValue::as_int)
    }

    /// A string attribute.
    pub fn str_attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).and_then(AttrValue::as_str)
    }

    /// The innermost parent.
    pub fn parent(&self) -> Option<&str> {
        self.parents.last().map(String::as_str)
    }

    pub(crate) fn from_map(map: &Map) -> Block {
        let type_name = match map.get("type") {
            Some(Value::Scalar(s)) => s.as_str().map(str::to_owned),
            _ => None,
        }
        .unwrap_or_else(|| builtin::PARAGRAPH.to_owned());
        let parents = match map.get("parents") {
            Some(Value::List(list)) => list
                .iter()
                .filter_map(|item| match item {
                    Value::Scalar(s) => s.as_str().map(str::to_owned),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let attrs = match map.get("attrs") {
            Some(Value::Map(attrs)) => attrs
                .iter()
                .filter_map(|(key, value)| match value {
                    Value::Scalar(s) => AttrValue::from_scalar(s).map(|v| (key.clone(), v)),
                    _ => None,
                })
                .collect(),
            _ => BTreeMap::new(),
        };
        Block {
            type_name,
            parents,
            attrs,
        }
    }

    pub(crate) fn to_map(&self) -> Map {
        let mut map = Map::new();
        map.insert("type".to_owned(), Value::from(self.type_name.as_str()));
        map.insert(
            "parents".to_owned(),
            Value::List(
                self.parents
                    .iter()
                    .map(|p| Value::from(p.as_str()))
                    .collect(),
            ),
        );
        let attrs: Map = self
            .attrs
            .iter()
            .map(|(k, v)| (k.clone(), Value::Scalar(v.to_scalar())))
            .collect();
        map.insert("attrs".to_owned(), Value::Map(attrs));
        map
    }
}

/// Marker for list items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListKind {
    /// An unordered (bulleted) list.
    Bullet,
    /// A numbered list.
    Ordered,
}

/// The five built-in block types as an enum: a **constructor** for the
/// [`Block`]s of the built-in schema, and nothing more. Every model API
/// that takes a block takes `impl Into<Block>`, so an enum value can be
/// passed directly and reads shorter than the open form.
///
/// It converts only *to* a [`Block`]. There is deliberately no way back:
/// the enum cannot express a heading inside a quotation, a list item
/// inside one, or any type a schema adds, so a decision made by matching
/// on it would be wrong for all of those. Ask the schema instead.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum BlockType {
    /// A plain paragraph.
    #[default]
    Paragraph,
    /// A heading; `level` is 1 through 6.
    Heading {
        /// Heading level, 1 (largest) through 6.
        level: u8,
    },
    /// A list item at a nesting depth (0 is top level).
    ListItem {
        /// Bullet or numbered.
        kind: ListKind,
        /// Nesting depth, 0 for top-level items.
        depth: u8,
    },
    /// A block quotation: a paragraph inside a `blockquote` parent.
    Blockquote,
    /// A preformatted code block.
    CodeBlock,
}

impl BlockType {
    /// A heading, validating the level.
    ///
    /// # Errors
    ///
    /// [`ModelError::Schema`] for a level outside 1 to 6.
    pub fn heading(level: u8) -> Result<BlockType> {
        let kind = BlockType::Heading { level };
        kind.validate()?;
        Ok(kind)
    }

    /// A bulleted list item at `depth`.
    pub fn bullet(depth: u8) -> BlockType {
        BlockType::ListItem {
            kind: ListKind::Bullet,
            depth,
        }
    }

    /// A numbered list item at `depth`.
    pub fn ordered(depth: u8) -> BlockType {
        BlockType::ListItem {
            kind: ListKind::Ordered,
            depth,
        }
    }

    /// Check attribute constraints against the built-in schema (heading
    /// level range).
    ///
    /// # Errors
    ///
    /// [`ModelError::Schema`] for an attribute the built-in schema refuses.
    pub fn validate(&self) -> Result<()> {
        crate::model::schema::Schema::builtin()
            .validate_block(&Block::from(self))
            .map_err(ModelError::Schema)
    }

    /// The built-in schema name this variant stands for: the marker's
    /// `type`, except for `Blockquote`, which names the container
    /// (`blockquote`) rather than the paragraph inside it.
    pub fn type_name(&self) -> &'static str {
        match self {
            BlockType::Paragraph => builtin::PARAGRAPH,
            BlockType::Blockquote => builtin::BLOCKQUOTE,
            BlockType::Heading { .. } => builtin::HEADING,
            BlockType::ListItem {
                kind: ListKind::Bullet,
                ..
            } => builtin::BULLET_ITEM,
            BlockType::ListItem {
                kind: ListKind::Ordered,
                ..
            } => builtin::ORDERED_ITEM,
            BlockType::CodeBlock => builtin::CODE_BLOCK,
        }
    }
}

impl From<&BlockType> for Block {
    fn from(kind: &BlockType) -> Block {
        match kind {
            BlockType::Paragraph => Block::new(builtin::PARAGRAPH),
            BlockType::Heading { level } => Block::new(builtin::HEADING).with_attr("level", *level),
            BlockType::ListItem { depth, .. } => {
                let name = kind.type_name();
                Block::new(name).with_parents(std::iter::repeat_n(name, *depth as usize))
            }
            BlockType::Blockquote => Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE),
            BlockType::CodeBlock => Block::new(builtin::CODE_BLOCK),
        }
    }
}

impl From<BlockType> for Block {
    fn from(kind: BlockType) -> Block {
        Block::from(&kind)
    }
}

/// A block's position in the document, for layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionedBlock {
    /// Zero-based index of the block in document order.
    pub index: usize,
    /// Positions covered by the block, marker included: `range.start` is the
    /// marker, `range.start + 1 .. range.end` is the text.
    pub range: Range,
    /// The block's type, parents and attributes.
    pub block: Block,
}

impl PositionedBlock {
    /// The text positions of the block, without the marker.
    pub fn text_range(&self) -> Range {
        Range::new(self.range.start + 1, self.range.end)
    }
}

impl Document {
    /// True when `pos` holds a block marker.
    pub fn is_block(&self, pos: usize) -> bool {
        self.cache.is_block_start(pos)
    }

    /// Number of blocks (always at least one).
    pub fn block_count(&self) -> usize {
        self.cache.block_count()
    }

    /// The block containing position `pos` (`pos == len()` gives the last block).
    pub fn block_at(&self, pos: usize) -> PositionedBlock {
        self.cache.block_info(self.cache.block_index_at(pos))
    }

    /// The block with a given index.
    pub fn block(&self, index: usize) -> Option<PositionedBlock> {
        (index < self.cache.block_count()).then(|| self.cache.block_info(index))
    }

    /// Every block in document order.
    pub fn blocks(&self) -> impl Iterator<Item = PositionedBlock> + '_ {
        (0..self.cache.block_count()).map(|i| self.cache.block_info(i))
    }

    /// The text runs of one block (no block marker span), from the cache.
    ///
    /// Borrowed unless the block holds an inline atom, in which case the
    /// runs are normalized to the resolved claim first
    /// ([`crate::model::TextRun::atom`]): an atom's run is exactly its
    /// sentinel.
    pub fn block_runs(&self, index: usize) -> Option<std::borrow::Cow<'_, [TextRun]>> {
        self.cache.runs(index)
    }

    /// Check a block against the document's schema.
    ///
    /// # Errors
    ///
    /// [`ModelError::Schema`] with the reason the schema refuses it.
    pub fn validate_block(&self, block: &Block) -> Result<()> {
        self.schema
            .validate_block(block)
            .map_err(ModelError::Schema)
    }

    pub(crate) fn check_text_allowed(&self, pos: usize) -> Result<()> {
        let index = self.cache.block_index_at(pos);
        if self.cache.is_atom(index, &self.schema) {
            return Err(ModelError::AtomBlock(index));
        }
        Ok(())
    }

    pub(crate) fn is_atom_block(&self, block: &Block) -> bool {
        self.schema
            .block(&block.type_name)
            .is_some_and(|spec| spec.content == BlockContent::Atom)
    }

    pub(crate) fn check_join_allowed(&self, range: &Range) -> Result<()> {
        if range.is_empty() {
            return Ok(());
        }
        let takes_a_marker = self.is_block(range.start)
            || self.cache.block_index_at(range.end - 1) != self.cache.block_index_at(range.start);
        if !takes_a_marker || range.end >= self.len() || self.is_block(range.end) {
            return Ok(());
        }
        let index = self.cache.block_index_at(range.start - 1);
        if self.cache.is_atom(index, &self.schema) {
            return Err(ModelError::AtomBlock(index));
        }
        Ok(())
    }

    pub_for_internals_item! {
        /// Insert a block marker at `pos`, starting a new block. Text from
        /// `pos` onward moves into the new block. The block is validated
        /// against the schema, and a block whose type holds no text is
        /// refused ([`ModelError::AtomBlock`], naming the new block) when
        /// text would move into it.
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidPosition`] for a position that is not a text position,
        /// [`ModelError::Schema`] for a block the schema refuses, [`ModelError::AtomBlock`] as above,
        /// and the store's error.
        fn split_block(&mut self, pos: usize, block: impl Into<Block>) -> Result<()> {
            let block = block.into();
            if self.is_atom_block(&block) && pos < self.len() && !self.is_block(pos) {
                return Err(ModelError::AtomBlock(self.cache.block_index_at(pos) + 1));
            }
            self.split_block_before_tail(pos, block)
        }
    }

    pub(crate) fn split_block_before_tail(&mut self, pos: usize, block: Block) -> Result<()> {
        self.check_pos(pos)?;
        self.validate_block(&block)?;
        let marker = block.to_map();
        self.record(|d| d.p_split_block(pos, &marker).map(|_| ()))
    }

    pub_for_internals_item! {
        /// Remove the block marker at `pos`, joining its block with the
        /// previous one. Refused with [`ModelError::AtomBlock`] when the
        /// previous block's type holds no text and the joined one has some.
        ///
        /// # Errors
        ///
        /// [`ModelError::NotABlock`] when `pos` holds no marker, [`ModelError::RootMarker`] for
        /// position 0, [`ModelError::AtomBlock`] as above, and the store's error.
        fn join_block(&mut self, pos: usize) -> Result<()> {
            if pos == 0 {
                return Err(ModelError::RootMarker);
            }
            if !self.is_block(pos) {
                return Err(ModelError::NotABlock(pos));
            }
            self.check_join_allowed(&Range::new(pos, pos + 1))?;
            self.record(|d| d.p_delete(pos, 1))
        }
    }

    pub_for_internals_item! {
        /// Insert a new **first** block, holding no text, before the block
        /// that stands first now.
        ///
        /// Its marker goes in at position 0, in front of the old first
        /// marker, which keeps its block and its text. That is what keeps a
        /// peer's concurrent edit where it was made: text typed at the start
        /// of the old first block follows that block's marker, so after a
        /// merge it is still in that block, not in the new one.
        ///
        /// A first block's chain may name containers only, which the schema
        /// cannot check; a `block` that names an owner leaves the document
        /// malformed, exactly as `split_block` with the same chain would.
        /// One change and one undo entry.
        ///
        /// # Errors
        ///
        /// [`ModelError::Schema`] for a block the schema refuses, and the store's error.
        fn insert_block_at_start(&mut self, block: impl Into<Block>) -> Result<()> {
            let block = block.into();
            self.validate_block(&block)?;
            let marker = block.to_map();
            self.record(|d| d.p_split_block(0, &marker).map(|_| ()))
        }
    }

    pub_for_internals_item! {
        /// Start a new block holding no text, its marker at `pos`, whatever
        /// stood there moving after it.
        ///
        /// `pos == 0` is a block that has to go *before* the first block of
        /// the document — a new cell of a new first row of a table that opens
        /// it, a rule pasted at the very start of its first paragraph — which
        /// `split_block` refuses ([`Document::insert_block_at_start`]).
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidPosition`] for a position past the end, [`ModelError::Schema`] for a
        /// block the schema refuses, and the store's error.
        fn open_block_at(&mut self, pos: usize, block: impl Into<Block>) -> Result<()> {
            if pos == 0 {
                return self.insert_block_at_start(block);
            }
            self.split_block(pos, block)
        }
    }

    pub(crate) fn open_block_before_tail(&mut self, pos: usize, block: Block) -> Result<()> {
        if pos == 0 {
            return self.insert_block_at_start(block);
        }
        self.split_block_before_tail(pos, block)
    }

    pub_for_internals_item! {
        /// Delete the first `end` positions, keeping the marker of the block
        /// that owns `end`.
        ///
        /// The block that owns `end` is the one whose text the caret at `end`
        /// is in, or whose own marker `end` is. Every position before its
        /// marker goes, and so does its text before `end`. Its marker then
        /// stands at position 0, so it becomes the first block, under its own
        /// id, with the text from `end` on. Every block before it goes with
        /// its own marker and its own id.
        ///
        /// `end == len()` deletes every position but the first block's marker
        /// and leaves the first block as it was, holding no text: what an
        /// emptied document should say is the caller's to decide
        /// ([`Document::set_block_type`]).
        ///
        /// The first block may name containers only, so a target whose chain
        /// names an owner (a list item) is cut at that level: the block
        /// arrives at the outermost level it can stand at, which is what
        /// lifting it out of an owner that the same deletion removed comes
        /// to. Blocks nested under the target keep their chains, so a caller
        /// that has to may still have to
        /// [`Document::adopt_orphans`]. One change and one undo entry.
        ///
        /// # Errors
        ///
        /// [`ModelError::InvalidPosition`] for an `end` past the document's end, and the store's error.
        fn delete_leading(&mut self, end: usize) -> Result<()> {
            if end == 0 {
                return Ok(());
            }
            if end > self.len() {
                return Err(ModelError::InvalidRange(Range::new(0, end)));
            }
            if end == self.len() {
                return self.record(|d| match end - 1 {
                    0 => Ok(()),
                    text => d.p_delete(1, text),
                });
            }
            let index = self.cache.block_index_at(end);
            let info = self.cache.block_info(index);
            let start = info.range.start;
            let chain = first_block_chain(&self.schema, info.block.clone());
            let rewrite = (chain != info.block).then_some(chain);
            let marker = self.marker_at(start)?;
            self.record(|d| {
                if end > start + 1 {
                    d.p_delete(start + 1, end - start - 1)?;
                }
                if start > 0 {
                    d.p_delete(0, start)?;
                }
                match &rewrite {
                    Some(block) => d.write_block(&marker, block),
                    None => Ok(()),
                }
            })
        }
    }

    pub_for_internals_item! {
        /// Delete one block whole — its marker and all its text — wherever
        /// it stands. The block after it is unaffected: nothing is joined.
        ///
        /// Block 0 goes the same way: its marker goes with it, and the block
        /// after it becomes the first block under its own id
        /// ([`Document::delete_leading`]). The **last** block of a document
        /// cannot be deleted at all — a document always holds one — and
        /// this then empties it and leaves its type alone, so a caller that
        /// wants a paragraph there asks for one.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownBlock`] for an index past the last block, and the store's error.
        fn delete_block(&mut self, index: usize) -> Result<()> {
            let info = self.block(index).ok_or(ModelError::UnknownBlock(index))?;
            if index > 0 {
                return self.delete(info.range);
            }
            self.delete_leading(info.range.end)
        }
    }

    pub_for_internals_item! {
        /// Change the type, parents and attributes of the block with index
        /// `block`, validated against the schema, **and carry the blocks
        /// nested under it along**. A marker still in the flat pre-schema
        /// shape is rewritten in the new shape.
        ///
        /// The blocks nested under a block ([`Contents::subtree`](crate::model::Contents::subtree))
        /// name it in their parent chains, so changing what it is changes what they have to say
        /// ([`crate::model::validate`], the parent-chain invariant). Every chain in the subtree
        /// starts with the block's old parents and type; that prefix is replaced:
        ///
        /// - by the block's new parents and type, when the new type may still
        ///   be a parent: the subtree stays under it, whatever level or kind
        ///   it moved to (a list item sinks or lifts *with* its sublist; an
        ///   item that changes kind keeps its nested items);
        /// - by the block's new parents alone, when the new type holds no
        ///   blocks (an item that becomes a paragraph): the subtree moves up
        ///   to stand beside it, where the block itself stands.
        ///
        /// It lives here, not in a caller, because this is the only door a block's chain changes
        /// through: a caller that forgot the subtree would leave a document
        /// [`Contents::validate`](crate::model::Contents::validate) refuses. The whole edit is one
        /// change and one undo entry.
        ///
        /// A type that holds no text (a rule, an image) is refused with
        /// [`ModelError::AtomBlock`] for a block that holds some.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownBlock`] for an index past the last block, [`ModelError::Schema`] for a
        /// type the schema refuses, and the store's error.
        fn set_block_type(&mut self, block: usize, kind: impl Into<Block>) -> Result<()> {
            let work = self.retype_plan(block, kind.into())?;
            if work.is_empty() {
                return Ok(());
            }
            let markers: Vec<(ObjectId, Block)> = work
                .into_iter()
                .map(|(index, block)| {
                    let pos = self.cache.block_info(index).range.start;
                    self.marker_at(pos).map(|m| (m, block))
                })
                .collect::<Result<_>>()?;
            self.record(|d| {
                for (marker, block) in &markers {
                    d.write_block(marker, block)?;
                }
                Ok(())
            })
        }
    }

    fn retype_plan(&self, block: usize, kind: Block) -> Result<Vec<(usize, Block)>> {
        self.validate_block(&kind)?;
        let info = self.block(block).ok_or(ModelError::UnknownBlock(block))?;
        if info.block == kind {
            return Ok(Vec::new());
        }
        if self.is_atom_block(&kind) && !info.text_range().is_empty() {
            return Err(ModelError::AtomBlock(block));
        }
        let mut old_prefix = info.block.parents.clone();
        old_prefix.push(info.block.type_name.clone());
        let mut new_prefix = kind.parents.clone();
        let holds_blocks = self
            .schema
            .block(&kind.type_name)
            .is_some_and(|spec| spec.can_be_parent && spec.content != BlockContent::Container);
        if holds_blocks {
            new_prefix.push(kind.type_name.clone());
        }
        let mut work = vec![(block, kind)];
        if old_prefix != new_prefix {
            for index in self.subtree(block) {
                let nested = self.cache.block_info(index).block;
                let mut moved = nested.clone();
                moved.parents = new_prefix
                    .iter()
                    .chain(&nested.parents[old_prefix.len()..])
                    .cloned()
                    .collect();
                self.validate_block(&moved)?;
                work.push((index, moved));
            }
        }
        Ok(work)
    }

    /// True when giving a block this type ([`crate::document::Edit::set_block`]) would
    /// leave a parent chain without its owner ([`crate::model::validate`]), which
    /// carrying the subtree along cannot prevent in two cases:
    ///
    /// - `kind` itself names an owner that is not there (a nested list
    ///   item asked for where no item stands above);
    /// - the block is not an owner but stands *inside* one, and leaving it
    ///   cuts the owner's run in two: the blocks after it still name the
    ///   owner and no longer follow it.
    ///
    /// Also true when the schema refuses `kind` or the block is unknown.
    /// The model does not refuse such a write (a caller may be part-way
    /// through a larger edit); a caller that is not asks first.
    pub fn set_block_type_orphans(&self, block: usize, kind: &Block) -> bool {
        let Ok(work) = self.retype_plan(block, kind.clone()) else {
            return true;
        };
        let Some((_, last)) = work.last() else {
            return false;
        };
        let before = block.checked_sub(1).map(|i| self.cache.block_info(i).block);
        if crate::model::validate::orphaned_level(&self.schema, before.as_ref(), kind).is_some() {
            return true;
        }
        let after = self.subtree(block).end;
        let last = if work.len() == 1 && after > block + 1 {
            self.cache.block_info(after - 1).block
        } else {
            last.clone()
        };
        self.block(after).is_some_and(|next| {
            crate::model::validate::orphaned_level(&self.schema, Some(&last), &next.block).is_some()
        })
    }

    pub(crate) fn marker_at(&self, pos: usize) -> Result<ObjectId> {
        match self.store.element_at(pos) {
            Some((Element::Block(id), _)) => Ok(id),
            _ => Err(ModelError::NotABlock(pos)),
        }
    }

    pub(crate) fn write_block(&mut self, marker: &ObjectId, block: &Block) -> Result<()> {
        let Value::Map(current) = self.store.hydrate(marker)? else {
            return Err(ModelError::NotABlock(0));
        };
        let existing = Block::from_map(&current);
        let maps_before = self.step_maps.len();
        let (old_wrappers, old_own) = self.marker_tokens(&existing);
        let (new_wrappers, new_own) = self.marker_tokens(block);
        if existing.type_name != block.type_name {
            self.p_put(marker, "type", Scalar::Str(block.type_name.clone()))?;
        }
        let wanted = block.to_map();
        if existing.parents != block.parents
            || !matches!(current.get("parents"), Some(Value::List(_)))
        {
            self.put_value(marker, "parents", wanted.get("parents").expect("built"))?;
        }
        match self.store.get(marker, At::Key("attrs")) {
            Some(Entry::Object(attrs, Kind::Map)) => {
                for key in existing.attrs.keys() {
                    if !block.attrs.contains_key(key) {
                        self.p_delete_key(&attrs, key)?;
                    }
                }
                for (key, value) in &block.attrs {
                    if existing.attrs.get(key) != Some(value) {
                        self.p_put(&attrs, key, value.to_scalar())?;
                    }
                }
            }
            _ => self.put_value(marker, "attrs", wanted.get("attrs").expect("built"))?,
        }
        let at = self.step_maps[maps_before..]
            .iter()
            .flatten()
            .map(|touched| touched.old.0)
            .next();
        self.step_maps.truncate(maps_before);
        if let Some(m) = at {
            let mut touch = |range: (usize, usize)| {
                self.step_maps.push(Some(crate::model::undo::Touched {
                    old: range,
                    new: range,
                    replace: false,
                    outside: false,
                    field: 0,
                }))
            };
            if old_wrappers != new_wrappers {
                touch((m, m));
            }
            if old_own != new_own {
                touch((m, m + 1));
            }
        }
        Ok(())
    }

    fn marker_tokens(&self, block: &Block) -> (MarkerTokens, MarkerTokens) {
        let item = self
            .schema
            .block(&block.type_name)
            .is_some_and(|spec| spec.is_list_item());
        let (cell, rest): (BTreeMap<_, _>, BTreeMap<_, _>) = block
            .attrs
            .clone()
            .into_iter()
            .partition(|(key, _)| crate::model::tables::is_cell_attr(key));
        let (item_attrs, own_attrs) = if item {
            (rest, BTreeMap::new())
        } else {
            (BTreeMap::new(), rest)
        };
        let wrappers = MarkerTokens {
            names: block
                .parents
                .iter()
                .cloned()
                .chain(item.then(|| block.type_name.clone()))
                .collect(),
            attrs: item_attrs.into_iter().chain(cell).collect(),
        };
        let own = MarkerTokens {
            names: vec![if item {
                self.schema.default_block_name().to_owned()
            } else {
                block.type_name.clone()
            }],
            attrs: own_attrs,
        };
        (wrappers, own)
    }

    pub(crate) fn put_value(&mut self, obj: &ObjectId, key: &str, value: &Value) -> Result<()> {
        match value {
            Value::Scalar(s) => self.p_put(obj, key, s.clone()),
            other => self.p_put_object(obj, key, other).map(|_| ()),
        }
    }
}

fn first_block_chain(schema: &crate::model::Schema, mut block: Block) -> Block {
    if let Some(level) = block
        .parents
        .iter()
        .position(|name| !crate::model::validate::is_container(schema, name))
    {
        block.parents.truncate(level);
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closed_constructors_name_the_built_in_blocks() {
        let cases = [
            (BlockType::Paragraph, Block::new(builtin::PARAGRAPH)),
            (
                BlockType::Heading { level: 3 },
                Block::new(builtin::HEADING).with_attr("level", 3_u8),
            ),
            (BlockType::bullet(0), Block::new(builtin::BULLET_ITEM)),
            (
                BlockType::ordered(2),
                Block::new(builtin::ORDERED_ITEM)
                    .with_parents([builtin::ORDERED_ITEM, builtin::ORDERED_ITEM]),
            ),
            (
                BlockType::Blockquote,
                Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE),
            ),
            (BlockType::CodeBlock, Block::new(builtin::CODE_BLOCK)),
        ];
        for (kind, expected) in cases {
            let block = Block::from(&kind);
            assert_eq!(block, expected, "{kind:?}");
            let map = block.to_map();
            assert_eq!(Block::from_map(&map), block);
        }
    }

    #[test]
    fn nested_items_keep_mixed_parents_in_the_open_form() {
        let schema = crate::model::Schema::builtin();
        let block = Block::new(builtin::ORDERED_ITEM).within(builtin::BULLET_ITEM);
        assert_eq!(schema.list_depth(&block), 1);
        assert_eq!(block.parent(), Some(builtin::BULLET_ITEM));
        let quoted_item = Block::new(builtin::BULLET_ITEM).within(builtin::BLOCKQUOTE);
        assert_eq!(schema.list_depth(&quoted_item), 0);
        assert_eq!(quoted_item.parent(), Some(builtin::BLOCKQUOTE));
    }
}
