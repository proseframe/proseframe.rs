//! Inline containers: inline nodes that hold text and other inline nodes
//! (a footnote whose text is inline, a mention with an editable
//! qualifier, a group of references).
//!
//! An instance is four things, and the first three are an atom's three
//! ([`crate::model::atoms`]) applied to two characters:
//!
//! 1. two **boundary tokens** in the text, an *open* and a *close*, each
//!    one [`SENTINEL`](crate::model::atoms::SENTINEL) character (U+FFFC),
//!    with the content between them.
//!    The content is ordinary text of the block: positions inside the
//!    node are text positions, and an instance adds exactly two of them,
//!    as a ProseMirror inline node's `nodeSize` is its content plus two;
//! 2. the instance's mark `<family>:<id>` on **each token alone**, of a
//!    family the schema declares
//!    [`MarkSpec::inline_container`](crate::model::MarkSpec::inline_container)
//!    ([`Schema::add_inline`](crate::model::Schema::add_inline)). The mark's value is the token's
//!    [role](TokenRole), `"open"` or `"close"`, where an atom's is
//!    `true`. The content does not carry the mark: membership is being
//!    between the tokens, which a sequence CRDT keeps under concurrent
//!    inserts;
//! 3. a side object of the same name holding the node's **attributes**,
//!    one key each, checked against its
//!    [`InlineSpec`], so two replicas
//!    that set two keys at once keep both (the semantics instanced
//!    containers' attributes have, [`crate::model::containers`]);
//! 4. its spec, with the **content expression** that says which children
//!    a node may hold ([`crate::model::content`]), checked on local edits
//!    (below, "Content").
//!
//! Nothing new is asked of a store: tokens are text, roles are string
//! mark values on one position under
//! [`Expansion::None`](crate::model::Expansion::None), attributes are
//! a map. Each is a shape the store contract already carries
//! (`docs/tickets/proseframe-inline-containers.md`, "Adapter cost").
//!
//! ```
//! # use std::collections::BTreeMap;
//! # use proseframe::model::{AttrKind, AttrSpec, AttrValue, Document, InlineSpec, Schema};
//! let mut schema = Schema::builtin();
//! schema
//!     .add_inline(InlineSpec::container("footnote").attr(AttrSpec::new("label", AttrKind::Str)))
//!     .unwrap();
//! let mut doc = Document::in_memory_with_schema(schema);
//! doc.insert(1, "See the note.").unwrap();
//! // Wrap `the note` (positions 5..13) in a footnote.
//! let attrs = BTreeMap::from([("label".to_owned(), AttrValue::from("1"))]);
//! let id = doc.wrap_inline(5..13, "footnote", &attrs).unwrap();
//!
//! let node = doc.inline(&id).unwrap();
//! assert_eq!((node.open, node.close), (5, 14));
//! assert_eq!(doc.inline_at(9), vec![node.clone()]);
//! assert_eq!(doc.inline_attrs(&id)["label"], AttrValue::from("1"));
//! assert!(doc.inline_problems().is_empty());
//! // One undo entry takes the tokens, their marks and the attributes away.
//! doc.undo().unwrap();
//! assert!(doc.inline(&id).is_none());
//! ```
//!
//! # The derived tree
//!
//! The tree is **derived per block, at read time, by matching tokens**,
//! as a table's grid is derived from its cells
//! ([`crate::model::tablemap`]), and never written back. The block's
//! claimed tokens are read in order with a stack:
//!
//! - an open pushes its instance;
//! - a close whose instance is on top of the stack pops it and makes a
//!   node;
//! - a close whose instance is deeper in the stack makes that node too,
//!   and every instance above it on the stack is **broken**: two
//!   instances crossed, and the one opened **first** wins, as an HTML
//!   tree builder's "first opened wins". The rule is deterministic, so
//!   every replica reads the same tree;
//! - a close whose instance is not on the stack, and an open still on the
//!   stack at the end of the block, are broken too.
//!
//! The nodes that pair are properly nested by construction. A node's
//! parent is the innermost node that holds it.
//!
//! # Token claims
//!
//! A mark's boundary does not survive an insert made concurrently at it:
//! on Automerge a peer's insert at a token's edge can be ordered inside
//! the token's mark (`SCHEMA.md` §10c, the atoms' case). So each
//! `(instance, role)` **claims** one sentinel under its mark with that
//! role, in the span cache's one claim pass with the atoms: fewest
//! candidates first, and no position goes to two claimants
//! ([`crate::model::spans`]). The runs every reader sees are cut down to
//! the claim, so a stretched mark over ordinary text reads as nothing,
//! and over another atom's or token's sentinel loses it to that owner. A
//! second sentinel under one instance's mark with one role is therefore
//! never a second token: the claim has already chosen one, and the other
//! reads as the plain character it is, as an atom's does.
//!
//! # Broken tokens
//!
//! A merge can leave a token that does not pair: a peer deleted its
//! partner, two peers wrapped crossing ranges, a peer's Enter split a
//! node across two blocks. Such a shape is **read, not repaired by
//! writing**, as a dangling annotation is ([`crate::model::annotations`])
//! and an instanced container cut in two is:
//!
//! - a broken token still occupies its position, and reads as no node
//!   ([`Contents::inline_token_at`](crate::model::Contents::inline_token_at) says it is not
//!   paired);
//! - the content of a broken instance reads as ordinary content of its
//!   parent. Atoms inside stay atoms, and nodes inside that pair stay
//!   nodes;
//! - [`Contents::inline_problems`](crate::model::Contents::inline_problems)
//!   reports every broken instance with its attributes, and an instance
//!   whose tokens are both gone
//!   (**dangling**) while its attributes stay, as a dangling atom is
//!   reported;
//! - the host decides, with [`InlineWriter::repair`](crate::document::InlineWriter::repair)
//!   ([`InlineRepair::Restore`], [`InlineRepair::Unwrap`] or
//!   [`InlineRepair::Remove`]), as one undo entry.
//!
//! No repair is written after a merge. Every shape a document's merge
//! repair writes is one that cannot be read at all; a broken token
//! can be.
//!
//! # Content
//!
//! A type with a content expression ([`InlineSpec::content`]) is checked
//! on **local edits only**, never on read, as ProseMirror's steps check
//! the nodes whose children they change:
//!
//! - [`crate::document::Edit::insert`], [`crate::document::Edit::replace`],
//!   [`crate::document::Edit::delete`], [`crate::document::Edit::insert_atom`],
//!   [`crate::document::Edit::insert_inline`] and
//!   [`crate::document::Edit::wrap_inline`] refuse, with
//!   [`ModelError::InlineContent`], an edit that would leave the innermost
//!   node holding it with children its expression refuses, and a new node
//!   whose own content its expression refuses. Text typed inside an
//!   existing stretch of text never changes the children, so it is never
//!   refused;
//! - [`Contents::fit_inline_deletion`](crate::model::Contents::fit_inline_deletion) is ProseMirror's `deleteRange`
//!   for a deletion the check would refuse: when the deletion covers a
//!   node's whole content and the node's type says
//!   [`WhenEmpty::Remove`], it widens to the node, and asks the parent
//!   in turn. The engine's deletions go through it;
//! - a node whose content is already refused (only a merge, or an edit
//!   made below this layer, leaves that) is **read** as it is,
//!   reported by [`Contents::inline_problems`](crate::model::Contents::inline_problems) as
//!   [`InlineFault::Content`], and edits inside it are not refused, so it
//!   can be put right;
//! - the repairs ([`InlineWriter::repair`](crate::document::InlineWriter::repair)) are the host's decision and
//!   are not checked.
//!
//! The children the check reads are [`Contents::inline_children`](crate::model::Contents::inline_children)'s with
//! each line break outside a code block its own child (`hard-break`), and
//! text on both sides of a token that pairs with nothing one stretch.
//!
//! # Marks
//!
//! A node whose type is not an [atom](InlineSpec::atom) never carries a
//! formatting mark: its tokens carry none, as a ProseMirror inline node
//! with content takes no mark from `addMark`
//! (`prosemirror-transform` `src/mark_step.ts:30-38`), and the text it
//! holds carries marks as any text does. An atom type's node carries a
//! mark on its two tokens, which is the node carrying it.
//!
//! - [`Edit::format`](crate::document::Edit::format) applies a mark only where it may stand: not on
//!   the tokens of a node that is not an atom, and not inside a node whose
//!   type does not allow the mark ([`InlineSpec::marks`]), atoms and
//!   nested nodes included;
//! - a token is made with no formatting, whatever its neighbors' marks
//!   would give an insertion there.
//!
//! # Undo
//!
//! Nothing new: inserting a node records the text, the two role marks
//! and the side object as one entry, as [`crate::document::Edit::insert_atom`] does;
//! a deletion captures each token with its role, so an undone deletion
//! brings the same instance back. An undo that brings a token back over a
//! peer's edit can leave a broken pair, which is read as above.
//!
//! # Other tools reading the document
//!
//! A reader that does not know the family (the Automerge ProseMirror
//! bridge, a plain-text export) sees two U+FFFC characters with an
//! unknown mark on each: the object character it already skips, so the
//! node's content reads as plain text in place. The attributes are the
//! side object of the mark's name.
//!
//! On the clipboard ([`crate::engine::clipboard`]) another application
//! reads a node as a `<span data-inline>` around its content and as its
//! content on the plain-text clipboard, unless the family's codec gives
//! it text of its own ([`crate::engine::InstanceCodec::inline_text`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::store::{Map, ObjectId, Scalar, Value};

