//! The schema: which block types and mark types a document may hold and
//! how each behaves.
//!
//! The storage layer is open by construction: an Automerge block marker is
//! a map and a mark is a name plus a value. A [`Schema`] is what makes that
//! openness usable. It holds one [`BlockSpec`] per block type name and one
//! [`MarkSpec`] per mark name, and every behavior an editor engine used to
//! hard-code per kind (what Enter creates, what Backspace at the start
//! does, whether input rules run, how list numbering works, which
//! attributes are legal) is a property of the spec, so a user-defined
//! type is a first-class citizen: the engine asks the spec, never a name.
//!
//! [`Schema::builtin`] is the schema every document uses unless given
//! another: paragraph, heading, blockquote, the table container, code
//! block, the two list items, the two block atoms (`horizontal-rule` and
//! `image`), and the marks bold, italic, underline, strikethrough, code
//! and link. It declares no instanced families: an app adds its own
//! inline atoms ([`MarkSpec::atomic`]) and annotation kinds
//! ([`MarkSpec::annotated`]) with [`Schema::add_mark`], and its inline
//! containers ([`InlineSpec`]) with [`Schema::add_inline`].
//!
//! Block markers follow the convention the Automerge ProseMirror bridge uses, so a
//! document is readable by the web tooling: the marker map holds `type`
//! (a string), `parents` (a list of container type names, outermost
//! first) and `attrs` (a map). Nesting is the parent chain: a list item
//! inside a quotation is `type: "unordered-list-item", parents:
//! ["blockquote"]`; a nested list is an item whose parents name the items
//! above it. See `SCHEMA.md` for the on-disk shapes, old and new.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::store::Scalar;

#[cfg(feature = "internals")]
use crate::model::content::ContentMatch;
use crate::model::content::{self, ContentExpr, ContentTypes};
use crate::model::instances::{InstanceId, InstanceKind, TokenRole};
use crate::model::marks::Expansion;

/// A scalar attribute value on a block marker or a mark.
///
/// Automerge can store more scalar kinds (floats, bytes, counters); the
/// model reads those back as `None` and never writes them. Add a variant
/// here when a schema needs one.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AttrValue {
    /// A string.
    Str(String),
    /// A signed integer.
    Int(i64),
    /// A boolean.
    Bool(bool),
}

impl AttrValue {
    /// The scalar a piece of text with **no declared kind** stands for:
    /// `true`/`false` a boolean, an optionally signed run of digits an
    /// integer, everything else a string.
    ///
    /// The one guess. An atom's metadata declares no attribute specs to
    /// read a value back through, so the HTML codec, the keystroke-script
    /// grammar's `key=value` words and a command's arguments all have to
    /// make it — and they made it three times, each subtly its own.
    /// A value that *does* have a declared kind is read through it
    /// instead ([`AttrKind`]).
    pub fn guess(text: &str) -> AttrValue {
        match text {
            "true" => AttrValue::Bool(true),
            "false" => AttrValue::Bool(false),
            _ => match text.parse::<i64>() {
                Ok(n) => AttrValue::Int(n),
                Err(_) => AttrValue::Str(text.to_owned()),
            },
        }
    }

    /// The string, if this is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            AttrValue::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The integer, if this is one.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            AttrValue::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The boolean, if this is one.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            AttrValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn to_scalar(&self) -> Scalar {
        match self {
            AttrValue::Str(s) => Scalar::Str(s.clone()),
            AttrValue::Int(i) => Scalar::Int(*i),
            AttrValue::Bool(b) => Scalar::Bool(*b),
        }
    }

    pub(crate) fn from_scalar(value: &Scalar) -> Option<AttrValue> {
        match value {
            Scalar::Str(s) => Some(AttrValue::Str(s.clone())),
            Scalar::Int(i) | Scalar::Timestamp(i) => Some(AttrValue::Int(*i)),
            Scalar::Uint(u) => i64::try_from(*u).ok().map(AttrValue::Int),
            Scalar::Bool(b) => Some(AttrValue::Bool(*b)),
            _ => None,
        }
    }
}

impl fmt::Display for AttrValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AttrValue::Str(s) => f.write_str(s),
            AttrValue::Int(i) => write!(f, "{i}"),
            AttrValue::Bool(b) => write!(f, "{b}"),
        }
    }
}

impl From<&str> for AttrValue {
    fn from(s: &str) -> AttrValue {
        AttrValue::Str(s.to_owned())
    }
}

impl From<String> for AttrValue {
    fn from(s: String) -> AttrValue {
        AttrValue::Str(s)
    }
}

impl From<i64> for AttrValue {
    fn from(i: i64) -> AttrValue {
        AttrValue::Int(i)
    }
}

impl From<u8> for AttrValue {
    fn from(i: u8) -> AttrValue {
        AttrValue::Int(i as i64)
    }
}

impl From<bool> for AttrValue {
    fn from(b: bool) -> AttrValue {
        AttrValue::Bool(b)
    }
}

/// What values an attribute accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttrKind {
    /// Any string.
    Str,
    /// An integer, optionally bounded (inclusive).
    Int {
        /// Smallest legal value.
        min: Option<i64>,
        /// Largest legal value.
        max: Option<i64>,
    },
    /// A boolean.
    Bool,
    /// One of a fixed set of strings.
    Enum(Vec<String>),
    /// A string that merges **character by character**: two people
    /// typing in it at once both keep their characters, as in the body
    /// text, where a [`AttrKind::Str`] keeps one person's whole value. Its
    /// value is a field text of the instance's side object
    /// ([`crate::model::fields`]), made with the side object and edited by
    /// splices ([`crate::document::Edit::edit_text_attr`]); a write of a
    /// whole string becomes the smallest splice that makes it. Undo groups
    /// typing in it as typing anywhere.
    ///
    /// Only on an [instanced](BlockSpec::instanced) container, and only on
    /// a store with the
    /// [`field_texts`](crate::store::Capabilities::field_texts) capability.
    /// It is never missing: one left out of a new instance's attributes
    /// starts at its default, or empty. [`AttrSpec::single_line`] and
    /// [`AttrSpec::max_len`] bound it.
    Text,
}

/// One attribute a block type or mark type carries.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct AttrSpec {
    /// The attribute key.
    pub key: String,
    /// What values it accepts.
    pub kind: AttrKind,
    /// The value assumed when the attribute is absent; `None` makes the
    /// attribute required on write (a stored block missing it still reads,
    /// with no value).
    pub default: Option<AttrValue>,
    /// The most characters (code points) a string value may hold; `None`
    /// for no bound. Checked on a [`AttrKind::Str`] or
    /// [`AttrKind::Text`] value.
    pub max_len: Option<usize>,
    /// Whether a string value is refused when it holds a line break
    /// (`\n`). Checked on a [`AttrKind::Str`] or [`AttrKind::Text`] value.
    pub single_line: bool,
}

impl AttrSpec {
    /// A required attribute.
    pub fn new(key: impl Into<String>, kind: AttrKind) -> AttrSpec {
        AttrSpec {
            key: key.into(),
            kind,
            default: None,
            max_len: None,
            single_line: false,
        }
    }

    /// An integer attribute in `min..=max`.
    pub fn int_range(key: impl Into<String>, min: i64, max: i64) -> AttrSpec {
        AttrSpec::new(
            key,
            AttrKind::Int {
                min: Some(min),
                max: Some(max),
            },
        )
    }

    /// Give the attribute a default, making it optional.
    #[must_use]
    pub fn with_default(mut self, value: impl Into<AttrValue>) -> AttrSpec {
        self.default = Some(value.into());
        self
    }

    /// Bound a string value to `max` characters ([`Self::max_len`]).
    #[must_use]
    pub fn max_len(mut self, max: usize) -> AttrSpec {
        self.max_len = Some(max);
        self
    }

    /// Refuse a string value holding a line break ([`Self::single_line`]).
    #[must_use]
    pub fn single_line(mut self) -> AttrSpec {
        self.single_line = true;
        self
    }

    /// Why `value` is not acceptable, if it is not.
    ///
    /// # Errors
    ///
    /// The reason, in words, when the value is refused.
    pub fn check(&self, value: &AttrValue) -> Result<(), String> {
        match (&self.kind, value) {
            (AttrKind::Str | AttrKind::Text, AttrValue::Str(s)) => self.check_text(s),
            (AttrKind::Bool, AttrValue::Bool(_)) => Ok(()),
            (AttrKind::Int { min, max }, AttrValue::Int(i)) => {
                if min.is_some_and(|m| *i < m) || max.is_some_and(|m| *i > m) {
                    Err(format!(
                        "{i} is outside {}..={}",
                        min.map(|m| m.to_string()).unwrap_or_default(),
                        max.map(|m| m.to_string()).unwrap_or_default()
                    ))
                } else {
                    Ok(())
                }
            }
            (AttrKind::Enum(options), AttrValue::Str(s)) => {
                if options.iter().any(|o| o == s) {
                    Ok(())
                } else {
                    Err(format!("{s:?} is not one of {options:?}"))
                }
            }
            (kind, value) => Err(format!("{value:?} is not a {kind:?}")),
        }
    }

    /// Why the string `s` is not acceptable under [`Self::max_len`] and
    /// [`Self::single_line`], if it is not.
    ///
    /// # Errors
    ///
    /// The reason, in words, when the string is refused.
    pub fn check_text(&self, s: &str) -> Result<(), String> {
        if self.single_line && s.contains('\n') {
            return Err("a line break in a single-line value".to_owned());
        }
        if let Some(max) = self.max_len {
            let n = s.chars().count();
            if n > max {
                return Err(format!("{n} characters, more than {max}"));
            }
        }
        Ok(())
    }
}

/// What a block type holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockContent {
    /// Text runs (a paragraph, a heading, a list item).
    Text,
    /// Nothing: the marker is the whole block (an image, a rule, an
    /// embed). The model refuses to insert text into one.
    Atom,
    /// Only other blocks, through their `parents` chain (a blockquote, a
    /// table). A container never has a marker of its own: it is the run
    /// of blocks whose chains name it. An [instanced](BlockSpec::instanced)
    /// one is named with its id (`aside:7f3c`), which is what tells two
    /// adjacent ones apart, and keeps its attributes in a side object.
    Container,
}

/// What Enter does at the end of (or inside) a block of this type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Enter {
    /// The new block has the same type, attributes and parents.
    Continue,
    /// The new block is the schema's default block (with the same parents).
    Default,
    /// Enter inserts a newline into the block's own text; a second Enter on
    /// an empty last line leaves the block for a default block after it.
    Newline,
}

/// What Enter does in a block of this type that holds no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnterOnEmpty {
    /// The same as when it holds text.
    Split,
    /// Lift the block: drop its innermost parent, or become the default
    /// block when it has none (an empty list item leaves the list).
    Lift,
}

/// What Backspace does at the start of a block's text.
///
/// The engine's Backspace at a block's start is TipTap's chain (the list
/// keymap, the code block, the blockquote, the core keymap's
/// `clearNodes` step, then ProseMirror's `joinBackward` and
/// `selectNodeBackward`); this is the one thing a block type adds to it:
/// whether the list keymap's Backspace treats the block as a list item
/// whose start lifts it out of the list (`Lift`), or leaves it to the
/// chain (`Join`). There is no "lift when empty" rule any more: an
/// empty block at its start is joined into the block before, as the
/// references join it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackspaceAtStart {
    /// Lift the block: drop its innermost parent, or become the default
    /// block when it has none. Never joins. A list item's rule.
    Lift,
    /// Join with the block before, through the chain above. The default.
    Join,
}

/// How a block takes part in list numbering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListStyle {
    /// A bulleted item: shown with a bullet, resets the number at its depth.
    Bullet,
    /// A numbered item: counts up from the previous numbered item at the
    /// same depth; any block that is not a list item resets every depth.
    Number,
}

/// Everything the model and the engine need to know about one block type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BlockSpec {
    /// The type name stored in the marker's `type`.
    pub name: String,
    /// Text, atom or container.
    pub content: BlockContent,
    /// The attributes stored in the marker's `attrs`; keys not listed here
    /// are refused on write. On an [instanced](Self::instanced) container
    /// they are the **container's** attributes, kept in its side object
    /// ([`crate::model::containers`]); a container that is not instanced
    /// has nowhere to keep any and declares none.
    pub attrs: Vec<AttrSpec>,
    /// Whether this type may appear in another block's `parents`.
    /// Containers always may; a text block may too (a list item holds text
    /// and contains nested items).
    pub can_be_parent: bool,
    /// Enter in a block of this type.
    pub enter: Enter,
    /// Enter in an empty block of this type.
    pub enter_on_empty: EnterOnEmpty,
    /// Backspace at the start of this block's text.
    pub backspace_at_start: BackspaceAtStart,
    /// List numbering, for list items.
    pub list: Option<ListStyle>,
    /// Whether the prefix input rules (`# `, `- `, `1. `, `> `, ```` ``` ````)
    /// may retype a block of this type.
    pub block_rules: bool,
    /// Whether those prefix rules may fire in a block *inside* this one:
    /// a container's answer for the blocks it holds. True by default, so
    /// `- ` at the start of a quoted paragraph gives a quoted bullet, as
    /// TipTap does. A container that holds text a prefix must not
    /// reshape (a rendered embed, a table cell that is not a document)
    /// sets it false, and then a prefix typed inside it stays text.
    ///
    /// Only *containers* in the chain are asked. A list item's own
    /// nesting never blocks a rule, so an item keeps taking `# ` and
    /// `1. ` however deep it is.
    pub rules_inside: bool,
    /// Code-like: the text is preformatted, mark and typography input rules
    /// are off, Shift-Enter leaves the block, and a view uses a monospace
    /// face.
    pub code_like: bool,
    /// Only on a container: the blocks inside it are **table cells**
    /// ([`crate::model::tables`]), so they carry the cell attributes (`table`,
    /// `row`, `col`, `rowspan`, `colspan`, `header`) that no block type
    /// declares and the schema validates itself.
    ///
    /// A schema may name its table container whatever it likes; the
    /// built-in one is [`builtin::TABLE`]. Nothing else in the model
    /// keys off the *name*.
    pub table: bool,
    /// Only on a container: every container of this type is an
    /// **instance**, a thing with an id of its own. A block inside one
    /// names it in its chain as `<name>:<id>` (the convention instanced
    /// marks use), so two adjacent instances are two containers where two
    /// adjacent quotes are one, and the instance's attributes live in
    /// the side object of that same name ([`crate::model::containers`]).
    ///
    /// TipTap's `UniqueID` and ProseMirror's attributes on a node that
    /// holds other nodes. A pasted copy of an instance gets a fresh id;
    /// a moved one keeps its own.
    pub instanced: bool,
    /// ProseMirror's `isolating` (`NodeSpec.isolating`): editing stops
    /// at the container's edges. Backspace at the start of its first
    /// block and Delete at the end of its last do nothing, Enter in an
    /// empty block inside it splits there rather than leaving it, and no
    /// join, lift or paste reaches across it. A table and its cells are
    /// isolating whatever this says.
    pub isolating: bool,
    /// ProseMirror's `defining` (`NodeSpec.defining`): a paste that
    /// replaces the container's whole content keeps the container
    /// around what it pastes, rather than letting the pasted blocks
    /// replace it.
    pub defining: bool,
    /// ProseMirror's `selectable`, for a container: whether a **node
    /// selection** may hold it whole ([`crate::engine::Selection::Node`]
    /// at its level). True from [`Self::instanced`] on, false otherwise,
    /// so that a quote and a list are selected as they always were.
    /// A block atom is always selectable and a text block never is.
    pub selectable: bool,
}

impl BlockSpec {
    fn with_content(name: impl Into<String>, content: BlockContent) -> BlockSpec {
        BlockSpec {
            name: name.into(),
            content,
            attrs: Vec::new(),
            can_be_parent: content == BlockContent::Container,
            enter: if content == BlockContent::Atom {
                Enter::Default
            } else {
                Enter::Continue
            },
            enter_on_empty: EnterOnEmpty::Split,
            backspace_at_start: BackspaceAtStart::Join,
            list: None,
            block_rules: false,
            rules_inside: true,
            code_like: false,
            table: false,
            instanced: false,
            isolating: false,
            defining: false,
            selectable: false,
        }
    }

    /// A text block with the defaults: Enter continues it, Backspace at its
    /// start joins it with the block before, no list role, no block input
    /// rules, not code-like, not a parent.
    pub fn text(name: impl Into<String>) -> BlockSpec {
        BlockSpec::with_content(name, BlockContent::Text)
    }

    /// An atom (no text; Enter creates a default block after it).
    pub fn atom(name: impl Into<String>) -> BlockSpec {
        BlockSpec::with_content(name, BlockContent::Atom)
    }

    /// A container (only ever appears in `parents`).
    pub fn container(name: impl Into<String>) -> BlockSpec {
        BlockSpec::with_content(name, BlockContent::Container)
    }

    /// Add an attribute.
    #[must_use]
    pub fn attr(mut self, attr: AttrSpec) -> BlockSpec {
        self.attrs.push(attr);
        self
    }

    /// Let this type appear in `parents`.
    #[must_use]
    pub fn can_be_parent(mut self) -> BlockSpec {
        self.can_be_parent = true;
        self
    }

    /// Set the Enter behavior.
    #[must_use]
    pub fn enter(mut self, enter: Enter) -> BlockSpec {
        self.enter = enter;
        self
    }

    /// Set the Enter-on-empty behavior.
    #[must_use]
    pub fn enter_on_empty(mut self, behavior: EnterOnEmpty) -> BlockSpec {
        self.enter_on_empty = behavior;
        self
    }

    /// Set the Backspace-at-start behavior.
    #[must_use]
    pub fn backspace_at_start(mut self, behavior: BackspaceAtStart) -> BlockSpec {
        self.backspace_at_start = behavior;
        self
    }

    /// Make this a list item of the given style.
    #[must_use]
    pub fn list(mut self, style: ListStyle) -> BlockSpec {
        self.list = Some(style);
        self
    }

    /// Whether the prefix input rules may fire inside this container.
    #[must_use]
    pub fn rules_inside(mut self, allowed: bool) -> BlockSpec {
        self.rules_inside = allowed;
        self
    }

    /// Let the prefix input rules retype blocks of this type.
    #[must_use]
    pub fn block_rules(mut self) -> BlockSpec {
        self.block_rules = true;
        self
    }

    /// Mark the type as code-like.
    #[must_use]
    pub fn code_like(mut self) -> BlockSpec {
        self.code_like = true;
        self
    }

    /// Make this container a **table**: the blocks inside it are cells
    /// and carry the cell attributes ([`crate::model::tables`]).
    #[must_use]
    pub fn table(mut self) -> BlockSpec {
        self.table = true;
        self
    }

    /// Make this container **instanced** ([`Self::instanced`]): each one
    /// has an id, and may have attributes ([`Self::attr`]). Makes it
    /// [`Self::selectable`] too; call [`Self::selectable`] after this to
    /// say otherwise.
    #[must_use]
    pub fn instanced(mut self) -> BlockSpec {
        self.instanced = true;
        self.selectable = true;
        self
    }

    /// Make this container **isolating** ([`Self::isolating`]).
    #[must_use]
    pub fn isolating(mut self) -> BlockSpec {
        self.isolating = true;
        self
    }

    /// Make this container **defining** ([`Self::defining`]).
    #[must_use]
    pub fn defining(mut self) -> BlockSpec {
        self.defining = true;
        self
    }

    /// Set whether a node selection may hold this container whole
    /// ([`Self::selectable`]).
    #[must_use]
    pub fn selectable(mut self, selectable: bool) -> BlockSpec {
        self.selectable = selectable;
        self
    }

    /// The spec of attribute `key`.
    pub fn attr_spec(&self, key: &str) -> Option<&AttrSpec> {
        self.attrs.iter().find(|a| a.key == key)
    }

    /// True for list items.
    pub fn is_list_item(&self) -> bool {
        self.list.is_some()
    }
}