use crate::model::atoms::SENTINEL_STR;
use crate::model::content::{HARD_BREAK, TEXT};
use crate::model::document::Document;
use crate::model::error::{ModelError, Result};
pub use crate::model::instances::TokenRole;
use crate::model::instances::{InstanceId, InstanceKind, Payload};
use crate::model::range::Range;
use crate::model::schema::{AttrValue, InlineSpec, WhenEmpty};
use crate::model::spans::{AtomClaims, Piece, SpanCache};
use crate::model::undo::Touched;

const PAIR: &str = "\u{fffc}\u{fffc}";

/// One inline container node where it stands: an instance whose tokens
/// pair in the derived tree ([module docs](self)).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineRef {
    /// The instance; its family is the node's type.
    pub id: InstanceId,
    /// The position of its open token.
    pub open: usize,
    /// The position of its close token.
    pub close: usize,
    /// How many nodes hold it: 0 directly in its block.
    pub depth: usize,
    /// The node that holds it, if one does.
    pub parent: Option<InstanceId>,
    /// The index of the block it stands in.
    pub block: usize,
}

impl InlineRef {
    /// The node's type: its instance's family.
    pub fn family(&self) -> &str {
        self.id.family()
    }

    /// Its positions, open token through close token.
    pub fn range(&self) -> Range {
        Range::new(self.open, self.close + 1)
    }

    /// The positions of its content, between the tokens.
    pub fn content(&self) -> Range {
        Range::new(self.open + 1, self.close)
    }

    /// True when a caret at `pos` stands inside the node: after its open
    /// token and up to its close token.
    pub fn holds(&self, pos: usize) -> bool {
        self.open < pos && pos <= self.close
    }
}

/// One child of an inline container node, in order
/// ([`Contents::inline_children`](crate::model::Contents::inline_children)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineChild {
    /// A stretch of text: every position in it is an ordinary character
    /// (a broken token ends a stretch and is no child of its own).
    Text(Range),
    /// An inline atom.
    Atom {
        /// The atom.
        id: InstanceId,
        /// Its sentinel's position.
        pos: usize,
    },
    /// A nested node.
    Inline(InlineRef),
}

/// A claimed token at one position ([`Contents::inline_token_at`](crate::model::Contents::inline_token_at)).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineToken {
    /// The instance it is a token of.
    pub id: InstanceId,
    /// Its role.
    pub role: TokenRole,
    /// Its position.
    pub pos: usize,
    /// True when it pairs with its partner in the derived tree; a broken
    /// token answers `false` ([module docs](self), "Broken tokens").
    pub paired: bool,
}

/// Why an instance is not a node, or not one its type allows
/// ([`InlineProblem`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum InlineFault {
    /// Both tokens are gone and the attributes are left: what a deletion
    /// of the whole node leaves, as a dangling atom is.
    Dangling,
    /// The open token stands and the close is gone.
    Unclosed,
    /// The close token stands and the open is gone.
    Unopened,
    /// Both stand in one block, in order, but the node crossed another
    /// that opened first and won ([module docs](self), "The derived
    /// tree").
    Crossing,
    /// Both stand in one block, the close before the open.
    Reversed,
    /// The two stand in different blocks: a split of the block between
    /// them, which only a merge leaves.
    Spanning,
    /// The node is whole, but its children are ones its type's content
    /// expression refuses ([`InlineSpec::content`]): what a merge of two
    /// edits each allowed alone can leave (one replica deletes a
    /// member's reference atom while another deletes its text). It is
    /// read as the node it is.
    Content,
}

/// An instance the derived tree does not read as a node, with what is
/// left of it ([`Contents::inline_problems`](crate::model::Contents::inline_problems)).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineProblem {
    /// The instance.
    pub id: InstanceId,
    /// Why it is not a node.
    pub fault: InlineFault,
    /// Where its open token stands, if it does.
    pub open: Option<usize>,
    /// Where its close token stands, if it does.
    pub close: Option<usize>,
    /// Its attributes, as [`Contents::inline_attrs`](crate::model::Contents::inline_attrs) reads them.
    pub attrs: BTreeMap<String, AttrValue>,
}

/// What [`InlineWriter::repair`](crate::document::InlineWriter::repair) does with an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InlineRepair {
    /// Make it a node again where it stands. When its open token stands,
    /// the node is closed at the end of the open's parent (the innermost
    /// node holding it, else the block), and a close that stands
    /// elsewhere goes; otherwise it is opened at the start of the close's
    /// parent. A node already whole is left alone. A dangling instance
    /// has nowhere to stand, and is refused.
    Restore,
    /// Take the node away and keep what it held: its tokens and its
    /// attributes go, its content stays in place as its parent's. What
    /// [`InlineWriter::unwrap`](crate::document::InlineWriter::unwrap) does.
    Unwrap,
    /// Take the node away with what it held: the content
    /// [`Self::Restore`] would give it goes with the tokens and the
    /// attributes, and so do the atoms and nodes inside it, attributes
    /// and all. A dangling instance loses its attributes. What
    /// [`InlineWriter::remove`](crate::document::InlineWriter::remove) does.
    Remove,
}

/// The content of a new inline container node
/// ([`Edit::insert_inline`](crate::document::Edit::insert_inline)): its children, in order.
///
/// ```
/// # use std::collections::BTreeMap;
/// # use proseframe::model::{InlineFragment, Payload};
/// // A reference atom with a locator after it.
/// let member = InlineFragment::new()
///     .atom("reference", Payload::new().with("text", "Smith"))
///     .text(", p. 41");
/// let group = InlineFragment::new().text("see ").inline("member", BTreeMap::new(), member);
/// assert_eq!(group.items().len(), 2);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineFragment {
    items: Vec<InlineItem>,
}

/// One child of an [`InlineFragment`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InlineItem {
    /// Text, as [`crate::document::Edit::insert`] writes it (a `\n` outside a code
    /// block is a line break).
    Text(String),
    /// An inline atom of an [atomic](crate::model::MarkSpec::atomic)
    /// family, with its metadata.
    Atom {
        /// Its family.
        family: String,
        /// Its metadata.
        meta: Payload,
    },
    /// A nested inline container node.
    Inline {
        /// Its type.
        family: String,
        /// Its attributes.
        attrs: BTreeMap<String, AttrValue>,
        /// What it holds.
        content: InlineFragment,
        /// The instance id it is to keep, when it has one: the node gets
        /// it when no token of that instance stands in the document (a
        /// node cut and pasted back, or pasted into another document),
        /// and a fresh one when one does, so an insertion never makes two
        /// nodes that are one (TipTap `UniqueID`'s rule). `None` mints a
        /// fresh id.
        id: Option<String>,
    },
}

impl InlineFragment {
    /// No children.
    pub fn new() -> InlineFragment {
        InlineFragment::default()
    }

    /// Add text after what is there.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> InlineFragment {
        self.items.push(InlineItem::Text(text.into()));
        self
    }

    /// Add an inline atom after what is there.
    #[must_use]
    pub fn atom(mut self, family: impl Into<String>, meta: Payload) -> InlineFragment {
        self.items.push(InlineItem::Atom {
            family: family.into(),
            meta,
        });
        self
    }

    /// Add a nested inline container node after what is there.
    #[must_use]
    pub fn inline(
        mut self,
        family: impl Into<String>,
        attrs: BTreeMap<String, AttrValue>,
        content: InlineFragment,
    ) -> InlineFragment {
        self.items.push(InlineItem::Inline {
            family: family.into(),
            attrs,
            content,
            id: None,
        });
        self
    }

    /// Add a nested inline container node that keeps the instance id `id`
    /// where it is free ([`InlineItem::Inline`]).
    #[must_use]
    pub fn inline_with_id(
        mut self,
        id: impl Into<String>,
        family: impl Into<String>,
        attrs: BTreeMap<String, AttrValue>,
        content: InlineFragment,
    ) -> InlineFragment {
        self.items.push(InlineItem::Inline {
            family: family.into(),
            attrs,
            content,
            id: Some(id.into()),
        });
        self
    }

    /// Add `item` after what is there.
    #[must_use]
    pub fn item(mut self, item: InlineItem) -> InlineFragment {
        self.items.push(item);
        self
    }

    /// The children, in order.
    pub fn items(&self) -> &[InlineItem] {
        &self.items
    }

    /// How many positions the children take: a character each, an atom
    /// one, a node its content and two.
    pub fn len(&self) -> usize {
        self.items
            .iter()
            .map(|item| match item {
                InlineItem::Text(text) => text.chars().count(),
                InlineItem::Atom { .. } => 1,
                InlineItem::Inline { content, .. } => content.len() + 2,
            })
            .sum()
    }

    /// True when there are no children.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

struct ContentEdit<'a> {
    deleted: &'a [Range],
    at: usize,
    insert: &'a [String],
}

impl ContentEdit<'_> {
    fn deletes(&self, pos: usize) -> bool {
        self.deleted.iter().any(|range| range.contains(pos))
    }
}

fn push_type(out: &mut Vec<String>, ty: &str) {
    if ty == TEXT && out.last().is_some_and(|last| last == TEXT) {
        return;
    }
    out.push(ty.to_owned());
}

fn text_types(text: &str, code: bool, out: &mut Vec<String>) {
    for c in text.chars() {
        push_type(out, if c == '\n' && !code { HARD_BREAK } else { TEXT });
    }
}