/// Everything the model and the engine need to know about one mark type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MarkSpec {
    /// The mark name. Must not contain `:`, which separates an instanced
    /// mark's family from its instance id.
    pub name: String,
    /// The one attribute the mark carries, if any. Its value is the mark's
    /// stored value; a mark with no attribute stores `true`. (Marks with
    /// several attributes are a documented extension: store a JSON object
    /// string, as the Automerge ProseMirror bridge does for links.)
    pub attr: Option<AttrSpec>,
    /// Whether text typed at a boundary joins the mark **in the store**:
    /// the Automerge expansion policy, which decides where concurrently
    /// typed text lands relative to the mark. It does **not** decide what
    /// the next character a user types carries: that is
    /// [`Self::inclusive`], asked by the editing layer, which writes the
    /// marks of every insertion explicitly.
    pub expansion: Expansion,
    /// ProseMirror's `inclusive` (`MarkSpec.inclusive`, default `true`):
    /// whether a caret at the mark's edge counts as *inside* it, so text
    /// typed there carries it. `false` is prosemirror-schema-basic's
    /// `link`: `prosemirror-model/src/resolvedpos.ts:130-152` drops a
    /// non-inclusive mark unless the node on the other side of the caret
    /// carries it too.
    pub inclusive: bool,
    /// TipTap's `Mark.exitable` (`packages/core/src/Mark.ts:176-200`):
    /// ArrowRight at the end of a textblock, inside the mark, leaves it
    /// by inserting an unmarked space. TipTap sets it on `code` and
    /// `link`.
    pub exitable: bool,
    /// TipTap's `keepOnSplit` (default `true`,
    /// `packages/core/src/ExtensionManager.ts:505-517`): whether
    /// splitting a block (Enter) carries the mark over to what is typed
    /// in the new block. TipTap's `link` sets it `false`.
    pub keep_on_split: bool,
    /// TipTap's `toggleLink` passes `extendEmptyMarkRange: true`
    /// (`packages/extension-link/src/link.ts:399-419`): toggling this
    /// mark **off** at a caret inside it removes it from the whole run
    /// around the caret, rather than only from what is typed next.
    /// `false` for every other mark, whose toggle is the plain
    /// `toggleMark`.
    pub toggle_extends_empty_range: bool,
    /// Marks that are removed from a range when this one is applied to it.
    pub excludes: BTreeSet<String>,
    /// An instanced family: every occurrence is its own mark named
    /// `<name>:<instance id>`, so concurrent ones never collide, and the
    /// instance's metadata lives outside the text, in the side object of
    /// that name ([`crate::model::objects`]).
    pub instanced: bool,
    /// An **annotated** instanced family: each instance covers a *range*
    /// of the document's own text and carries a
    /// [`crate::model::Payload`] in the side object named
    /// `<name>:<instance id>` ([`crate::model::objects`]). The family name is
    /// the annotation's **kind**: `comment` for a comment, `suggestion`
    /// for a suggestion ([`crate::model::annotations`]).
    ///
    /// Annotated implies [`Self::instanced`] and
    /// [`crate::model::Expansion::None`], for the same reason atomic does: an
    /// instance is one per occurrence, and text typed at either edge
    /// must not silently join it.
    pub annotated: bool,
    /// An **atomic** instanced family: each instance marks exactly one
    /// [`crate::model::atoms::SENTINEL`] character, which stands for an
    /// indivisible inline object (a citation, a mention, an inline
    /// image), and its metadata is the side object named
    /// `<name>:<instance id>` ([`crate::model::objects`]).
    ///
    /// Atomic implies [`Self::instanced`] and [`crate::model::Expansion::None`]:
    /// an atom is one instance per occurrence, and text typed at either
    /// edge of the sentinel must land outside it.
    pub atomic: bool,
    /// An **inline container** family: each instance marks two
    /// [`crate::model::atoms::SENTINEL`] characters, its open and its close
    /// token, each alone, and the mark's value says which
    /// (`"open"`, `"close"`). Its attributes are the side object named
    /// `<name>:<instance id>`, and its spec is the schema's
    /// [`InlineSpec`] of the same name ([`crate::model::inline`]).
    ///
    /// Implies [`Self::instanced`] and [`crate::model::Expansion::None`],
    /// as atomic does: text typed at a token's edge must land beside it,
    /// never on it.
    pub inline_container: bool,
    /// The content groups an [atomic](Self::atomic) family joins, which
    /// an inline container's content expression may name in its place
    /// ([`crate::model::content`]). Only an atom family may have any.
    pub groups: Vec<String>,
}

impl MarkSpec {
    /// A mark with no attribute (stored as `true`), expansion `After`.
    pub fn flag(name: impl Into<String>) -> MarkSpec {
        MarkSpec {
            name: name.into(),
            attr: None,
            expansion: Expansion::After,
            inclusive: true,
            exitable: false,
            keep_on_split: true,
            toggle_extends_empty_range: false,
            excludes: BTreeSet::new(),
            instanced: false,
            annotated: false,
            atomic: false,
            inline_container: false,
            groups: Vec::new(),
        }
    }

    /// A range annotation family named `name` ([`Self::annotated`]): the
    /// name is the annotation's kind, as `comment`.
    pub fn annotation(name: impl Into<String>) -> MarkSpec {
        MarkSpec::flag(name).annotated()
    }

    /// An inline atom family named `name` ([`Self::atomic`]): a citation,
    /// a mention.
    pub fn atom(name: impl Into<String>) -> MarkSpec {
        MarkSpec::flag(name).atomic()
    }

    /// A mark whose value is one attribute.
    pub fn with_attr(name: impl Into<String>, attr: AttrSpec) -> MarkSpec {
        let mut spec = MarkSpec::flag(name);
        spec.attr = Some(attr);
        spec
    }

    /// Set the expansion policy.
    #[must_use]
    pub fn expansion(mut self, expansion: Expansion) -> MarkSpec {
        self.expansion = expansion;
        self
    }

    /// Set [`Self::inclusive`].
    #[must_use]
    pub fn inclusive(mut self, inclusive: bool) -> MarkSpec {
        self.inclusive = inclusive;
        self
    }

    /// Set [`Self::exitable`].
    #[must_use]
    pub fn exitable(mut self, exitable: bool) -> MarkSpec {
        self.exitable = exitable;
        self
    }

    /// Set [`Self::keep_on_split`].
    #[must_use]
    pub fn keep_on_split(mut self, keep: bool) -> MarkSpec {
        self.keep_on_split = keep;
        self
    }

    /// Set [`Self::toggle_extends_empty_range`].
    #[must_use]
    pub fn toggle_extends_empty_range(mut self, extends: bool) -> MarkSpec {
        self.toggle_extends_empty_range = extends;
        self
    }

    /// Add mark names this one excludes.
    #[must_use]
    pub fn excludes<I, S>(mut self, names: I) -> MarkSpec
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.excludes.extend(names.into_iter().map(Into::into));
        self
    }

    /// Make this an instanced family: the naming convention alone.
    ///
    /// Not enough to make anything: an *instance* is a range
    /// ([`Self::annotated`]) or one sentinel ([`Self::atomic`]), and
    /// those two are what [`crate::document::Edit::annotate`] and
    /// [`crate::document::Edit::insert_atom`] ask for. A family that is
    /// neither has no [`Self::instance_kind`] and nothing can be made
    /// in it.
    #[must_use]
    pub fn instanced(mut self) -> MarkSpec {
        self.instanced = true;
        self
    }

    /// Make this an **annotated** instanced family: one instance per
    /// annotation, covering a range of the document's own text, with a
    /// [`crate::model::Payload`] in a side object. The family name is the
    /// annotation's kind.
    ///
    /// Sets [`Self::instanced`] and forces [`Expansion::None`], as
    /// [`Self::atomic`] does and for the same reason, so call this last.
    #[must_use]
    pub fn annotated(mut self) -> MarkSpec {
        self.annotated = true;
        self.instanced = true;
        self.expansion = Expansion::None;
        self.inclusive = false;
        self.keep_on_split = false;
        self
    }

    /// Join content groups ([`Self::groups`]): `group("inline
    /// reference")` joins two. For an atom family.
    #[must_use]
    pub fn group(mut self, groups: &str) -> MarkSpec {
        self.groups
            .extend(groups.split_whitespace().map(str::to_owned));
        self
    }

    /// Make this an **atomic** instanced family: one sentinel character
    /// per instance, indivisible, metadata in a side object.
    ///
    /// Sets [`Self::instanced`] and forces [`Expansion::None`], because
    /// both are part of what "atomic" means; a later
    /// [`Self::expansion`] call would undo the second, so call this
    /// last.
    #[must_use]
    pub fn atomic(mut self) -> MarkSpec {
        self.atomic = true;
        self.instanced = true;
        self.expansion = Expansion::None;
        self.inclusive = false;
        self.keep_on_split = false;
        self
    }

    /// Make this an **inline container** family
    /// ([`Self::inline_container`]): two boundary tokens per instance,
    /// each marked alone with its role, attributes in a side object.
    /// [`Schema::add_inline`] declares one with its [`InlineSpec`];
    /// [`Schema::add_mark`] with this spec declares one with no
    /// attributes.
    ///
    /// Sets [`Self::instanced`] and forces [`Expansion::None`], as
    /// [`Self::atomic`] does and for the same reason, so call this last.
    #[must_use]
    pub fn inline_container(mut self) -> MarkSpec {
        self.inline_container = true;
        self.instanced = true;
        self.expansion = Expansion::None;
        self.inclusive = false;
        self.keep_on_split = false;
        self
    }

    /// What one instance of this family covers:
    /// [`InstanceKind::Atomic`] for [`Self::atomic`],
    /// [`InstanceKind::Range`] for [`Self::annotated`].
    ///
    /// `None` for a family that is neither — including one that is bare
    /// [`Self::instanced`], which declares the naming convention and
    /// nothing that can be made in it. Answering `Range` there named a
    /// kind [`crate::document::Edit::annotate`] refuses. `None` for an
    /// [inline container](Self::inline_container) family too: each of its
    /// marks says its own kind in its value (`Schema::instance_of_mark`).
    pub fn instance_kind(&self) -> Option<InstanceKind> {
        if self.atomic {
            return Some(InstanceKind::Atomic);
        }
        self.annotated.then_some(InstanceKind::Range)
    }
}

/// What a deletion does when it would leave an inline container's content
/// refused by its expression ([`InlineSpec::when_empty`]).
///
/// It is asked only of a deletion that covers the node's **whole
/// content**: ProseMirror's `deleteRange`, which widens the range to the
/// node when it covers all a node holds and the node cannot be empty. A
/// deletion of part of the content that would leave it refused is
/// refused either way, and content that may be empty (`text*`) is never
/// refused, so such a node stays, empty, under either setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WhenEmpty {
    /// The node goes with what it held: the deletion widens to the node,
    /// and its parent is asked the same in turn. ProseMirror's answer.
    #[default]
    Remove,
    /// The deletion is refused.
    Keep,
}

/// What Backspace just after an inline container's close token does, and
/// Delete just before its open token: the key pressed **from outside**
/// the node ([`InlineSpec::delete_from_outside`]).
///
/// What a selected node does on the next press is a selection's deletion:
/// the node goes whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DeleteFromOutside {
    /// ProseMirror's answer. Where the node stands in a textblock, it
    /// goes whole in one press (prosemirror-view's
    /// `stopNativeHorizontalDelete`). Where it stands inside another
    /// inline container, it is node-selected, and the next press deletes
    /// it: that parent is not a textblock, so `selectNodeBackward`
    /// (`selectNodeForward`) takes the key, as it does for an inline atom
    /// there. A node whose type is not
    /// [selectable](InlineSpec::selectable) goes whole there too.
    #[default]
    DeleteNode,
    /// The node is node-selected, wherever it stands, and the next press
    /// deletes it. One that is not selectable goes whole.
    SelectNode,
    /// The key crosses the token as if it were not there and acts inside
    /// the node: Backspace deletes the last thing the node holds, Delete
    /// the first, as from a caret just inside.
    StepIn,
}

/// What Backspace just after an inline container's open token does, and
/// Delete just before its close token: the key pressed **at the node's
/// inner edge** ([`InlineSpec::delete_at_inner_edge`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InnerEdge {
    /// Nothing: the token is a barrier, as an isolating node's edge is.
    /// A departure: ProseMirror with a view leaves the key to the
    /// browser, and TipTap (whose joins get no view) deletes the text
    /// before the node, or pulls the text after it inside
    /// (`docs/tickets/proseframe-inline-containers.md`, row 8).
    #[default]
    Nothing,
    /// The node is node-selected; the next press deletes it. A node whose
    /// type is not [selectable](InlineSpec::selectable) is left alone.
    SelectNode,
    /// The node is taken away and what it held stays, as its parent's
    /// ([`InlineWriter::unwrap`](crate::document::InlineWriter::unwrap)); refused when the
    /// parent's content expression would refuse that.
    Unwrap,
}