fn content_types(
    cache: &SpanCache,
    schema: &crate::model::schema::Schema,
    span: Range,
    edit: Option<&ContentEdit<'_>>,
) -> Vec<String> {
    let trees = cache.inline_trees();
    let claims = cache.claims();
    let block = cache.block_info(cache.block_index_at(span.start));
    let code = schema
        .block(&block.block.type_name)
        .is_some_and(|spec| spec.code_like);
    let text: Vec<char> = cache
        .slice(span)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Text(run) => Some(run.text),
            Piece::Block(_) => None,
        })
        .flat_map(|text| text.chars().collect::<Vec<_>>())
        .collect();
    let first = span.start;
    let deleted = |pos: usize| edit.is_some_and(|e| e.deletes(pos));
    let mut out: Vec<String> = Vec::new();
    let mut inserted = edit.is_none();
    let mut pos = span.start;
    loop {
        if let Some(edit) = edit
            && !inserted
            && pos >= edit.at
        {
            for ty in edit.insert {
                push_type(&mut out, ty);
            }
            inserted = true;
        }
        if pos >= span.end {
            return out;
        }
        if deleted(pos) {
            pos += 1;
            continue;
        }
        match claims.at(pos) {
            Some((id, kind)) if kind.is_atomic() => push_type(&mut out, id.family()),
            Some((id, kind)) if kind.token() == Some(TokenRole::Open) && !trees.is_broken(pos) => {
                if let Some(node) = trees.node_opened_at(pos)
                    && &node.id == id
                    && !deleted(node.close)
                {
                    push_type(&mut out, id.family());
                    pos = node.close + 1;
                    continue;
                }
            }
            Some(_) => {}
            None => {
                let c = text.get(pos - first).copied().unwrap_or(' ');
                push_type(&mut out, if c == '\n' && !code { HARD_BREAK } else { TEXT });
            }
        }
        pos += 1;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub(crate) open: Option<usize>,
    pub(crate) close: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct BlockTree {
    nodes: Vec<InlineRef>,
    broken: BTreeSet<usize>,
}

impl BlockTree {
    pub(crate) fn derive(claimed: &BTreeMap<usize, (InstanceId, InstanceKind)>) -> BlockTree {
        let tokens = claimed
            .iter()
            .filter_map(|(off, (id, kind))| kind.token().map(|role| (*off, id, role)));
        let (mut nodes, broken) = pair_tokens(tokens);
        nodes.sort_by_key(|(_, open, _)| *open);
        let mut tree = BlockTree {
            nodes: Vec::with_capacity(nodes.len()),
            broken: broken.into_iter().collect(),
        };
        let mut open: Vec<(&InstanceId, usize)> = Vec::new();
        for (id, start, end) in nodes {
            while open.last().is_some_and(|(_, close)| *close < start) {
                open.pop();
            }
            tree.nodes.push(InlineRef {
                id: id.clone(),
                open: start,
                close: end,
                depth: open.len(),
                parent: open.last().map(|(parent, _)| (*parent).clone()),
                block: 0,
            });
            open.push((id, end));
        }
        tree
    }
}

pub(crate) fn pair_tokens<'a>(
    tokens: impl IntoIterator<Item = (usize, &'a InstanceId, TokenRole)>,
) -> (Vec<(&'a InstanceId, usize, usize)>, Vec<usize>) {
    let mut stack: Vec<(&InstanceId, usize)> = Vec::new();
    let mut nodes = Vec::new();
    let mut broken = Vec::new();
    for (pos, id, role) in tokens {
        match role {
            TokenRole::Open => {
                if stack.iter().any(|(open, _)| *open == id)
                    || nodes.iter().any(|(node, _, _)| *node == id)
                {
                    broken.push(pos);
                } else {
                    stack.push((id, pos));
                }
            }
            TokenRole::Close => match stack.iter().rposition(|(open, _)| *open == id) {
                Some(at) => {
                    for (_, open) in stack.drain(at + 1..) {
                        broken.push(open);
                    }
                    let (id, open) = stack.pop().expect("found at `at`");
                    nodes.push((id, open, pos));
                }
                None => broken.push(pos),
            },
        }
    }
    broken.extend(stack.into_iter().map(|(_, open)| open));
    broken.sort_unstable();
    (nodes, broken)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct InlineTrees<'a> {
    claims: AtomClaims<'a>,
    cache: &'a SpanCache,
}

impl<'a> InlineTrees<'a> {
    pub(crate) fn new(claims: AtomClaims<'a>, cache: &'a SpanCache) -> InlineTrees<'a> {
        InlineTrees { claims, cache }
    }

    fn tree(&self, b: usize) -> &'a BlockTree {
        SpanCache::block_tree(&self.claims, b)
    }

    fn placed(&self, b: usize, node: &InlineRef) -> InlineRef {
        let base = self.claims.base(b);
        InlineRef {
            open: node.open + base,
            close: node.close + base,
            block: b,
            ..node.clone()
        }
    }

    fn locate(&self, pos: usize) -> (usize, Option<usize>) {
        let b = self.cache.block_index_at(pos);
        let base = self.claims.base(b);
        (b, pos.checked_sub(base))
    }

    pub(crate) fn nodes(&self) -> Vec<InlineRef> {
        (0..self.claims.block_count())
            .flat_map(|b| self.block_nodes(b))
            .collect()
    }

    pub(crate) fn block_nodes(&self, b: usize) -> Vec<InlineRef> {
        self.tree(b)
            .nodes
            .iter()
            .map(|node| self.placed(b, node))
            .collect()
    }

    pub(crate) fn opened_in(&self, from: usize, to: usize) -> Vec<InlineRef> {
        let count = self.claims.block_count();
        if from >= to || count == 0 {
            return Vec::new();
        }
        let first = self.cache.block_index_at(from);
        let last = self.cache.block_index_at(to - 1).min(count - 1);
        let mut out = Vec::new();
        for b in first..=last {
            let base = self.claims.base(b);
            let nodes = &self.tree(b).nodes;
            let lo = nodes.partition_point(|node| node.open + base < from);
            let hi = nodes.partition_point(|node| node.open + base < to);
            out.extend(
                nodes[lo..hi.max(lo)]
                    .iter()
                    .map(|node| self.placed(b, node)),
            );
        }
        out
    }

    pub(crate) fn node(&self, id: &InstanceId) -> Option<InlineRef> {
        let open = self.tokens_of(id).open?;
        self.node_opened_at(open).filter(|node| &node.id == id)
    }

    pub(crate) fn node_opened_at(&self, pos: usize) -> Option<InlineRef> {
        let (b, off) = self.locate(pos);
        let off = off?;
        let nodes = &self.tree(b).nodes;
        let k = nodes.binary_search_by_key(&off, |node| node.open).ok()?;
        Some(self.placed(b, &nodes[k]))
    }

    pub(crate) fn tokens_of(&self, id: &InstanceId) -> Tokens {
        self.cache
            .claims_by_id()
            .tokens
            .get(id)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn instances(&self) -> impl Iterator<Item = &'a InstanceId> + 'a {
        self.cache.claims_by_id().tokens.keys()
    }

    pub(crate) fn is_broken(&self, pos: usize) -> bool {
        let (b, off) = self.locate(pos);
        off.is_some_and(|off| self.tree(b).broken.contains(&off))
    }

    pub(crate) fn around(&self, pos: usize) -> Vec<InlineRef> {
        let b = self.cache.block_index_at(pos.saturating_sub(1));
        let off = pos.saturating_sub(self.claims.base(b));
        let nodes = &self.tree(b).nodes;
        let end = nodes.partition_point(|node| node.open < off);
        let mut out = Vec::new();
        for node in nodes[..end].iter().rev() {
            if node.holds(off) {
                out.push(self.placed(b, node));
            } else if node.depth == 0 {
                break;
            }
        }
        out
    }

    fn parent_of(&self, pos: usize) -> Option<InlineRef> {
        let (b, off) = self.locate(pos);
        let off = off?;
        let nodes = &self.tree(b).nodes;
        let end = nodes.partition_point(|node| node.open < off);
        for node in nodes[..end].iter().rev() {
            if node.open < off && off < node.close {
                return Some(self.placed(b, node));
            }
            if node.depth == 0 {
                return None;
            }
        }
        None
    }

    pub(crate) fn within(&self, node: &InlineRef) -> Vec<InlineRef> {
        let b = node.block;
        let base = self.claims.base(b);
        let (open, close) = (node.open - base, node.close - base);
        let nodes = &self.tree(b).nodes;
        let from = nodes.partition_point(|n| n.open <= open);
        let to = nodes.partition_point(|n| n.open < close);
        nodes[from..to.max(from)]
            .iter()
            .map(|n| self.placed(b, n))
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
enum TokenEdit {
    Delete(usize),
    Insert(usize, TokenRole),
}

impl TokenEdit {
    fn pos(self) -> usize {
        match self {
            TokenEdit::Delete(pos) | TokenEdit::Insert(pos, _) => pos,
        }
    }
}

struct RestorePlan {
    edits: Vec<TokenEdit>,
    span: Range,
    stray: Option<usize>,
}

impl Document {
    fn check_inline_family(&self, family: &str) -> Result<()> {
        if self.schema.inline(family).is_none() {
            return Err(ModelError::NotAnInlineFamily(family.to_owned()));
        }
        Ok(())
    }

    fn inline_object(attrs: &BTreeMap<String, AttrValue>) -> Value {
        let map: Map = attrs
            .iter()
            .map(|(key, value)| (key.clone(), Value::Scalar(value.to_scalar())))
            .collect();
        Value::Map(map)
    }

    fn mark_token(&mut self, pos: usize, name: &str, role: TokenRole) -> Result<()> {
        let at = Range::new(pos, pos + 1);
        let inherited: Vec<String> = self
            .store
            .marks_at(pos)
            .into_iter()
            .filter(|(mark, value)| !mark.contains(':') && !value.is_null())
            .map(|(mark, _)| mark)
            .collect();
        for mark in &inherited {
            self.p_clear_stored_mark(at, mark)?;
        }
        self.p_mark(at, name, Some(Scalar::from(role.as_str())))
    }

    pub(crate) fn markable(&self, range: Range, name: &str) -> Vec<Range> {
        if range.is_empty() || !self.schema.has_inlines() {
            return vec![range];
        }
        let claims = self.cache.claims();
        let trees = self.cache.inline_trees();
        let mut denied: Vec<Range> = claims
            .tokens_in(range)
            .filter(|(_, id, _)| {
                self.schema
                    .inline(id.family())
                    .is_none_or(|spec| !spec.atom)
            })
            .map(|(pos, _, _)| Range::new(pos, pos + 1))
            .collect();
        let first = self.cache.block_index_at(range.start);
        let last = self.cache.block_index_at(range.end - 1);
        let touched = trees.around(range.start).into_iter().chain(
            (first..=last)
                .flat_map(|b| trees.block_nodes(b))
                .filter(|node| range.start <= node.open && node.open < range.end),
        );
        for node in touched {
            if self
                .schema
                .inline(node.family())
                .is_some_and(|spec| !spec.allows_mark(name))
            {
                denied.push(node.content());
            }
        }
        denied.sort_by_key(|r| r.start);
        let mut out = Vec::new();
        let mut at = range.start;
        for r in denied {
            if r.start > at {
                out.push(Range::new(at, r.start.min(range.end)));
            }
            at = at.max(r.end);
            if at >= range.end {
                break;
            }
        }
        if at < range.end {
            out.push(Range::new(at, range.end));
        }
        out.retain(|r| !r.is_empty());
        out
    }

    pub_for_internals_item! {
        /// Insert an empty inline container of type `family` at `pos`: its
        /// two tokens, their role marks and its attribute object, as one
        /// change and one undo entry. [`Self::insert_inline_with`] with no
        /// content.
        ///
        /// The two tokens are one insert, so a peer who inserts a node at the
        /// same place concurrently gets a whole pair of its own beside this
        /// one, never one token between this one's.
        ///
        /// # Errors
        ///
        /// As [`Self::insert_inline_with`]: among them
        /// [`ModelError::InlineContent`] for a type whose content expression
        /// refuses empty content (`(text* member)+`), which needs its content
        /// given.
        fn insert_inline(
            &mut self,
            pos: usize,
            family: &str,
            attrs: &BTreeMap<String, AttrValue>,
        ) -> Result<InstanceId> {
            self.insert_inline_with(pos, family, attrs, &InlineFragment::new())
        }
    }

    pub_for_internals_item! {
        /// Insert an inline container of type `family` at `pos` holding
        /// `content`: its tokens, their role marks, its attribute object and
        /// everything it holds (text, atoms, nested nodes, each with theirs),
        /// as one change and one undo entry.
        ///
        /// The node's two tokens go in first, as one insert, and the content
        /// between them after, so a peer's concurrent insert at `pos` can land
        /// beside the node but never between its tokens' halves of it.
        ///
        /// # Errors
        ///
        /// [`ModelError::NotAnInlineFamily`] for a type the schema does not
        /// declare (here or nested), [`ModelError::NotAnAtomFamily`] for an
        /// atom family it does not, [`ModelError::Schema`] for attributes a
        /// spec refuses (or a required one left out),
        /// [`ModelError::InlineContent`] when the node's parent does not take
        /// it at `pos` or a new node's content is refused by its type's
        /// expression ([module docs](self), "Content"),
        /// [`ModelError::InvalidPosition`] for a position that is not a text
        /// position, [`ModelError::AtomBlock`] in a block that holds no text,
        /// and the store's error.
        fn insert_inline_with(
            &mut self,
            pos: usize,
            family: &str,
            attrs: &BTreeMap<String, AttrValue>,
            content: &InlineFragment,
        ) -> Result<InstanceId> {
            self.check_pos(pos)?;
            self.check_text_allowed(pos.saturating_sub(1))?;
            let code = self
                .schema
                .block(&self.block_at(pos).block.type_name)
                .is_some_and(|spec| spec.code_like);
            self.check_new_inline(family, attrs, content, code)?;
            self.check_inline_edit(Range::new(pos, pos), &[family.to_owned()])?;
            self.record(|d| {
                let mut taken = BTreeSet::new();
                Ok(
                    d.p_insert_inline(pos, family, attrs, content, None, &mut taken)?
                        .0,
                )
            })
        }
    }

    pub_for_internals_item! {
        /// Insert `content` at `pos`: its text, atoms and nodes in order, as
        /// one change and one undo entry. A node that names an id keeps it
        /// where no token of that instance stands ([`InlineItem::Inline`]).
        /// Answers the position after what went in.
        ///
        /// The inline half of a paste: the engine fits what a clipboard holds
        /// into content its target takes, then writes it here.
        ///
        /// # Errors
        ///
        /// What [`Self::check_inline_fragment`] refuses, and the store's
        /// error.
        fn insert_inline_fragment(
            &mut self,
            pos: usize,
            content: &InlineFragment,
        ) -> Result<usize> {
            self.check_inline_fragment(pos, content)?;
            if content.is_empty() {
                return Ok(pos);
            }
            self.record(|d| {
                let mut taken = BTreeSet::new();
                d.p_insert_items(pos, content, &mut taken)
            })
        }
    }

    /// Whether `Self::insert_inline_fragment` would refuse `content` at
    /// `pos`, without writing anything: a position that is not a text
    /// position, a family the schema does not declare, attributes a spec
    /// refuses, a node whose content its type's expression refuses, or
    /// children the node holding `pos` does not take there ([module
    /// docs](self), "Content").
    ///
    /// # Errors
    ///
    /// As `Self::insert_inline_with`.
    pub fn check_inline_fragment(&self, pos: usize, content: &InlineFragment) -> Result<()> {
        self.check_pos(pos)?;
        if content.is_empty() {
            return Ok(());
        }
        self.check_text_allowed(pos.saturating_sub(1))?;
        let code = self
            .schema
            .block(&self.block_at(pos).block.type_name)
            .is_some_and(|spec| spec.code_like);
        let types = self.item_types(content, code)?;
        self.check_inline_edit(Range::new(pos, pos), &types)
    }

    fn item_types(&self, content: &InlineFragment, code: bool) -> Result<Vec<String>> {
        let mut types = Vec::new();
        for item in content.items() {
            match item {
                InlineItem::Text(text) => text_types(text, code, &mut types),
                InlineItem::Atom { family, .. } => {
                    if self.schema.atomic_mark(family).is_none() {
                        return Err(ModelError::NotAnAtomFamily(family.clone()));
                    }
                    push_type(&mut types, family);
                }
                InlineItem::Inline {
                    family,
                    attrs,
                    content,
                    ..
                } => {
                    self.check_new_inline(family, attrs, content, code)?;
                    push_type(&mut types, family);
                }
            }
        }
        Ok(types)
    }

    fn check_new_inline(
        &self,
        family: &str,
        attrs: &BTreeMap<String, AttrValue>,
        content: &InlineFragment,
        code: bool,
    ) -> Result<()> {
        self.check_inline_family(family)?;
        self.schema
            .validate_inline_attrs(family, attrs, true)
            .map_err(ModelError::Schema)?;
        let types = self.item_types(content, code)?;
        if let Some(expr) = self.content_expr(family)
            && !expr.matches(types.iter().map(String::as_str), &*self.schema)
        {
            return Err(ModelError::InlineContent {
                family: family.to_owned(),
                id: None,
            });
        }
        Ok(())
    }

    fn p_insert_inline(
        &mut self,
        pos: usize,
        family: &str,
        attrs: &BTreeMap<String, AttrValue>,
        content: &InlineFragment,
        keep: Option<&str>,
        taken: &mut BTreeSet<InstanceId>,
    ) -> Result<(InstanceId, usize)> {
        let id = keep
            .map(|keep| InstanceId::from_parts(family, keep))
            .filter(|id| {
                !taken.contains(id) && self.cache.inline_trees().tokens_of(id) == Tokens::default()
            })
            .unwrap_or_else(|| InstanceId::new(family));
        taken.insert(id.clone());
        let name = id.stored_name();
        self.p_insert_text(pos, PAIR)?;
        self.mark_token(pos, &name, TokenRole::Open)?;
        self.mark_token(pos + 1, &name, TokenRole::Close)?;
        let root = self.objects_root()?;
        self.p_put_object(&root, &name, &Self::inline_object(attrs))?;
        self.pending_object(&name);
        let at = self.p_insert_items(pos + 1, content, taken)?;
        debug_assert_eq!(at, pos + 1 + content.len());
        Ok((id, at + 1))
    }

    fn p_insert_items(
        &mut self,
        pos: usize,
        content: &InlineFragment,
        taken: &mut BTreeSet<InstanceId>,
    ) -> Result<usize> {
        let mut at = pos;
        for item in content.items() {
            match item {
                InlineItem::Text(text) => {
                    self.p_insert_text(at, text)?;
                    at += text.chars().count();
                }
                InlineItem::Atom { family, meta } => {
                    self.p_insert_atom(at, family, meta)?;
                    at += 1;
                }
                InlineItem::Inline {
                    family,
                    attrs,
                    content,
                    id,
                } => {
                    at = self
                        .p_insert_inline(at, family, attrs, content, id.as_deref(), taken)?
                        .1;
                }
            }
        }
        Ok(at)
    }

    fn content_expr(&self, family: &str) -> Option<&crate::model::content::ContentExpr> {
        self.schema.inline(family)?.content.as_ref()
    }

    fn may_be_empty(&self, family: &str) -> bool {
        self.content_expr(family)
            .is_none_or(|expr| expr.matches(std::iter::empty(), &*self.schema))
    }

    fn innermost_holding(trees: &InlineTrees<'_>, range: Range) -> Option<InlineRef> {
        trees
            .around(range.start)
            .into_iter()
            .find(|node| range.end <= node.close)
    }

    fn content_fits(
        &self,
        cache: &SpanCache,
        node: &InlineRef,
        edit: Option<&ContentEdit<'_>>,
    ) -> bool {
        let Some(expr) = self.content_expr(node.family()) else {
            return true;
        };
        let types = content_types(cache, &self.schema, node.content(), edit);
        expr.matches(types.iter().map(String::as_str), &*self.schema)
    }

    pub(crate) fn check_inline_edit(&self, range: Range, insert: &[String]) -> Result<()> {
        if !self.schema.has_content_rules() {
            return Ok(());
        }
        let trees = self.cache.inline_trees();
        let Some(parent) = Self::innermost_holding(&trees, range) else {
            return Ok(());
        };
        if self.content_expr(parent.family()).is_none()
            || !self.content_fits(&self.cache, &parent, None)
        {
            return Ok(());
        }
        let deleted = [range];
        let edit = ContentEdit {
            deleted: &deleted,
            at: range.start,
            insert,
        };
        if self.content_fits(&self.cache, &parent, Some(&edit)) {
            return Ok(());
        }
        Err(ModelError::InlineContent {
            family: parent.family().to_owned(),
            id: Some(parent.id),
        })
    }

    pub(crate) fn check_text_edit(&self, range: Range, text: &str) -> Result<()> {
        if !self.schema.has_content_rules() {
            return Ok(());
        }
        let code = self
            .schema
            .block(&self.block_at(range.start).block.type_name)
            .is_some_and(|spec| spec.code_like);
        let mut types = Vec::new();
        text_types(text, code, &mut types);
        self.check_inline_edit(range, &types)
    }

    /// Whether a child of type `ty` (`text`, `hard-break`, an atom family,
    /// an inline container type) may go in at the caret `pos`: whether
    /// the innermost node holding `pos` would still have content its
    /// expression takes (ProseMirror's `canReplaceWith(index, index,
    /// type)`). True outside every node, in a node whose type has no
    /// expression, and in one whose content is refused already
    /// ([module docs](self), "Content").
    pub fn inline_content_allows(&self, pos: usize, ty: &str) -> bool {
        self.check_inline_edit(Range::new(pos, pos), &[ty.to_owned()])
            .is_ok()
    }

    /// Whether a node's children are ones its type's content expression
    /// takes (true for a type with none). A node for which this is false
    /// is reported by [`Self::inline_problems`] as
    /// [`InlineFault::Content`].
    pub fn inline_content_valid(&self, node: &InlineRef) -> bool {
        self.content_fits(&self.cache, node, None)
    }

    /// The range a deletion of `range` should take so that no node's
    /// content is left refused by its type's expression: ProseMirror's
    /// `deleteRange` ([module docs](self), "Content"). `range` itself
    /// when the deletion leaves every node it touches with content its
    /// type takes. When it would not, and it covers the whole content of
    /// the innermost node holding it (open tokens of nodes inside aside),
    /// a node whose type says [`WhenEmpty::Remove`] is taken whole, and
    /// its parent asked in turn.
    ///
    /// A deletion that crosses a node's boundary is answered as it is:
    /// what such a deletion keeps is the engine's.
    ///
    /// # Errors
    ///
    /// [`ModelError::InlineContent`] when the deletion would leave a
    /// node's content refused and it cannot widen: it takes part of the
    /// content, or the type says [`WhenEmpty::Keep`].
    pub fn fit_inline_deletion(&self, range: impl Into<Range>) -> Result<Range> {
        let mut range = range.into();
        if !self.schema.has_content_rules() || range.is_empty() {
            return Ok(range);
        }
        let trees = self.cache.inline_trees();
        let crosses = |range: Range| {
            let first = self.cache.block_index_at(range.start);
            let last = self.cache.block_index_at(range.end - 1);
            (first..=last).any(|b| {
                trees
                    .block_nodes(b)
                    .iter()
                    .any(|node| range.contains(node.open) != range.contains(node.close))
            })
        };
        while let Some(parent) = Self::innermost_holding(&trees, range) {
            if crosses(range) {
                break;
            }
            let deleted = [range];
            let edit = ContentEdit {
                deleted: &deleted,
                at: range.start,
                insert: &[],
            };
            if !self.content_fits(&self.cache, &parent, None)
                || self.content_fits(&self.cache, &parent, Some(&edit))
            {
                break;
            }
            let removes = self
                .schema
                .inline(parent.family())
                .is_some_and(|spec: &InlineSpec| spec.when_empty == WhenEmpty::Remove);
            if !(removes && self.covers_content(&parent, range)) {
                return Err(ModelError::InlineContent {
                    family: parent.family().to_owned(),
                    id: Some(parent.id),
                });
            }
            range = parent.range();
        }
        Ok(range)
    }

    fn covers_content(&self, node: &InlineRef, range: Range) -> bool {
        let claims = self.cache.claims();
        let token = |pos: usize| {
            claims
                .at(pos)
                .is_some_and(|(_, kind)| kind.token().is_some())
        };
        (node.open + 1..range.start).all(token) && (range.end..node.close).all(token)
    }

    pub(crate) fn inline_deletion(&self, range: Range) -> Result<(Range, Vec<Range>)> {
        if range.is_empty() || !self.schema.has_inlines() {
            return Ok((range, vec![range]));
        }
        let range = self.fit_inline_deletion(range)?;
        let trees = self.cache.inline_trees();
        let first = self.cache.block_index_at(range.start);
        let last = self.cache.block_index_at(range.end - 1);
        let mut kept: Vec<usize> = Vec::new();
        let mut partial: Vec<InlineRef> = Vec::new();
        for b in first..=last {
            for node in trees.block_nodes(b) {
                let (open, close) = (range.contains(node.open), range.contains(node.close));
                if open != close {
                    kept.push(if open { node.open } else { node.close });
                    partial.push(node);
                }
            }
        }
        if partial.is_empty() {
            return Ok((range, vec![range]));
        }
        let mut pieces = without_positions(&[range], &kept);
        partial.sort_by_key(|node| std::cmp::Reverse(node.depth));
        let rules = self.schema.has_content_rules();
        for node in partial.iter().filter(|_| rules) {
            if self.content_expr(node.family()).is_none()
                || !self.content_fits(&self.cache, node, None)
            {
                continue;
            }
            let fits = |pieces: &[Range]| {
                let edit = ContentEdit {
                    deleted: pieces,
                    at: range.start,
                    insert: &[],
                };
                self.content_fits(&self.cache, node, Some(&edit))
            };
            if fits(&pieces) {
                continue;
            }
            let goes =
                |r: Range| (r.start..r.end).all(|pos| pieces.iter().any(|p| p.contains(pos)));
            let children: Vec<(Range, bool)> = self
                .inline_children(node)
                .into_iter()
                .filter_map(|child| match child {
                    InlineChild::Atom { pos, .. } => Some((Range::new(pos, pos + 1), false)),
                    InlineChild::Inline(child) => {
                        Some((child.range(), self.may_be_empty(child.family())))
                    }
                    InlineChild::Text(_) => None,
                })
                .filter(|(r, _)| goes(*r))
                .collect();
            let candidates: Vec<Range> = children.iter().map(|(r, _)| *r).collect();
            let kept_positions = |keep: &[Range]| -> Vec<usize> {
                keep.iter()
                    .flat_map(|r| {
                        let empties = children.iter().any(|(c, empty)| c == r && *empty);
                        if empties {
                            vec![r.start, r.end - 1]
                        } else {
                            (r.start..r.end).collect()
                        }
                    })
                    .collect()
            };
            let keep = fewest_kept(&candidates, |keep| {
                fits(&without_positions(&pieces, &kept_positions(keep)))
            })
            .ok_or_else(|| ModelError::InlineContent {
                family: node.family().to_owned(),
                id: Some(node.id.clone()),
            })?;
            pieces = without_positions(&pieces, &kept_positions(&keep));
        }
        if rules
            && let Some(parent) = Self::innermost_holding(&trees, range)
            && self.content_expr(parent.family()).is_some()
            && self.content_fits(&self.cache, &parent, None)
        {
            let edit = ContentEdit {
                deleted: &pieces,
                at: range.start,
                insert: &[],
            };
            if !self.content_fits(&self.cache, &parent, Some(&edit)) {
                return Err(ModelError::InlineContent {
                    family: parent.family().to_owned(),
                    id: Some(parent.id),
                });
            }
        }
        Ok((range, pieces))
    }

    pub(crate) fn inline_split_fits(&self, node: &InlineRef, pos: usize) -> bool {
        let Some(expr) = self.content_expr(node.family()) else {
            return true;
        };
        if !self.content_fits(&self.cache, node, None) {
            return true;
        }
        let code = self
            .schema
            .block(&self.block_at(node.open).block.type_name)
            .is_some_and(|spec| spec.code_like);
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for child in self.inline_children(node) {
            match child {
                InlineChild::Text(range) => {
                    let text = self.text_range(range);
                    let cut = pos.clamp(range.start, range.end) - range.start;
                    let (a, b): (String, String) = (
                        text.chars().take(cut).collect(),
                        text.chars().skip(cut).collect(),
                    );
                    text_types(&a, code, &mut before);
                    text_types(&b, code, &mut after);
                }
                InlineChild::Atom { id, pos: at } => {
                    let side = if at < pos { &mut before } else { &mut after };
                    push_type(side, id.family());
                }
                InlineChild::Inline(child) => {
                    if child.holds(pos) {
                        push_type(&mut before, child.family());
                        push_type(&mut after, child.family());
                    } else if child.close < pos {
                        push_type(&mut before, child.family());
                    } else {
                        push_type(&mut after, child.family());
                    }
                }
            }
        }
        let fits = |types: &[String]| expr.matches(types.iter().map(String::as_str), &*self.schema);
        fits(&before) && fits(&after)
    }

    pub(crate) fn take_inline_splits(&mut self) -> Vec<InstanceId> {
        let mut ids = std::mem::take(&mut self.inline_splits);
        ids.sort();
        ids.dedup();
        ids
    }

    pub(crate) fn check_inline_unwrap(&self, node: &InlineRef) -> Result<()> {
        if !self.schema.has_content_rules() {
            return Ok(());
        }
        let trees = self.cache.inline_trees();
        let Some(parent) = Self::innermost_holding(&trees, node.range()) else {
            return Ok(());
        };
        if self.content_expr(parent.family()).is_none()
            || !self.content_fits(&self.cache, &parent, None)
        {
            return Ok(());
        }
        let deleted = [
            Range::new(node.open, node.open + 1),
            Range::new(node.close, node.close + 1),
        ];
        let edit = ContentEdit {
            deleted: &deleted,
            at: node.open,
            insert: &[],
        };
        if self.content_fits(&self.cache, &parent, Some(&edit)) {
            return Ok(());
        }
        Err(ModelError::InlineContent {
            family: parent.family().to_owned(),
            id: Some(parent.id),
        })
    }

    pub(crate) fn separate_split_inline(
        &mut self,
        ids: &[InstanceId],
    ) -> Result<Vec<(InstanceId, InstanceId)>> {
        self.record(|d| d.p_separate_split_inline(ids))
    }

    fn p_separate_split_inline(
        &mut self,
        ids: &[InstanceId],
    ) -> Result<Vec<(InstanceId, InstanceId)>> {
        enum Write {
            Insert(String, TokenRole, usize),
            Rename {
                old: String,
                new: String,
                marks: usize,
            },
        }
        let trees = self.cache.inline_trees();
        let mut writes: Vec<(usize, usize, Write)> = Vec::new();
        let mut objects: Vec<(String, BTreeMap<String, AttrValue>)> = Vec::new();
        let mut node_marks: Vec<Vec<(String, Scalar)>> = Vec::new();
        let mut made = Vec::new();
        for id in ids {
            let tokens = trees.tokens_of(id);
            let (Some(open), Some(close)) = (tokens.open, tokens.close) else {
                continue;
            };
            let (first, last) = (
                self.cache.block_index_at(open),
                self.cache.block_index_at(close),
            );
            if first >= last || close < open {
                continue;
            }
            let attrs = self.inline_attrs(id);
            let marks = node_marks.len();
            node_marks.push(
                if self
                    .schema
                    .inline(id.family())
                    .is_some_and(|spec| spec.atom)
                {
                    self.store
                        .marks_at(open)
                        .into_iter()
                        .filter(|(mark, value)| !mark.contains(':') && !value.is_null())
                        .collect()
                } else {
                    Vec::new()
                },
            );
            let mut name = id.stored_name();
            let end_of = |b: usize| self.cache.block_start(b) + 1 + self.cache.block_parts(b).1;
            writes.push((
                end_of(first),
                open,
                Write::Insert(name.clone(), TokenRole::Close, marks),
            ));
            for b in first + 1..=last {
                if b < last && self.cache.is_atom(b, &self.schema) {
                    continue;
                }
                let fresh = InstanceId::new(id.family());
                let fresh_name = fresh.stored_name();
                made.push((id.clone(), fresh));
                objects.push((fresh_name.clone(), attrs.clone()));
                let start = self.cache.block_start(b) + 1;
                writes.push((
                    start,
                    usize::MAX - open,
                    Write::Insert(fresh_name.clone(), TokenRole::Open, marks),
                ));
                if b < last {
                    writes.push((
                        end_of(b),
                        open,
                        Write::Insert(fresh_name.clone(), TokenRole::Close, marks),
                    ));
                } else {
                    writes.push((
                        close,
                        0,
                        Write::Rename {
                            old: std::mem::take(&mut name),
                            new: fresh_name.clone(),
                            marks,
                        },
                    ));
                }
                name = fresh_name;
            }
        }
        if writes.is_empty() {
            return Ok(made);
        }
        writes.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (pos, _, write) in writes {
            let marks = match write {
                Write::Insert(name, role, marks) => {
                    self.p_insert_text(pos, SENTINEL_STR)?;
                    self.mark_token(pos, &name, role)?;
                    marks
                }
                Write::Rename { old, new, marks } => {
                    self.p_mark(Range::new(pos, pos + 1), &old, None)?;
                    self.mark_token(pos, &new, TokenRole::Close)?;
                    marks
                }
            };
            for (mark, value) in &node_marks[marks] {
                self.p_mark(Range::new(pos, pos + 1), mark, Some(value.clone()))?;
            }
        }
        for (name, attrs) in objects {
            let root = self.objects_root()?;
            self.p_put_object(&root, &name, &Self::inline_object(&attrs))?;
            self.pending_object(&name);
        }
        Ok(made)
    }

    pub_for_internals_item! {
        /// Wrap `range` in a new inline container of type `family`: a close
        /// token after it and an open token before it, their role marks and
        /// the attribute object, as one change and one undo entry. An empty
        /// range inserts an empty node ([`Self::insert_inline`]).
        ///
        /// The range must be text of one block, and must not cross a node: a
        /// node the range touches is either inside it whole or holds it
        /// whole. Broken tokens in it are read as they were.
        ///
        /// # Errors
        ///
        /// As [`Self::insert_inline`], [`ModelError::InvalidRange`] for a
        /// range past the end, [`ModelError::BadInlineEdit`] for one that
        /// covers a block marker or crosses a node, and
        /// [`ModelError::InlineContent`] when the new node's content (what
        /// the range holds) or its parent's would be refused by an
        /// expression.
        fn wrap_inline(
            &mut self,
            range: impl Into<Range>,
            family: &str,
            attrs: &BTreeMap<String, AttrValue>,
        ) -> Result<InstanceId> {
            let range = range.into();
            self.check_range(&range)?;
            if range.is_empty() {
                return self.insert_inline(range.start, family, attrs);
            }
            self.check_inline_family(family)?;
            self.schema
                .validate_inline_attrs(family, attrs, true)
                .map_err(ModelError::Schema)?;
            let block = self.cache.block_index_at(range.start);
            if self.cache.is_block_start(range.start)
                || self.cache.block_index_at(range.end - 1) != block
            {
                return Err(ModelError::BadInlineEdit(format!(
                    "{range} is not text of one block"
                )));
            }
            let trees = self.cache.inline_trees();
            if let Some(crossed) = trees.block_nodes(block).iter().find(|node| {
                let inside = range.start <= node.open && node.close < range.end;
                let holds = node.open < range.start && range.end <= node.close;
                let apart = node.close < range.start || range.end <= node.open;
                !(inside || holds || apart)
            }) {
                return Err(ModelError::BadInlineEdit(format!(
                    "{range} crosses the boundary of {}",
                    crossed.id
                )));
            }
            if let Some(expr) = self.content_expr(family) {
                let types = content_types(&self.cache, &self.schema, range, None);
                if !expr.matches(types.iter().map(String::as_str), &*self.schema) {
                    return Err(ModelError::InlineContent {
                        family: family.to_owned(),
                        id: None,
                    });
                }
            }
            self.check_inline_edit(range, &[family.to_owned()])?;
            let id = InstanceId::new(family);
            let name = id.stored_name();
            let object = Self::inline_object(attrs);
            self.record(|d| {
                d.p_insert_text(range.end, SENTINEL_STR)?;
                d.mark_token(range.end, &name, TokenRole::Close)?;
                d.p_insert_text(range.start, SENTINEL_STR)?;
                d.mark_token(range.start, &name, TokenRole::Open)?;
                let root = d.objects_root()?;
                d.p_put_object(&root, &name, &object)?;
                d.pending_object(&name);
                Ok(())
            })?;
            Ok(id)
        }
    }

    pub_for_internals_item! {
        /// Take a node away and keep its content: [`InlineRepair::Unwrap`].
        ///
        /// # Errors
        ///
        /// As [`Self::repair_inline`].
        fn unwrap_inline(&mut self, id: &InstanceId) -> Result<()> {
            self.repair_inline(id, InlineRepair::Unwrap)
        }
    }

    pub_for_internals_item! {
        /// Take a node away with its content: [`InlineRepair::Remove`].
        ///
        /// # Errors
        ///
        /// As [`Self::repair_inline`].
        fn remove_inline(&mut self, id: &InstanceId) -> Result<()> {
            self.repair_inline(id, InlineRepair::Remove)
        }
    }

    pub_for_internals_item! {
        /// Restore, unwrap or remove an inline container instance, whole or
        /// broken ([`InlineRepair`]), as one change and one undo entry. What
        /// a host does with what [`Self::inline_problems`] reports; unwrap and
        /// remove are also the ordinary way to take a whole node away.
        ///
        /// Each repair first takes the instance's mark off everything it
        /// stores, as [`Self::remove_atom`] does, so a mark a concurrent
        /// insert stretched over a neighbor cannot outlive the instance.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownInline`] for an id with no token and no
        /// attribute object, [`ModelError::BadInlineEdit`] for a restore of a
        /// dangling instance, and the store's error.
        fn repair_inline(&mut self, id: &InstanceId, how: InlineRepair) -> Result<()> {
            let trees = self.cache.inline_trees();
            let tokens = trees.tokens_of(id);
            let name = id.stored_name();
            let extent = self.cache.stored_extent(&name, &self.schema);
            let roots = self.object_roots_holding(&name);
            if tokens == Tokens::default() && extent.is_none() && roots.is_empty() {
                return Err(ModelError::UnknownInline(id.clone()));
            }
            match how {
                InlineRepair::Restore => {
                    if trees.node(id).is_some() {
                        return Ok(());
                    }
                    let plan = self.restore_plan(&trees, tokens).ok_or_else(|| {
                        ModelError::BadInlineEdit(format!("{id} has no token left to restore it from"))
                    })?;
                    self.record(|d| {
                        for edit in plan.edits {
                            match edit {
                                TokenEdit::Delete(pos) => d.p_delete(pos, 1)?,
                                TokenEdit::Insert(pos, role) => {
                                    d.p_insert_text(pos, SENTINEL_STR)?;
                                    d.mark_token(pos, &name, role)?;
                                }
                            }
                        }
                        Ok(())
                    })
                }
                InlineRepair::Unwrap => {
                    let mut deletions: Vec<usize> =
                        [tokens.open, tokens.close].into_iter().flatten().collect();
                    deletions.sort_unstable();
                    self.record(|d| {
                        if let Some(extent) = extent {
                            d.p_mark(extent, &name, None)?;
                        }
                        for pos in deletions.into_iter().rev() {
                            d.p_delete(pos, 1)?;
                        }
                        for root in &roots {
                            d.p_delete_key(root, &name)?;
                        }
                        d.pending_object(&name);
                        Ok(())
                    })
                }
                InlineRepair::Remove => {
                    let (span, stray) = match trees.node(id) {
                        Some(node) => (Some(node.range()), None),
                        None => match self.restore_plan(&trees, tokens) {
                            Some(plan) => (Some(plan.span), plan.stray),
                            None => (None, None),
                        },
                    };
                    let mut names = vec![name];
                    if let Some(span) = span {
                        names.extend(self.instances_within(&trees, id, span));
                    }
                    let takes: Vec<(String, Option<Range>, Vec<ObjectId>)> = names
                        .into_iter()
                        .map(|name| {
                            let extent = self.cache.stored_extent(&name, &self.schema);
                            let roots = self.object_roots_holding(&name);
                            (name, extent, roots)
                        })
                        .collect();
                    let mut deletions: Vec<Range> = span
                        .into_iter()
                        .chain(stray.map(|pos| Range::new(pos, pos + 1)))
                        .collect();
                    deletions.sort_by_key(|range| range.start);
                    self.record(|d| {
                        for (name, extent, _) in &takes {
                            if let Some(extent) = extent {
                                d.p_mark(*extent, name, None)?;
                            }
                        }
                        for range in deletions.into_iter().rev() {
                            d.p_delete(range.start, range.len())?;
                        }
                        for (name, _, roots) in &takes {
                            for root in roots {
                                d.p_delete_key(root, name)?;
                            }
                            d.pending_object(name);
                        }
                        Ok(())
                    })
                }
            }
        }
    }

    fn instances_within(
        &self,
        trees: &InlineTrees<'_>,
        id: &InstanceId,
        span: Range,
    ) -> Vec<String> {
        let claims = self.cache.claims();
        let mut out: Vec<String> = claims
            .atoms()
            .filter(|(pos, _)| span.contains(*pos))
            .map(|(_, atom)| atom.stored_name())
            .collect();
        for other in trees.instances() {
            if other == id {
                continue;
            }
            let tokens = trees.tokens_of(other);
            let mut stands = [tokens.open, tokens.close].into_iter().flatten();
            if stands.all(|pos| span.contains(pos)) {
                out.push(other.stored_name());
            }
        }
        out
    }

    fn restore_plan(&self, trees: &InlineTrees<'_>, tokens: Tokens) -> Option<RestorePlan> {
        if let Some(open) = tokens.open {
            let close_at = match trees.parent_of(open) {
                Some(parent) => parent.close,
                None => self.block_at(open).range.end,
            };
            let mut edits = vec![TokenEdit::Insert(close_at, TokenRole::Close)];
            if let Some(close) = tokens.close {
                edits.push(TokenEdit::Delete(close));
            }
            edits.sort_by_key(|edit| std::cmp::Reverse(edit.pos()));
            let span = Range::new(open, close_at);
            return Some(RestorePlan {
                edits,
                span,
                stray: tokens.close.filter(|close| !span.contains(*close)),
            });
        }
        let close = tokens.close?;
        let open_at = match trees.parent_of(close) {
            Some(parent) => parent.open + 1,
            None => self.block_at(close).range.start + 1,
        };
        Some(RestorePlan {
            edits: vec![TokenEdit::Insert(open_at, TokenRole::Open)],
            span: Range::new(open_at, close + 1),
            stray: None,
        })
    }

    /// An inline container's attributes: every one its spec declares, as
    /// stored or else at its default (one with neither is left out). A
    /// key the spec does not declare is read away. For a type the schema
    /// does not declare, the stored keys as they are. A broken or
    /// dangling instance's are read the same way.
    pub fn inline_attrs(&self, id: &InstanceId) -> BTreeMap<String, AttrValue> {
        let stored = self.object_scalars(&id.stored_name());
        let Some(spec) = self.schema.inline(id.family()) else {
            return stored;
        };
        spec.attrs
            .iter()
            .filter_map(|attr| {
                let value = stored.get(&attr.key).or(attr.default.as_ref())?;
                Some((attr.key.clone(), value.clone()))
            })
            .collect()
    }

    pub_for_internals_item! {
        /// Set some of an inline container's attributes, each key on its
        /// own, so a peer's concurrent change to another key survives the
        /// merge. A key not named is left as it is; one already holding the
        /// value is not written. Checked against the type's spec first.
        ///
        /// One change and one undo entry; for grouping it is a change to the
        /// node's open token, as ProseMirror's `setNodeMarkup` of an inline
        /// node is, so changes to one node in quick succession are one entry.
        /// An instance whose attribute object is gone (only a merge with a
        /// replica that removed it leaves that) has it made first.
        ///
        /// # Errors
        ///
        /// [`ModelError::UnknownInline`] for an id with no token and no
        /// attribute object, [`ModelError::Schema`] for attributes the spec
        /// refuses, and the store's error.
        fn set_inline_attrs(
            &mut self,
            id: &InstanceId,
            attrs: &BTreeMap<String, AttrValue>,
        ) -> Result<()> {
            let name = id.stored_name();
            let tokens = self.cache.inline_trees().tokens_of(id);
            let fresh = !self.has_object(&name);
            if fresh && tokens == Tokens::default() {
                return Err(ModelError::UnknownInline(id.clone()));
            }
            self.schema
                .validate_inline_attrs(id.family(), attrs, false)
                .map_err(ModelError::Schema)?;
            let stored = self.object_scalars(&name);
            let changed: Vec<(&String, &AttrValue)> = attrs
                .iter()
                .filter(|(key, value)| fresh || stored.get(*key) != Some(*value))
                .collect();
            if changed.is_empty() && !fresh {
                return Ok(());
            }
            self.record(|d| {
                if fresh {
                    let root = d.objects_root()?;
                    d.p_put_object(&root, &name, &Self::inline_object(attrs))?;
                } else {
                    let object = d.object_map_for_write(&name)?;
                    for (key, value) in &changed {
                        d.p_put(&object, key, value.to_scalar())?;
                    }
                }
                d.pending_object(&name);
                if let Some(open) = tokens.open {
                    d.step_maps.push(Some(Touched {
                        old: (open, open + 1),
                        new: (open, open + 1),
                        replace: false,
                        outside: false,
                        field: 0,
                    }));
                }
                Ok(())
            })
        }
    }

    /// Every inline container node of the document, in document order
    /// (by open token): the instances whose tokens pair.
    ///
    /// Read from the derived tree, which the span cache keeps per block
    /// with each block's part of the claims until that block's text
    /// changes, so asking again costs a copy.
    pub fn inline_nodes(&self) -> Vec<InlineRef> {
        self.cache.inline_trees().nodes()
    }

    /// The nodes whose open token is in `range`, in document order (by
    /// open token): with [`Self::inline_at`] at the range's start, every
    /// node a selection over `range` reaches into. Costs the blocks the
    /// range spans and the nodes found, not every node of the document.
    pub fn inline_nodes_in(&self, range: Range) -> Vec<InlineRef> {
        self.cache.inline_trees().opened_in(range.start, range.end)
    }

    /// The node an instance is, or `None` when its tokens do not pair (a
    /// broken or dangling instance, [`Self::inline_problems`]) or it does
    /// not exist.
    pub fn inline(&self, id: &InstanceId) -> Option<InlineRef> {
        self.cache.inline_trees().node(id)
    }

    /// The nodes a caret at `pos` stands inside, innermost first: those
    /// whose open token is before `pos` and whose close token is at or
    /// after it.
    pub fn inline_at(&self, pos: usize) -> Vec<InlineRef> {
        self.cache.inline_trees().around(pos)
    }

    /// The token claimed at `pos`, paired or not, or `None` when the
    /// character there is no token.
    pub fn inline_token_at(&self, pos: usize) -> Option<InlineToken> {
        let claims = self.cache.claims();
        let (id, kind) = claims.at(pos)?;
        let role = kind.token()?;
        Some(InlineToken {
            id: id.clone(),
            role,
            pos,
            paired: !self.cache.inline_trees().is_broken(pos),
        })
    }

    /// A node's children, in order: stretches of text, atoms and nested
    /// nodes. A broken token inside is no child: it ends the stretch of
    /// text it stands in, and its instance's content reads as this
    /// node's.
    pub fn inline_children(&self, node: &InlineRef) -> Vec<InlineChild> {
        let trees = self.cache.inline_trees();
        let claims = self.cache.claims();
        let mut children = trees
            .within(node)
            .into_iter()
            .filter(|child| child.parent.as_ref() == Some(&node.id) && child.block == node.block)
            .peekable();
        let mut out = Vec::new();
        let flush = |out: &mut Vec<InlineChild>, from: usize, to: usize| {
            if from < to {
                out.push(InlineChild::Text(Range::new(from, to)));
            }
        };
        let mut text_from = node.open + 1;
        let mut pos = node.open + 1;
        while pos < node.close {
            if let Some(child) = children.next_if(|child| child.open == pos) {
                flush(&mut out, text_from, pos);
                pos = child.close + 1;
                text_from = pos;
                out.push(InlineChild::Inline(child));
                continue;
            }
            match claims.at(pos) {
                Some((id, kind)) if kind.is_atomic() => {
                    flush(&mut out, text_from, pos);
                    out.push(InlineChild::Atom {
                        id: id.clone(),
                        pos,
                    });
                    text_from = pos + 1;
                }
                Some(_) => {
                    flush(&mut out, text_from, pos);
                    text_from = pos + 1;
                }
                None => {}
            }
            pos += 1;
        }
        flush(&mut out, text_from, node.close);
        out
    }

    /// Every instance the derived tree does not read as a node, with what
    /// is left of it: those whose tokens do not pair, and those with
    /// attributes and no token left (dangling); and every node whose
    /// children its type's content expression refuses
    /// ([`InlineFault::Content`]). In document order of their first
    /// token, dangling ones last, ties by id, so the order is the same on
    /// every replica.
    pub fn inline_problems(&self) -> Vec<InlineProblem> {
        self.inline_problems_from(&self.cache)
    }

    fn inline_problems_from(&self, cache: &SpanCache) -> Vec<InlineProblem> {
        let trees = cache.inline_trees();
        let mut ids: BTreeSet<InstanceId> = self
            .object_names()
            .into_iter()
            .filter_map(|name| {
                let (family, id) = self.schema.inline_instance(&name)?;
                Some(InstanceId::from_parts(family, id))
            })
            .collect();
        ids.extend(trees.instances().cloned());
        let mut out: Vec<InlineProblem> = ids
            .into_iter()
            .filter(|id| trees.node(id).is_none())
            .map(|id| {
                let tokens = trees.tokens_of(&id);
                let fault = fault_of(cache, tokens);
                InlineProblem {
                    attrs: self.inline_attrs(&id),
                    open: tokens.open,
                    close: tokens.close,
                    fault,
                    id,
                }
            })
            .collect();
        if self.schema.has_content_rules() {
            for node in &trees.nodes() {
                if !self.content_fits(cache, node, None) {
                    out.push(InlineProblem {
                        id: node.id.clone(),
                        fault: InlineFault::Content,
                        open: Some(node.open),
                        close: Some(node.close),
                        attrs: self.inline_attrs(&node.id),
                    });
                }
            }
        }
        out.sort_by(|a, b| {
            let first = |p: &InlineProblem| [p.open, p.close].into_iter().flatten().min();
            (first(a).is_none(), first(a), &a.id).cmp(&(first(b).is_none(), first(b), &b.id))
        });
        out
    }

    /// The nodes computed from a fresh read of the store, bypassing the
    /// caches. Slow on large documents; exists for verification.
    ///
    /// # Errors
    ///
    /// The store's error when it cannot be read.
    #[cfg(any(test, feature = "internals"))]
    pub fn inline_nodes_uncached(&self) -> Result<Vec<InlineRef>> {
        let fresh = SpanCache::rebuild(self.store.as_ref(), &self.schema)?;
        Ok(fresh.inline_trees().nodes())
    }

    /// The problems computed from a fresh read of the store, bypassing
    /// the caches. Slow on large documents; exists for verification.
    ///
    /// # Errors
    ///
    /// The store's error when it cannot be read.
    #[cfg(any(test, feature = "internals"))]
    pub fn inline_problems_uncached(&self) -> Result<Vec<InlineProblem>> {
        let fresh = SpanCache::rebuild(self.store.as_ref(), &self.schema)?;
        Ok(self.inline_problems_from(&fresh))
    }
}

fn without_positions(ranges: &[Range], positions: &[usize]) -> Vec<Range> {
    let mut out = Vec::new();
    for range in ranges {
        let mut from = range.start;
        for pos in range.start..range.end {
            if positions.contains(&pos) {
                if from < pos {
                    out.push(Range::new(from, pos));
                }
                from = pos + 1;
            }
        }
        if from < range.end {
            out.push(Range::new(from, range.end));
        }
    }
    out
}

fn fewest_kept(candidates: &[Range], works: impl Fn(&[Range]) -> bool) -> Option<Vec<Range>> {
    let candidates = &candidates[candidates.len().saturating_sub(MAX_CANDIDATES)..];
    let n = candidates.len();
    for size in 1..=n.min(MAX_KEPT) {
        let mut found = None;
        choose(n, size, &mut Vec::new(), &mut |choice| {
            let keep: Vec<Range> = choice.iter().map(|&k| candidates[k]).collect();
            let ok = works(&keep);
            if ok {
                found = Some(keep);
            }
            ok
        });
        if found.is_some() {
            return found;
        }
    }
    None
}

fn choose(
    below: usize,
    size: usize,
    chosen: &mut Vec<usize>,
    visit: &mut dyn FnMut(&[usize]) -> bool,
) -> bool {
    if chosen.len() == size {
        return visit(chosen);
    }
    let need = size - chosen.len();
    for k in (need - 1..below).rev() {
        chosen.push(k);
        if choose(k, size, chosen, visit) {
            return true;
        }
        chosen.pop();
    }
    false
}

const MAX_CANDIDATES: usize = 16;

const MAX_KEPT: usize = 4;

fn fault_of(cache: &SpanCache, tokens: Tokens) -> InlineFault {
    match (tokens.open, tokens.close) {
        (None, None) => InlineFault::Dangling,
        (Some(_), None) => InlineFault::Unclosed,
        (None, Some(_)) => InlineFault::Unopened,
        (Some(open), Some(close)) => {
            if cache.block_index_at(open) != cache.block_index_at(close) {
                InlineFault::Spanning
            } else if close < open {
                InlineFault::Reversed
            } else {
                InlineFault::Crossing
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(n: usize) -> Vec<InstanceId> {
        (0..n)
            .map(|k| InstanceId::from_parts("node", format!("{k}")))
            .collect()
    }

    use TokenRole::{Close, Open};

    #[test]
    fn tokens_pair_by_the_first_opened_and_the_rest_break() {
        type Case = (
            &'static str,
            &'static [(usize, usize, TokenRole)],
            &'static [(usize, usize, usize)],
            &'static [usize],
        );
        let cases: &[Case] = &[
            (
                "well-formed tokens pair and nest: ⟦a ⟦b b⟧ a⟧",
                &[(1, 0, Open), (2, 1, Open), (4, 1, Close), (6, 0, Close)],
                &[(1, 2, 4), (0, 1, 6)],
                &[],
            ),
            (
                "crossing pairs the first opened: ⟦a ⟦b a⟧ b⟧",
                &[(1, 0, Open), (3, 1, Open), (5, 0, Close), (7, 1, Close)],
                &[(0, 1, 5)],
                &[3, 7],
            ),
            (
                "crossing pairs the first opened: ⟦b ⟦a b⟧ a⟧",
                &[(1, 1, Open), (3, 0, Open), (5, 1, Close), (7, 0, Close)],
                &[(1, 1, 5)],
                &[3, 7],
            ),
            (
                "a close with no open and an open with no close break: a⟧ ⟦b ⟦c c⟧",
                &[(1, 0, Close), (2, 1, Open), (3, 2, Open), (5, 2, Close)],
                &[(2, 3, 5)],
                &[1, 2],
            ),
            (
                "a close before its own open breaks both",
                &[(1, 0, Close), (4, 0, Open)],
                &[],
                &[1, 4],
            ),
            (
                "a second open of one instance breaks the second",
                &[(1, 0, Open), (2, 0, Open), (3, 0, Close)],
                &[(0, 1, 3)],
                &[2],
            ),
            (
                "a broken token inside does not break its neighbors: ⟦a ⟦b ⟦c c⟧ a⟧",
                &[
                    (1, 0, Open),
                    (2, 1, Open),
                    (3, 2, Open),
                    (4, 2, Close),
                    (5, 0, Close),
                ],
                &[(2, 3, 4), (0, 1, 5)],
                &[2],
            ),
        ];
        let id = ids(3);
        let wrong: Vec<String> = cases
            .iter()
            .filter_map(|(what, tokens, nodes, broken)| {
                let tokens = tokens.iter().map(|&(pos, i, role)| (pos, &id[i], role));
                let want: Vec<_> = nodes.iter().map(|&(i, o, c)| (&id[i], o, c)).collect();
                let got = pair_tokens(tokens);
                (got != (want.clone(), broken.to_vec()))
                    .then(|| format!("{what}: {got:?}, not {:?}", (want, broken)))
            })
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