/// What Enter inside an inline container does
/// ([`InlineSpec::on_split`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OnSplit {
    /// The node is split with its block: the first half keeps the node's
    /// id, the second is a node of the same type with a copy of its
    /// attributes and an id of its own. Refused when either half's
    /// content is refused by the node's expression. ProseMirror's
    /// `splitBlock`; TipTap's own refuses inside any inline node.
    #[default]
    Split,
    /// Enter inside the node does nothing, and nothing else may split the
    /// node: a command that would is refused.
    Refuse,
    /// Enter inside the node leaves it: the block is split just after the
    /// node, which stays whole in the first half, and the caret starts
    /// the second. Any other command that would split the node is
    /// refused.
    ExitAfter,
}

/// What crossing one of an inline container's boundary tokens costs the
/// caret ([`InlineSpec::boundaries`]): the positions on its two sides are
/// two caret stops, or one.
///
/// ProseMirror has no answer here: beside a node with content its
/// `selectHorizontally` declines and the browser moves the caret
/// (`docs/tickets/proseframe-inline-containers.md`, slice 0, §2), so
/// both settings are this crate's design.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TokenBoundary {
    /// The two sides are two stops, and crossing the token costs one
    /// press, as a character does. The view is asked to show it: the
    /// token gets room for its chrome, or the node draws a change while
    /// the caret is inside.
    #[default]
    Distinct,
    /// The two sides are one stop: a press crosses the token and what is
    /// beyond it together. The stop stands on `prefer`, or on the side
    /// where a caret may stand when only one may.
    Merge {
        /// The side the one stop stands on.
        prefer: TokenSide,
    },
}

/// One side of a boundary token, from the node's point of view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TokenSide {
    /// In the node's content: after its open token, before its close.
    Inside,
    /// In the node's parent: before its open token, after its close.
    #[default]
    Outside,
}

/// What a paste makes of an inline container node that the copy **cut**
/// through ([`InlineSpec::paste_open`]): a copy that starts inside a node
/// holds its close token and not its open one, and a copy that ends inside
/// it holds its open token and not its close one.
///
/// Asked only of such a node. A copy that holds a node whole pastes it
/// whole, and one that starts and ends inside one node (neither of its
/// tokens copied) pastes as what it holds, whatever this says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PasteOpen {
    /// ProseMirror's answer (its `Fitter`,
    /// `docs/tickets/proseframe-inline-containers.md`, slice 0, §8): a
    /// node the copy ends inside arrives as a whole node holding what was
    /// copied of it, and a node the copy starts inside arrives as what it
    /// holds, which joins the text it lands in.
    #[default]
    Fit,
    /// A node the copy cut arrives as what it holds, on either side: the
    /// words of a node copied in part are pasted as words.
    Unwrap,
    /// A node the copy cut arrives as a whole node holding what was copied
    /// of it, on either side.
    Close,
}

/// The spec of an **inline container** type: an inline node that holds
/// text and other inline nodes between two boundary tokens
/// ([`crate::model::inline`]). A footnote whose text is inline, a mention
/// with an editable qualifier, a group of references.
///
/// Declared with [`Schema::add_inline`], which also declares the mark
/// family of its tokens ([`MarkSpec::inline_container`]) under the same
/// name.
///
/// `#[non_exhaustive]`: built with [`InlineSpec::container`] and the
/// builder methods. The editing rules an engine asks of a node (where a
/// caret stops, what Backspace at a token does) are not all here yet;
/// each arrives as a builder method with a default that leaves today's
/// behavior alone.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct InlineSpec {
    /// The type name, which is also the token mark family's name. Must
    /// not contain `:`, and is neither `text` nor `hard-break`.
    pub name: String,
    /// The attributes an instance may carry, kept in its side object one
    /// key each, so two replicas that set two keys at once keep both.
    /// Text attributes ([`AttrKind::Text`]) are refused.
    pub attrs: Vec<AttrSpec>,
    /// The children a node may hold, in order ([`crate::model::content`]).
    /// `None` (the default) allows any inline content and is never
    /// checked.
    pub content: Option<ContentExpr>,
    /// The content groups the type joins, which another type's content
    /// expression may name in its place.
    pub groups: Vec<String>,
    /// What a deletion of the node's whole content does when the
    /// expression refuses empty content ([`WhenEmpty`]).
    pub when_empty: WhenEmpty,
    /// What crossing the open token costs the caret ([`TokenBoundary`]).
    pub open_boundary: TokenBoundary,
    /// What crossing the close token costs the caret.
    pub close_boundary: TokenBoundary,
    /// Whether a caret stands only where text is allowed: inside the
    /// node, a position where the content expression refuses text is no
    /// caret stop ([`Self::caret_where_text_allowed`]).
    pub caret_where_text_allowed: bool,
    /// Whether a node of this type can be node-selected.
    pub selectable: bool,
    /// Whether a text selection that covers part of a node is widened to
    /// cover it whole ([`Self::selection_covers_whole`]).
    pub selection_covers_whole: bool,
    /// Whether the arrow keys take the node as one unit
    /// ([`Self::atom`]).
    pub atom: bool,
    /// Whether input rules fire inside a node of this type
    /// ([`Self::rules_inside`]).
    pub rules_inside: bool,
    /// The formatting marks the node's content may carry
    /// ([`Self::marks`]); `None` (the default) allows every one.
    pub marks: Option<BTreeSet<String>>,
    /// Whether a mark toggled over a whole node of an [`Self::atom`] type
    /// goes on its content too ([`Self::enter_on_toggle`]).
    pub enter_on_toggle: bool,
    /// What a paste makes of a node of this type that the copy cut
    /// ([`PasteOpen`]).
    pub paste_open: PasteOpen,
    /// What Backspace after the close token and Delete before the open
    /// token do ([`DeleteFromOutside`]).
    pub delete_from_outside: DeleteFromOutside,
    /// What Backspace after the open token and Delete before the close
    /// token do ([`InnerEdge`]).
    pub delete_at_inner_edge: InnerEdge,
    /// What Enter inside the node does ([`OnSplit`]).
    pub on_split: OnSplit,
}

impl InlineSpec {
    /// An inline container type with no attributes that holds any inline
    /// content.
    pub fn container(name: impl Into<String>) -> InlineSpec {
        InlineSpec {
            name: name.into(),
            attrs: Vec::new(),
            content: None,
            groups: Vec::new(),
            when_empty: WhenEmpty::default(),
            open_boundary: TokenBoundary::default(),
            close_boundary: TokenBoundary::default(),
            caret_where_text_allowed: false,
            selectable: true,
            selection_covers_whole: false,
            atom: false,
            rules_inside: true,
            marks: None,
            enter_on_toggle: true,
            paste_open: PasteOpen::default(),
            delete_from_outside: DeleteFromOutside::default(),
            delete_at_inner_edge: InnerEdge::default(),
            on_split: OnSplit::default(),
        }
    }

    /// Declare one more attribute.
    #[must_use]
    pub fn attr(mut self, attr: AttrSpec) -> InlineSpec {
        self.attrs.push(attr);
        self
    }

    /// The children a node may hold: a content expression
    /// ([`crate::model::content`]) such as `text*` or
    /// `(text* member)+`. Only the syntax is checked here; the names are
    /// checked by [`Schema::add_inline`].
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidContent`] for an expression that does not
    /// parse.
    pub fn content(mut self, expr: &str) -> Result<InlineSpec, SchemaError> {
        let parsed = ContentExpr::parse(expr).map_err(|e| SchemaError::InvalidContent {
            name: self.name.clone(),
            expr: e.expr,
            reason: e.reason,
        })?;
        self.content = Some(parsed);
        Ok(self)
    }

    /// Join content groups ([`Self::groups`]): `group("inline
    /// reference")` joins two.
    #[must_use]
    pub fn group(mut self, groups: &str) -> InlineSpec {
        self.groups
            .extend(groups.split_whitespace().map(str::to_owned));
        self
    }

    /// What a deletion of the node's whole content does when the
    /// expression refuses empty content ([`WhenEmpty`], default
    /// [`WhenEmpty::Remove`]).
    #[must_use]
    pub fn when_empty(mut self, when_empty: WhenEmpty) -> InlineSpec {
        self.when_empty = when_empty;
        self
    }

    /// What crossing each boundary token costs the caret: two stops on
    /// its two sides, or one ([`TokenBoundary`], default
    /// [`TokenBoundary::Distinct`] for both).
    #[must_use]
    pub fn boundaries(mut self, open: TokenBoundary, close: TokenBoundary) -> InlineSpec {
        self.open_boundary = open;
        self.close_boundary = close;
        self
    }

    /// The boundary of the token in `role`.
    pub fn boundary(&self, role: TokenRole) -> TokenBoundary {
        match role {
            TokenRole::Open => self.open_boundary,
            TokenRole::Close => self.close_boundary,
        }
    }

    /// With `true`, a caret stands inside the node only where its content expression allows text
    /// ([`Contents::inline_content_allows`](crate::model::Contents::inline_content_allows)): the
    /// start of a member whose content is `reference text*` is no stop, and neither is the end of a
    /// group whose content ends with a member. The arrows step over such a position, and a caret
    /// put there moves to the nearest stop. Default `false`, ProseMirror's answer: every position
    /// inside a node is a caret, whatever its content allows
    /// (`docs/tickets/proseframe-inline-containers.md`, row 1).
    #[must_use]
    pub fn caret_where_text_allowed(mut self, on: bool) -> InlineSpec {
        self.caret_where_text_allowed = on;
        self
    }

    /// Whether a node of this type can be node-selected (ProseMirror's
    /// `selectable`, default `true`): by
    /// [`crate::engine::Command::SelectNode`] at its open token, by
    /// selecting the parent node from inside, and, for an [`Self::atom`]
    /// type, by an arrow beside it.
    #[must_use]
    pub fn selectable(mut self, on: bool) -> InlineSpec {
        self.selectable = on;
        self
    }

    /// With `true`, a text selection with one end inside a node and the
    /// other outside it is widened to cover the node whole, as a
    /// selection is widened over hidden text: a Shift-press that enters
    /// the node crosses it, and a drag into it takes all of it. Default
    /// `false`: a selection may cover part of a node, as in ProseMirror
    /// (row 5).
    #[must_use]
    pub fn selection_covers_whole(mut self, on: bool) -> InlineSpec {
        self.selection_covers_whole = on;
        self
    }

    /// With `true`, the arrow keys take the node as one unit, as an
    /// inline atom: an arrow beside it node-selects it (or, when it is
    /// not [`Self::selectable`], passes it) and the next press passes it,
    /// and Shift-arrow beside it extends over it whole. ProseMirror's
    /// `atom: true` on a node with content (a footnote). Its content is
    /// still text of the block: a caret put inside moves as anywhere
    /// else. Default `false`.
    #[must_use]
    pub fn atom(mut self, on: bool) -> InlineSpec {
        self.atom = on;
        self
    }

    /// Whether input rules fire inside a node of this type: typed text
    /// whose rule would match inside the node, at any depth, fires none
    /// when this is `false`. Default `true`, ProseMirror's answer, the
    /// one [`BlockSpec::rules_inside`] gives a container (row 17).
    ///
    /// Either way, a rule inside a node reads only the node's own text,
    /// from its open token to the caret, as ProseMirror's
    /// `$from.parent.textBetween` does, and a rule outside a node reads
    /// the node as one object character it cannot match across: no
    /// rule's match crosses a token. The block rules (a heading's `# `, a
    /// quotation's `> `) never fire inside a node.
    #[must_use]
    pub fn rules_inside(mut self, on: bool) -> InlineSpec {
        self.rules_inside = on;
        self
    }

    /// The formatting marks the node's content may carry, by name and
    /// space-separated: `marks("bold italic")`, or `marks("")` for none
    /// (ProseMirror's `marks` on a node spec). A mark applied over a
    /// range skips the content of a node that does not allow it, typing
    /// inside one does not carry it, and the node's toggle state ignores
    /// that content (row 18). Default: every mark.
    ///
    /// What the node itself carries is a separate question: a node that
    /// is not an [`Self::atom`] never carries a mark (its tokens carry
    /// none, as a ProseMirror inline node with content takes none from
    /// `addMark`), and an atom one carries a mark when its parent allows
    /// it.
    #[must_use]
    pub fn marks(mut self, names: &str) -> InlineSpec {
        self.marks = Some(names.split_whitespace().map(str::to_owned).collect());
        self
    }

    /// Whether the content of a node of this type may carry the
    /// formatting mark `name` ([`Self::marks`]).
    pub fn allows_mark(&self, name: &str) -> bool {
        self.marks.as_ref().is_none_or(|marks| marks.contains(name))
    }

    /// For an [`Self::atom`] type: whether a mark toggled over a range
    /// that covers a node whole goes on its content too, or only on the
    /// node (ProseMirror's `toggleMark` option `enterInlineAtoms`, here a
    /// property of the type). Default `true`. A selection inside the
    /// node marks its text either way; a type that is not an atom always
    /// has its content marked, and never carries the mark itself.
    #[must_use]
    pub fn enter_on_toggle(mut self, on: bool) -> InlineSpec {
        self.enter_on_toggle = on;
        self
    }

    /// What a paste makes of a node of this type that the copy cut
    /// through ([`PasteOpen`], default [`PasteOpen::Fit`], ProseMirror's
    /// answer).
    #[must_use]
    pub fn paste_open(mut self, how: PasteOpen) -> InlineSpec {
        self.paste_open = how;
        self
    }

    /// What Backspace just after the node's close token does, and Delete
    /// just before its open token ([`DeleteFromOutside`], default
    /// [`DeleteFromOutside::DeleteNode`], ProseMirror's answer).
    #[must_use]
    pub fn delete_from_outside(mut self, how: DeleteFromOutside) -> InlineSpec {
        self.delete_from_outside = how;
        self
    }

    /// What Backspace just after the node's open token does, and Delete
    /// just before its close token ([`InnerEdge`], default
    /// [`InnerEdge::Nothing`]).
    #[must_use]
    pub fn delete_at_inner_edge(mut self, how: InnerEdge) -> InlineSpec {
        self.delete_at_inner_edge = how;
        self
    }

    /// What Enter inside the node does ([`OnSplit`], default
    /// [`OnSplit::Split`], ProseMirror's answer).
    #[must_use]
    pub fn on_split(mut self, how: OnSplit) -> InlineSpec {
        self.on_split = how;
        self
    }

    /// The spec of attribute `key`.
    pub fn attr_spec(&self, key: &str) -> Option<&AttrSpec> {
        self.attrs.iter().find(|a| a.key == key)
    }

    fn generatable(&self) -> bool {
        self.attrs.iter().all(|attr| attr.default.is_some())
    }
}

/// Why a schema could not be built or a value does not fit it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SchemaError {
    /// A block type with this name is already in the schema.
    DuplicateBlock(String),
    /// A mark type with this name is already in the schema.
    DuplicateMark(String),
    /// A name the schema cannot use (empty, or a mark name containing `:`).
    InvalidName(String),
    /// No block type with this name.
    UnknownBlock(String),
    /// No mark type with this name.
    UnknownMark(String),
    /// A block's `parents` names a type that may not be a parent.
    NotAParent {
        /// The block type being validated.
        block: String,
        /// The offending parent name.
        parent: String,
    },
    /// A container was used as a block of its own.
    ContainerAsBlock(String),
    /// A block type that cannot be the default block: it holds no text
    /// (an atom), or one of its attributes has no default, which a fresh
    /// document's first block and the block Enter makes, both made from
    /// nothing, could not supply.
    NotADefaultBlock(String),
    /// A required attribute is absent.
    MissingAttr {
        /// The block or mark type.
        owner: String,
        /// The attribute key.
        key: String,
    },
    /// An attribute the type does not declare.
    UnknownAttr {
        /// The block or mark type.
        owner: String,
        /// The attribute key.
        key: String,
    },
    /// A cell attribute (`crate::model::tables::CELL_ATTRS`) on a block that
    /// is not inside a table container, where it means nothing.
    CellAttrOutsideTable {
        /// The block type being validated.
        block: String,
        /// The offending attribute key.
        key: String,
    },
    /// An attribute value the spec refuses.
    InvalidAttr {
        /// The block or mark type.
        owner: String,
        /// The attribute key.
        key: String,
        /// Why.
        reason: String,
    },
    /// A spec whose properties do not go together: an instanced type
    /// that is not a container, a container with attributes that is not
    /// instanced, an instanced container whose side objects would share
    /// their names with another family's.
    InvalidSpec {
        /// The block or mark type.
        name: String,
        /// Why.
        reason: String,
    },
    /// A block's chain names an [instanced](BlockSpec::instanced)
    /// container by its bare type name, without the instance id
    /// (`aside` where `aside:<id>` belongs).
    MissingInstanceId {
        /// The block type being validated.
        block: String,
        /// The bare container name.
        parent: String,
    },
    /// An inline container's content expression that does not parse,
    /// names a type or group the schema does not have, or has a required
    /// position nothing can be made for ([`crate::model::content`]).
    InvalidContent {
        /// The inline container type (empty for
        /// `Schema::parse_content`).
        name: String,
        /// The expression.
        expr: String,
        /// Why.
        reason: String,
    },
}

/// The child types of content expressions ([`crate::model::content`]):
/// `text` and `hard-break` (both in the group `inline`), every atom
/// family and every inline container type.
impl ContentTypes for Schema {
    fn is_type(&self, name: &str) -> bool {
        name == content::TEXT
            || name == content::HARD_BREAK
            || self.atomic_mark(name).is_some()
            || self.inline(name).is_some()
    }

    fn in_group(&self, name: &str, group: &str) -> bool {
        if name == content::TEXT || name == content::HARD_BREAK {
            return group == content::INLINE;
        }
        let has = |groups: &[String]| groups.iter().any(|g| g == group);
        if let Some(spec) = self.atomic_mark(name) {
            return has(&spec.groups);
        }
        self.inline(name).is_some_and(|spec| has(&spec.groups))
    }

    fn every_type(&self) -> Vec<(String, bool)> {
        let mut out = vec![
            (content::TEXT.to_owned(), false),
            (content::HARD_BREAK.to_owned(), true),
        ];
        out.extend(
            self.instanced
                .values()
                .filter(|spec| spec.atomic)
                .map(|spec| (spec.name.clone(), true)),
        );
        out.extend(
            self.inlines()
                .map(|spec| (spec.name.clone(), spec.generatable())),
        );
        out
    }
}

struct Declaring<'a> {
    schema: &'a Schema,
    spec: &'a InlineSpec,
}

impl ContentTypes for Declaring<'_> {
    fn is_type(&self, name: &str) -> bool {
        name == self.spec.name || self.schema.is_type(name)
    }

    fn in_group(&self, name: &str, group: &str) -> bool {
        if name == self.spec.name {
            return self.spec.groups.iter().any(|g| g == group);
        }
        self.schema.in_group(name, group)
    }

    fn every_type(&self) -> Vec<(String, bool)> {
        let mut out = self.schema.every_type();
        out.retain(|(name, _)| *name != self.spec.name);
        out.push((self.spec.name.clone(), self.spec.generatable()));
        out
    }
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchemaError::DuplicateBlock(n) => write!(f, "block type {n:?} is already defined"),
            SchemaError::DuplicateMark(n) => write!(f, "mark type {n:?} is already defined"),
            SchemaError::InvalidName(n) => write!(f, "{n:?} is not a valid schema name"),
            SchemaError::UnknownBlock(n) => write!(f, "unknown block type {n:?}"),
            SchemaError::UnknownMark(n) => write!(f, "unknown mark type {n:?}"),
            SchemaError::NotAParent { block, parent } => {
                write!(f, "block type {block:?} cannot be inside {parent:?}")
            }
            SchemaError::ContainerAsBlock(n) => {
                write!(f, "{n:?} is a container and cannot be a block of its own")
            }
            SchemaError::NotADefaultBlock(n) => write!(
                f,
                "{n:?} cannot be the default block: it must hold text and need no attribute without a default"
            ),
            SchemaError::MissingAttr { owner, key } => {
                write!(f, "{owner:?} requires attribute {key:?}")
            }
            SchemaError::UnknownAttr { owner, key } => {
                write!(f, "{owner:?} has no attribute {key:?}")
            }
            SchemaError::CellAttrOutsideTable { block, key } => write!(
                f,
                "{block:?} is not in a table, so it cannot carry the cell attribute {key:?}"
            ),
            SchemaError::InvalidAttr { owner, key, reason } => {
                write!(f, "{owner:?}.{key}: {reason}")
            }
            SchemaError::InvalidSpec { name, reason } => write!(f, "{name:?}: {reason}"),
            SchemaError::MissingInstanceId { block, parent } => write!(
                f,
                "block type {block:?} names the instanced container {parent:?} without an id"
            ),
            SchemaError::InvalidContent { name, expr, reason } => {
                write!(f, "{name:?}: {reason} (in content expression '{expr}')")
            }
        }
    }
}

impl std::error::Error for SchemaError {}

/// The block and mark types a document may hold. See the module docs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    blocks: BTreeMap<String, BlockSpec>,
    marks: BTreeMap<String, MarkSpec>,
    instanced: BTreeMap<String, MarkSpec>,
    inlines: BTreeMap<String, InlineSpec>,
    default_block: String,
    link_protocols: Vec<String>,
}

impl Schema {
    /// A schema with one block type, the default one (what a fresh
    /// document's root block is, what Enter creates after a heading, what a
    /// lifted top-level list item becomes).
    ///
    /// # Errors
    ///
    /// Those blocks are made from nothing, so the default block has to
    /// hold text and need nothing a caller would have to supply:
    /// [`SchemaError::InvalidName`] for an empty name (as
    /// [`Self::add_block`] refuses one), [`SchemaError::ContainerAsBlock`]
    /// for a container, and [`SchemaError::NotADefaultBlock`] for an atom
    /// or a type with an attribute that has no default.
    pub fn new(default_block: BlockSpec) -> Result<Schema, SchemaError> {
        let name = default_block.name.clone();
        if name.is_empty() {
            return Err(SchemaError::InvalidName(name));
        }
        match default_block.content {
            BlockContent::Container => return Err(SchemaError::ContainerAsBlock(name)),
            BlockContent::Atom => return Err(SchemaError::NotADefaultBlock(name)),
            BlockContent::Text => {}
        }
        if default_block
            .attrs
            .iter()
            .any(|attr| attr.default.is_none())
        {
            return Err(SchemaError::NotADefaultBlock(name));
        }
        let mut blocks = BTreeMap::new();
        blocks.insert(name.clone(), default_block);
        Ok(Schema {
            blocks,
            marks: BTreeMap::new(),
            instanced: BTreeMap::new(),
            inlines: BTreeMap::new(),
            default_block: name,
            link_protocols: Vec::new(),
        })
    }

    /// Paragraph, heading, blockquote, the table container, code block,
    /// the two list items and the two block atoms (`horizontal-rule`,
    /// `image`), plus the nine formatting marks. See [`builtin`] for the
    /// names. Paragraphs, headings and list items take an alignment
    /// ([`builtin::ALIGN`]); a code block keeps to the start. List items
    /// take a marker ([`builtin::MARKER`]), and numbered ones a start
    /// number and continued numbering ([`builtin::START`],
    /// [`builtin::CONTINUE`]). Paragraphs, headings and list items take a
    /// language ([`builtin::LANG`]), a direction ([`builtin::DIR`]), tab
    /// stops ([`builtin::TAB_STOPS`]) and a hanging indent
    /// ([`builtin::HANGING_INDENT`]).
    #[expect(
        clippy::missing_panics_doc,
        reason = "the expects state invariants of the built-in names; no argument reaches them"
    )]
    pub fn builtin() -> Schema {
        use builtin::*;
        let align = crate::model::Alignment::spec;
        let lang = || AttrSpec::new(LANG, AttrKind::Str).with_default("");
        let dir = crate::model::TextDirection::spec;
        let tabs = crate::model::TabStops::spec;
        let hang = crate::model::HangingIndent::spec;
        let mut schema = Schema::new(
            BlockSpec::text(PARAGRAPH)
                .attr(align())
                .attr(lang())
                .attr(dir())
                .attr(tabs())
                .attr(hang())
                .block_rules(),
        )
        .expect("a paragraph holds text and its attributes have defaults");
        let add = |schema: &mut Schema, spec: BlockSpec| {
            schema.add_block(spec).expect("built-in names are distinct");
        };
        add(
            &mut schema,
            BlockSpec::text(HEADING)
                .attr(AttrSpec::int_range("level", 1, 6).with_default(1_i64))
                .attr(align())
                .attr(lang())
                .attr(dir())
                .attr(tabs())
                .attr(hang())
                .enter(Enter::Default)
                .block_rules(),
        );
        add(&mut schema, BlockSpec::container(BLOCKQUOTE));
        add(&mut schema, BlockSpec::container(TABLE).table());
        add(
            &mut schema,
            BlockSpec::text(CODE_BLOCK)
                .attr(AttrSpec::new("language", AttrKind::Str).with_default(""))
                .enter(Enter::Newline)
                .code_like(),
        );
        let [start, continued] = crate::model::ListNumbering::specs();
        for (name, style, numbering) in [
            (BULLET_ITEM, ListStyle::Bullet, None),
            (ORDERED_ITEM, ListStyle::Number, Some((&start, &continued))),
        ] {
            let markers = match style {
                ListStyle::Bullet => &crate::model::ListMarker::BULLETS[..],
                ListStyle::Number => &crate::model::ListMarker::NUMBERS[..],
            };
            let mut spec = BlockSpec::text(name)
                .attr(align())
                .attr(lang())
                .attr(dir())
                .attr(tabs())
                .attr(hang())
                .attr(crate::model::ListMarker::spec(markers));
            if let Some((start, continued)) = numbering {
                spec = spec.attr(start.clone()).attr(continued.clone());
            }
            add(
                &mut schema,
                spec.list(style)
                    .can_be_parent()
                    .block_rules()
                    .enter_on_empty(EnterOnEmpty::Lift)
                    .backspace_at_start(BackspaceAtStart::Lift),
            );
        }
        add(&mut schema, BlockSpec::atom(HORIZONTAL_RULE));
        add(
            &mut schema,
            BlockSpec::atom(IMAGE)
                .attr(AttrSpec::new("src", AttrKind::Str))
                .attr(AttrSpec::new("alt", AttrKind::Str).with_default(""))
                .attr(AttrSpec::int_range("width", 0, i64::MAX).with_default(0_i64))
                .attr(AttrSpec::int_range("height", 0, i64::MAX).with_default(0_i64)),
        );
        for name in [BOLD, ITALIC, UNDERLINE, STRIKETHROUGH, SMALL_CAPS] {
            schema
                .add_mark(MarkSpec::flag(name))
                .expect("built-in names are distinct");
        }
        for (name, other) in [(SUPERSCRIPT, SUBSCRIPT), (SUBSCRIPT, SUPERSCRIPT)] {
            schema
                .add_mark(MarkSpec::flag(name).excludes([other]))
                .expect("built-in names are distinct");
        }
        schema
            .add_mark(MarkSpec::flag(CODE).exitable(true))
            .expect("built-in names are distinct");
        schema
            .add_mark(
                MarkSpec::with_attr(LINK, AttrSpec::new("href", AttrKind::Str))
                    .exitable(true)
                    .keep_on_split(false)
                    .toggle_extends_empty_range(true),
            )
            .expect("built-in names are distinct");
        schema
    }

    /// Add a block type.
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidName`] for an empty name, or an instanced
    /// container's name with a `:` (which separates it from the id),
    /// [`SchemaError::DuplicateBlock`] for a name the schema holds, and
    /// [`SchemaError::InvalidSpec`] for properties that do not go together:
    /// instanced or attributes on anything but a container, attributes on
    /// a container that is not instanced, an instanced table, or an
    /// instanced name an instanced mark family (or `table`) already
    /// uses for its side objects.
    pub fn add_block(&mut self, spec: BlockSpec) -> Result<&mut Schema, SchemaError> {
        if spec.name.is_empty() || (spec.instanced && spec.name.contains(':')) {
            return Err(SchemaError::InvalidName(spec.name));
        }
        if self.blocks.contains_key(&spec.name) {
            return Err(SchemaError::DuplicateBlock(spec.name));
        }
        self.check_container(&spec)?;
        self.blocks.insert(spec.name.clone(), spec);
        Ok(self)
    }

    fn check_container(&self, spec: &BlockSpec) -> Result<(), SchemaError> {
        let invalid = |reason: &str| {
            Err(SchemaError::InvalidSpec {
                name: spec.name.clone(),
                reason: reason.to_owned(),
            })
        };
        let container = spec.content == BlockContent::Container;
        if spec.instanced && !container {
            return invalid("only a container can be instanced");
        }
        if container && !spec.instanced && !spec.attrs.is_empty() {
            return invalid("a container keeps attributes only when it is instanced");
        }
        if spec.instanced && spec.table {
            return invalid("a table has an identity of its own and cannot be instanced");
        }
        if !spec.instanced && spec.attrs.iter().any(|a| a.kind == AttrKind::Text) {
            return invalid("a text attribute is kept only by an instanced container");
        }
        if spec.instanced
            && (self.instanced.contains_key(&spec.name)
                || format!("{}:", spec.name) == crate::model::tables::TABLE_OBJECT_PREFIX)
        {
            return invalid("its side objects would share their names with another family's");
        }
        Ok(())
    }

    /// Add a mark type (a plain mark or an instanced family; the two live
    /// in separate namespaces because their stored names never collide:
    /// an instance is always `<family>:<id>` and a plain name has no `:`).
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidName`] for an empty name or one with a `:`,
    /// [`SchemaError::DuplicateMark`] for a name its namespace holds, and
    /// [`SchemaError::InvalidSpec`] for an instanced family named as an
    /// instanced container is (their side objects would collide).
    pub fn add_mark(&mut self, spec: MarkSpec) -> Result<&mut Schema, SchemaError> {
        if spec.name.is_empty() || spec.name.contains(':') {
            return Err(SchemaError::InvalidName(spec.name));
        }
        if spec.instanced && self.blocks.get(&spec.name).is_some_and(|b| b.instanced) {
            return Err(SchemaError::InvalidSpec {
                name: spec.name,
                reason: "its side objects would share their names with an instanced container's"
                    .to_owned(),
            });
        }
        if spec.attr.as_ref().is_some_and(|a| a.kind == AttrKind::Text) {
            return Err(SchemaError::InvalidSpec {
                name: spec.name,
                reason: "a text attribute is kept only by an instanced container".to_owned(),
            });
        }
        if !spec.groups.is_empty() && !spec.atomic {
            return Err(SchemaError::InvalidSpec {
                name: spec.name,
                reason: "only an atom family joins content groups".to_owned(),
            });
        }
        if spec.inline_container {
            Self::check_inline_mark(&spec)?;
            if self.instanced.contains_key(&spec.name) {
                return Err(SchemaError::DuplicateMark(spec.name));
            }
            self.inlines
                .insert(spec.name.clone(), InlineSpec::container(spec.name.clone()));
        }
        let table = if spec.instanced {
            &mut self.instanced
        } else {
            &mut self.marks
        };
        if table.contains_key(&spec.name) {
            return Err(SchemaError::DuplicateMark(spec.name));
        }
        table.insert(spec.name.clone(), spec);
        Ok(self)
    }

    fn check_inline_mark(spec: &MarkSpec) -> Result<(), SchemaError> {
        let invalid = |reason: &str| {
            Err(SchemaError::InvalidSpec {
                name: spec.name.clone(),
                reason: reason.to_owned(),
            })
        };
        if spec.attr.is_some() {
            return invalid("an inline container's token stores its role, not an attribute");
        }
        if spec.atomic || spec.annotated {
            return invalid("an inline container is neither an atom nor a range annotation");
        }
        if format!("{}:", spec.name) == crate::model::tables::TABLE_OBJECT_PREFIX {
            return invalid("its side objects would share their names with a table's");
        }
        Ok(())
    }

    /// Add an **inline container** type ([`crate::model::inline`]): its
    /// spec, and the instanced mark family of its tokens under the same
    /// name ([`MarkSpec::inline_container`]).
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidName`] for an empty name or one with a `:`,
    /// [`SchemaError::DuplicateMark`] for a name an instanced mark family
    /// already has, and [`SchemaError::InvalidSpec`] for a name an
    /// instanced container (or `table`) uses for its side objects, or a
    /// text attribute, and [`SchemaError::UnknownMark`] for a name in
    /// [`InlineSpec::marks`] that is no formatting mark of the schema.
    pub fn add_inline(&mut self, spec: InlineSpec) -> Result<&mut Schema, SchemaError> {
        if spec.name.is_empty() || spec.name.contains(':') {
            return Err(SchemaError::InvalidName(spec.name));
        }
        let invalid = |reason: &str| {
            Err(SchemaError::InvalidSpec {
                name: spec.name.clone(),
                reason: reason.to_owned(),
            })
        };
        if spec.attrs.iter().any(|a| a.kind == AttrKind::Text) {
            return invalid("a text attribute is kept only by an instanced container");
        }
        if spec.name == content::TEXT || spec.name == content::HARD_BREAK {
            return Err(SchemaError::InvalidName(spec.name));
        }
        if let Some(expr) = &spec.content {
            let types = Declaring {
                schema: self,
                spec: &spec,
            };
            expr.check(&types)
                .map_err(|reason| SchemaError::InvalidContent {
                    name: spec.name.clone(),
                    expr: expr.source().to_owned(),
                    reason,
                })?;
        }
        if let Some(name) = spec.marks.iter().flatten().find(|name| {
            self.mark(name)
                .is_none_or(|mark| mark.instanced || mark.inline_container)
        }) {
            return Err(SchemaError::UnknownMark(name.clone()));
        }
        self.add_mark(MarkSpec::flag(spec.name.clone()).inline_container())?;
        self.inlines.insert(spec.name.clone(), spec);
        Ok(self)
    }

    /// Parse a content expression and check it against this schema, as
    /// [`Self::add_inline`] checks a type's ([`crate::model::content`]):
    /// ProseMirror's `ContentMatch.parse(expr, schema.nodes)`. What
    /// [`ContentExpr::start`] then matches with.
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidContent`] (with an empty `name`) for an
    /// expression that does not parse, names a type or group this schema
    /// does not have, or has a required position nothing can be made
    /// for.
    #[cfg(feature = "internals")]
    pub fn parse_content(&self, expr: &str) -> Result<ContentExpr, SchemaError> {
        let invalid = |expr: &str, reason: String| SchemaError::InvalidContent {
            name: String::new(),
            expr: expr.to_owned(),
            reason,
        };
        let parsed = ContentExpr::parse(expr).map_err(|e| invalid(&e.expr, e.reason))?;
        parsed.check(self).map_err(|reason| invalid(expr, reason))?;
        Ok(parsed)
    }

    /// Where the content of an inline container of type `name` starts
    /// ([`ContentMatch`]), or `None` for a type with no content
    /// expression (any content) or no such type.
    #[cfg(feature = "internals")]
    pub fn content_match(&self, name: &str) -> Option<ContentMatch<'_>> {
        Some(self.inline(name)?.content.as_ref()?.start(self))
    }

    pub(crate) fn has_content_rules(&self) -> bool {
        self.inlines().any(|spec| spec.content.is_some())
    }

    /// The spec of an inline container type.
    pub fn inline(&self, name: &str) -> Option<&InlineSpec> {
        self.instanced
            .get(name)
            .filter(|mark| mark.inline_container)
            .and(self.inlines.get(name))
    }

    /// Every inline container type, by name.
    pub fn inlines(&self) -> impl Iterator<Item = &InlineSpec> {
        self.inlines
            .values()
            .filter(|spec| self.inline(&spec.name).is_some())
    }

    pub(crate) fn has_inlines(&self) -> bool {
        self.inlines().next().is_some()
    }

    pub(crate) fn validate_inline_attrs(
        &self,
        name: &str,
        attrs: &BTreeMap<String, AttrValue>,
        complete: bool,
    ) -> Result<(), SchemaError> {
        let spec = self
            .inline(name)
            .ok_or_else(|| SchemaError::UnknownMark(name.to_owned()))?;
        for (key, value) in attrs {
            let attr = spec
                .attr_spec(key)
                .ok_or_else(|| SchemaError::UnknownAttr {
                    owner: name.to_owned(),
                    key: key.clone(),
                })?;
            attr.check(value)
                .map_err(|reason| SchemaError::InvalidAttr {
                    owner: name.to_owned(),
                    key: key.clone(),
                    reason,
                })?;
        }
        if complete
            && let Some(missing) = spec
                .attrs
                .iter()
                .find(|attr| attr.default.is_none() && !attrs.contains_key(&attr.key))
        {
            return Err(SchemaError::MissingAttr {
                owner: name.to_owned(),
                key: missing.key.clone(),
            });
        }
        Ok(())
    }

    /// Allow links to `scheme` (`"git"`, `"obsidian"`) beside the web,
    /// mail and phone schemes every schema allows: TipTap's Link
    /// `protocols` option. A link with an allowed scheme is kept on paste,
    /// written on copy, accepted by `SetLink` and `ToggleLink`, and found
    /// by the autolink and paste rules in its `scheme://` form.
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidName`] for a scheme that is not a letter
    /// followed by letters, digits, `+`, `.` or `-`.
    pub fn add_link_protocol(&mut self, scheme: &str) -> Result<&mut Schema, SchemaError> {
        let valid = scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
        if !valid {
            return Err(SchemaError::InvalidName(scheme.to_owned()));
        }
        let scheme = scheme.to_ascii_lowercase();
        if !self.link_protocols.contains(&scheme) {
            self.link_protocols.push(scheme);
        }
        Ok(self)
    }

    /// The link schemes [`Schema::add_link_protocol`] allowed, beside the
    /// default ones.
    pub fn link_protocols(&self) -> &[String] {
        &self.link_protocols
    }

    pub(crate) fn default_block_name(&self) -> &str {
        &self.default_block
    }

    /// The default block type.
    pub fn default_block(&self) -> &BlockSpec {
        &self.blocks[&self.default_block]
    }

    /// The spec of a block type.
    pub fn block(&self, name: &str) -> Option<&BlockSpec> {
        self.blocks.get(name)
    }

    /// Every block type, by name.
    pub fn blocks(&self) -> impl Iterator<Item = &BlockSpec> {
        self.blocks.values()
    }

    pub(crate) fn has_instanced_containers(&self) -> bool {
        self.blocks.values().any(|spec| spec.instanced)
    }

    /// The spec of a plain mark type.
    pub fn mark(&self, name: &str) -> Option<&MarkSpec> {
        self.marks.get(name)
    }

    /// Replace the mark type of `spec`'s name with `spec`: the one way to
    /// change a spec a schema already holds (a host tuning a built-in
    /// mark's [`MarkSpec::inclusive`] for its own document kind, say).
    /// The spec is checked as [`Schema::add_mark`] checks one.
    ///
    /// # Errors
    ///
    /// [`SchemaError::InvalidName`] for a name `add_mark` refuses, and
    /// [`SchemaError::UnknownMark`] when the schema holds no mark of that
    /// name in the spec's namespace (plain or instanced).
    pub fn replace_mark(&mut self, spec: MarkSpec) -> Result<&mut Schema, SchemaError> {
        if spec.name.is_empty() || spec.name.contains(':') {
            return Err(SchemaError::InvalidName(spec.name));
        }
        let table = if spec.instanced {
            &mut self.instanced
        } else {
            &mut self.marks
        };
        match table.get_mut(&spec.name) {
            Some(slot) => *slot = spec,
            None => return Err(SchemaError::UnknownMark(spec.name)),
        }
        Ok(self)
    }

    /// Every plain mark type, by name.
    pub fn marks(&self) -> impl Iterator<Item = &MarkSpec> {
        self.marks.values()
    }

    /// The spec of an instanced mark family. Plain marks and instanced
    /// families are named apart, so a family may share a plain mark's
    /// name; the spec says what kind of family it is
    /// ([`MarkSpec::annotated`], [`MarkSpec::atomic`]).
    pub fn instanced_mark(&self, family: &str) -> Option<&MarkSpec> {
        self.instanced.get(family)
    }

    /// Every instanced mark family.
    #[cfg(feature = "internals")]
    pub fn instanced_marks(&self) -> impl Iterator<Item = &MarkSpec> {
        self.instanced.values()
    }

    pub(crate) fn annotation_marks(&self) -> impl Iterator<Item = &MarkSpec> {
        self.instanced
            .values()
            .filter(|spec| spec.annotated && !spec.atomic)
    }

    pub(crate) fn instance_id_of(&self, stored: &str) -> Option<InstanceId> {
        self.instance_of(stored)
            .map(|(family, id, _)| (family, id))
            .or_else(|| self.inline_instance(stored))
            .map(|(family, id)| InstanceId::from_parts(family, id))
    }

    pub(crate) fn mark_for_stored_name(&self, stored: &str) -> Option<&MarkSpec> {
        match stored.split_once(':') {
            Some((family, _)) => self.instanced.get(family),
            None => self.marks.get(stored),
        }
    }

    pub(crate) fn exitable_for(&self, stored: &str) -> bool {
        self.mark_for_stored_name(stored)
            .is_some_and(|spec| spec.exitable)
    }

    pub(crate) fn list_depth(&self, block: &crate::model::blocks::Block) -> usize {
        block
            .parents
            .iter()
            .filter(|name| {
                self.parent_spec(name)
                    .is_some_and(|spec| spec.list.is_some())
            })
            .count()
    }

    pub(crate) fn read_block(
        &self,
        mut block: crate::model::blocks::Block,
    ) -> crate::model::blocks::Block {
        let Some(spec) = self.block(&block.type_name) else {
            return block;
        };
        let in_table = self.table_container(&block).is_some();
        block.attrs.retain(|key, _| {
            spec.attr_spec(key).is_some()
                || (in_table && crate::model::tables::cell_attr_spec(key).is_some())
        });
        block
    }

    pub(crate) fn table_container<'a>(
        &self,
        block: &'a crate::model::blocks::Block,
    ) -> Option<&'a str> {
        block
            .parents
            .iter()
            .rev()
            .find(|name| self.parent_spec(name).is_some_and(|spec| spec.table))
            .map(String::as_str)
    }

    pub(crate) fn table_level(&self, block: &crate::model::blocks::Block) -> Option<usize> {
        block
            .parents
            .iter()
            .rposition(|name| self.parent_spec(name).is_some_and(|spec| spec.table))
    }

    /// `mark` as a document reads it back: without an attribute that
    /// holds its declared default.
    ///
    /// A mark stores one value, and a mark set without its defaulted
    /// attribute stores the default, so `Mark::flag("spoiler")` and the
    /// same mark spelled with `revealed: false` are one mark on the text,
    /// and both read back as the first. Compare a mark of your own with
    /// what a document holds through this.
    pub fn normalize_mark(&self, mark: &crate::model::marks::Mark) -> crate::model::marks::Mark {
        let mut mark = mark.clone();
        if let Some(attr) = self.mark(&mark.name).and_then(|spec| spec.attr.as_ref())
            && attr.default.is_some()
            && mark.attrs.get(&attr.key) == attr.default.as_ref()
        {
            mark.attrs.remove(&attr.key);
        }
        mark
    }

    pub(crate) fn validate_mark(
        &self,
        mark: &crate::model::marks::Mark,
    ) -> Result<(), SchemaError> {
        if mark.name.is_empty() || mark.name.contains(':') {
            return Err(SchemaError::InvalidName(mark.name.clone()));
        }
        match self.mark(&mark.name) {
            Some(spec) => {
                for (key, value) in &mark.attrs {
                    let attr = spec
                        .attr
                        .as_ref()
                        .filter(|a| a.key == *key)
                        .ok_or_else(|| SchemaError::UnknownAttr {
                            owner: spec.name.clone(),
                            key: key.clone(),
                        })?;
                    attr.check(value)
                        .map_err(|reason| SchemaError::InvalidAttr {
                            owner: spec.name.clone(),
                            key: key.clone(),
                            reason,
                        })?;
                }
                if let Some(attr) = &spec.attr
                    && attr.default.is_none()
                    && !mark.attrs.contains_key(&attr.key)
                {
                    return Err(SchemaError::MissingAttr {
                        owner: spec.name.clone(),
                        key: attr.key.clone(),
                    });
                }
                Ok(())
            }
            None => match mark.attrs.keys().collect::<Vec<_>>().as_slice() {
                [] => Ok(()),
                [key] if *key == crate::model::marks::UNKNOWN_MARK_ATTR => Ok(()),
                [key, ..] => Err(SchemaError::UnknownAttr {
                    owner: mark.name.clone(),
                    key: (*key).clone(),
                }),
            },
        }
    }
}

impl Schema {
    pub_for_internals! {
        fn annotation_mark(&self, family: &str) -> Option<&MarkSpec> {
            self.instanced
                .get(family)
                .filter(|spec| spec.annotated && !spec.atomic)
        }

        fn instance_of<'a>(&self, stored: &'a str) -> Option<(&'a str, &'a str, InstanceKind)> {
            let (family, id) = stored.split_once(':')?;
            let kind = self.instanced.get(family)?.instance_kind()?;
            Some((family, id, kind))
        }

        fn validate_block(&self, block: &crate::model::blocks::Block) -> Result<(), SchemaError> {
            let spec = self
                .block(&block.type_name)
                .ok_or_else(|| SchemaError::UnknownBlock(block.type_name.clone()))?;
            if spec.content == BlockContent::Container {
                return Err(SchemaError::ContainerAsBlock(spec.name.clone()));
            }
            let in_table = self.table_container(block).is_some();
            for parent in &block.parents {
                match self.parent_spec(parent) {
                    Some(p) if p.instanced && self.container_instance(parent).is_none() => {
                        return Err(SchemaError::MissingInstanceId {
                            block: spec.name.clone(),
                            parent: parent.clone(),
                        });
                    }
                    Some(p) if p.can_be_parent => {}
                    _ => {
                        return Err(SchemaError::NotAParent {
                            block: spec.name.clone(),
                            parent: parent.clone(),
                        });
                    }
                }
            }
            for (key, value) in &block.attrs {
                let attr = match spec.attr_spec(key) {
                    Some(own) => own.clone(),
                    None => match crate::model::tables::cell_attr_spec(key) {
                        Some(cell) if in_table => cell,
                        Some(_) => {
                            return Err(SchemaError::CellAttrOutsideTable {
                                block: spec.name.clone(),
                                key: key.clone(),
                            });
                        }
                        None => {
                            return Err(SchemaError::UnknownAttr {
                                owner: spec.name.clone(),
                                key: key.clone(),
                            });
                        }
                    },
                };
                attr.check(value)
                    .map_err(|reason| SchemaError::InvalidAttr {
                        owner: spec.name.clone(),
                        key: key.clone(),
                        reason,
                    })?;
            }
            for attr in &spec.attrs {
                if attr.default.is_none() && !block.attrs.contains_key(&attr.key) {
                    return Err(SchemaError::MissingAttr {
                        owner: spec.name.clone(),
                        key: attr.key.clone(),
                    });
                }
            }
            if in_table {
                for key in crate::model::tables::REQUIRED_CELL_ATTRS {
                    if !block.attrs.contains_key(key) {
                        return Err(SchemaError::MissingAttr {
                            owner: spec.name.clone(),
                            key: key.to_owned(),
                        });
                    }
                }
            }
            Ok(())
        }

        fn container_instance<'a>(&self, entry: &'a str) -> Option<(&'a str, &'a str)> {
            let (name, id) = entry.split_once(':')?;
            (!id.is_empty() && self.blocks.get(name).is_some_and(|spec| spec.instanced))
                .then_some((name, id))
        }

        fn instance_of_mark<'a>(
            &self,
            stored: &'a str,
            value: &Scalar,
        ) -> Option<(&'a str, &'a str, InstanceKind)> {
            if let Some((family, id)) = self.inline_instance(stored) {
                let role = TokenRole::from_value(value)?;
                return Some((family, id, InstanceKind::Token(role)));
            }
            self.instance_of(stored)
        }

        fn inclusive_for(&self, stored: &str) -> bool {
            match self.mark_for_stored_name(stored) {
                Some(spec) => spec.inclusive,
                None => !stored.contains(':'),
            }
        }

        fn parent_spec(&self, entry: &str) -> Option<&BlockSpec> {
            if let Some(spec) = self.blocks.get(entry) {
                return Some(spec);
            }
            self.container_instance(entry)
                .and_then(|(name, _)| self.blocks.get(name))
        }

        fn validate_container_attrs(
            &self,
            name: &str,
            attrs: &BTreeMap<String, AttrValue>,
            complete: bool,
        ) -> Result<(), SchemaError> {
            let spec = self
                .block(name)
                .ok_or_else(|| SchemaError::UnknownBlock(name.to_owned()))?;
            if !spec.instanced {
                return Err(SchemaError::InvalidSpec {
                    name: name.to_owned(),
                    reason: "only an instanced container has attributes of its own".to_owned(),
                });
            }
            for (key, value) in attrs {
                let attr = spec
                    .attr_spec(key)
                    .ok_or_else(|| SchemaError::UnknownAttr {
                        owner: name.to_owned(),
                        key: key.clone(),
                    })?;
                attr.check(value)
                    .map_err(|reason| SchemaError::InvalidAttr {
                        owner: name.to_owned(),
                        key: key.clone(),
                        reason,
                    })?;
            }
            if complete
                && let Some(missing) = spec.attrs.iter().find(|attr| {
                    attr.default.is_none()
                        && attr.kind != AttrKind::Text
                        && !attrs.contains_key(&attr.key)
                })
            {
                return Err(SchemaError::MissingAttr {
                    owner: name.to_owned(),
                    key: missing.key.clone(),
                });
            }
            Ok(())
        }

        fn has_text_attrs(&self) -> bool {
            self.blocks
                .values()
                .any(|spec| spec.attrs.iter().any(|a| a.kind == AttrKind::Text))
        }

        fn expansion_for(&self, stored: &str) -> Expansion {
            match self.mark_for_stored_name(stored) {
                Some(spec) => spec.expansion,
                None if stored.contains(':') => Expansion::None,
                None => Expansion::After,
            }
        }

        fn atomic_instance<'a>(&self, stored: &'a str) -> Option<(&'a str, &'a str)> {
            match self.instance_of(stored) {
                Some((family, id, InstanceKind::Atomic)) => Some((family, id)),
                _ => None,
            }
        }

        fn atomic_mark(&self, family: &str) -> Option<&MarkSpec> {
            self.instanced.get(family).filter(|spec| spec.atomic)
        }

        fn inline_instance<'a>(&self, stored: &'a str) -> Option<(&'a str, &'a str)> {
            let (family, id) = stored.split_once(':')?;
            self.instanced
                .get(family)
                .is_some_and(|spec| spec.inline_container)
                .then_some((family, id))
        }

        fn keep_on_split_for(&self, stored: &str) -> bool {
            match self.mark_for_stored_name(stored) {
                Some(spec) => spec.keep_on_split,
                None => !stored.contains(':'),
            }
        }
    }
}

impl Default for Schema {
    fn default() -> Schema {
        Schema::builtin()
    }
}

/// The names in the built-in schema. Block names follow
/// the Automerge ProseMirror bridge's `basicSchema` so documents interoperate with
/// the web tooling.
pub mod builtin {
    /// The default block.
    pub const PARAGRAPH: &str = "paragraph";
    /// A heading; attribute `level` 1 through 6.
    pub const HEADING: &str = "heading";
    /// A quotation: a container, appears only in `parents`.
    pub const BLOCKQUOTE: &str = "blockquote";
    /// The table container: a cell's blocks name it in their `parents`
    /// and carry the cell attributes ([`crate::model::tables`]).
    pub const TABLE: &str = "table";
    /// A preformatted code block.
    pub const CODE_BLOCK: &str = "code-block";
    /// A bulleted list item.
    pub const BULLET_ITEM: &str = "unordered-list-item";
    /// A numbered list item.
    pub const ORDERED_ITEM: &str = "ordered-list-item";
    /// A horizontal rule: a block atom, no attributes, `<hr>` in HTML.
    pub const HORIZONTAL_RULE: &str = "horizontal-rule";
    /// An image: a block atom with `src` (required), `alt`, `width` and
    /// `height`; `<img>` in HTML.
    pub const IMAGE: &str = "image";
    /// Bold.
    pub const BOLD: &str = "bold";
    /// Italic.
    pub const ITALIC: &str = "italic";
    /// Underline.
    pub const UNDERLINE: &str = "underline";
    /// Strikethrough.
    pub const STRIKETHROUGH: &str = "strikethrough";
    /// Superscript: set smaller and raised, `<sup>` in HTML. Excludes
    /// [`SUBSCRIPT`].
    pub const SUPERSCRIPT: &str = "superscript";
    /// Subscript: set smaller and lowered, `<sub>` in HTML. Excludes
    /// [`SUPERSCRIPT`].
    pub const SUBSCRIPT: &str = "subscript";
    /// Small capitals: lowercase letters drawn as capitals the height of
    /// a lowercase letter, `font-variant: small-caps` in HTML.
    pub const SMALL_CAPS: &str = "small-caps";
    /// Inline code.
    pub const CODE: &str = "code";
    /// A link; attribute `href`.
    pub const LINK: &str = "link";
    /// The attribute that sets a text block's rows across the column
    /// ([`crate::model::Alignment`]). Paragraphs, headings and list items
    /// take it.
    pub const ALIGN: &str = "align";
    /// The attribute that says which way a text block's paragraph runs
    /// ([`crate::model::TextDirection`]): left to right, right to left, or,
    /// absent, decided by its first strong character. Paragraphs, headings
    /// and list items take it.
    pub const DIR: &str = "dir";
    /// The attribute that names a text block's language, as a BCP 47 tag
    /// (`en-US`, `de`), as HTML's `lang` does. A block without it is in the
    /// page's language ([`crate::view::typography::Typography::language`]).
    pub const LANG: &str = "lang";
    /// The attribute that holds a text block's own tab stops
    /// ([`crate::model::TabStops`]). A block without it has a stop at every
    /// multiple of [`crate::view::typography::Typography::tab_size`].
    /// Paragraphs, headings and list items take it.
    pub const TAB_STOPS: &str = "tab-stops";
    /// The attribute that holds how far a text block's rows after its
    /// first hang in from it ([`crate::model::HangingIndent`]), as Word's
    /// hanging indent does. Paragraphs, headings and list items take it.
    pub const HANGING_INDENT: &str = "hanging-indent";
    /// The attribute that says what a list item's marker shows
    /// ([`crate::model::ListMarker`]): a number style on a numbered item,
    /// a bullet shape on a bulleted one. Absent, the page's marker for the
    /// item's depth.
    pub const MARKER: &str = "marker";
    /// The attribute that gives a numbered list item its number, an
    /// integer from 0 ([`crate::model::ListNumbering::StartAt`]). The
    /// items after it count on from it.
    pub const START: &str = "start";
    /// The attribute that makes a numbered list item that begins a list
    /// count on from the last numbered item at its depth before it
    /// ([`crate::model::ListNumbering::Continue`]), a boolean.
    pub const CONTINUE: &str = "continue";
}
