//! Surface configuration: what a given editing surface allows.
//!
//! One engine drives very different editing surfaces: a full rich text
//! editor, a notes field of paragraphs and headings typed exactly as
//! written, a comment box with formatting but no tables. A
//! [`SurfaceConfig`] is plain data saying which of the engine's
//! capabilities a surface allows. [`SurfaceConfig::rich_text`] turns
//! everything on; the builder methods ([`SurfaceConfig::blocks`],
//! [`SurfaceConfig::input_rules`], [`SurfaceConfig::formatting`],
//! [`SurfaceConfig::atoms`], [`SurfaceConfig::tables`],
//! [`SurfaceConfig::annotations`]) narrow it one switch each, and every
//! field is public for anything they do not cover.
//!
//! ```
//! # #[cfg(feature = "automerge")] {
//! use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
//! use proseframe::model::{Mark, builtin};
//!
//! // Paragraphs and headings, typed as written, no styling, no tables.
//! let config = SurfaceConfig::rich_text()
//!     .blocks([builtin::PARAGRAPH, builtin::HEADING])
//!     .input_rules(false)
//!     .formatting(false)
//!     .tables(false);
//! let mut editor = Editor::new(config);
//! editor.execute(Command::InsertText("# notes".into())).unwrap();
//! let first = editor.document().blocks().next().unwrap();
//! assert_eq!(first.block.type_name, builtin::PARAGRAPH);
//! editor.execute(Command::SelectAll).unwrap();
//! assert_eq!(
//!     editor.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD))).unwrap(),
//!     Outcome::Rejected(Rejection::FormattingDisabled),
//! );
//! # }
//! ```

use std::collections::BTreeSet;
use std::fmt;

use crate::model::{Block, ContainerId, InstanceId, Schema, SchemaError};

use crate::engine::keymap::{Keymap, Keystroke, Platform};

/// What one editing surface allows.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SurfaceConfig {
    /// A name for diagnostics (`"rich-text"` from [`Self::rich_text`]):
    /// the editor's `Debug` shows it, and nothing else reads it.
    pub name: String,
    /// Block type names the user may create, containers included: a
    /// block is allowed only when its own type *and* every type in its
    /// parent chain are in this set, which is how a surface that allows
    /// `paragraph` but not `blockquote` refuses a quotation (a
    /// `paragraph` whose parent is `blockquote`).
    /// Blocks of other types already in the document are left alone
    /// (Enter continues them, Backspace joins them) but
    /// [`crate::engine::Command::SetBlockType`] and the input rules refuse to
    /// create them.
    pub allowed_blocks: BTreeSet<String>,
    /// Whether the input rules (`# `, `- `, smart quotes, dashes, ...)
    /// run inside [`crate::engine::Command::InsertText`].
    pub input_rules: bool,
    /// Whether formatting commands (bold, italic, ..., clear) are allowed.
    /// Pasted formatting is dropped when off.
    pub formatting: bool,
    /// Whether **inline atoms** ([`crate::model::atoms`]) may be created
    /// and removed. A pasted atom becomes its fallback text when off, so
    /// a surface that does not take citations still keeps what one said.
    ///
    /// A gate of its own rather than a use of [`Self::formatting`]: an
    /// atom is *content*, not a way of showing content. A plain-text
    /// surface has formatting off because its text is not styled, which
    /// says nothing about whether the user may insert a mention or a
    /// citation into it; and a surface may well want rich text without
    /// letting the user insert inline objects it cannot render.
    pub atoms: bool,
    /// Whether **tables** ([`crate::model::tables`]) may be created and
    /// reshaped: [`crate::engine::Command::InsertTable`] and every row, column,
    /// merge, split and header command.
    ///
    /// A gate of its own, for the reason [`Self::atoms`] has one: a
    /// table is content, not a way of showing content. A field for short
    /// messages may have no use for tables where a document editor does,
    /// and neither says anything about formatting. Typing *inside* a
    /// table a document already holds is never gated — the blocks are
    /// ordinary blocks — so a surface that cannot make tables can still
    /// read and edit one a co-author made.
    pub tables: bool,
    /// The **annotation kinds** ([`crate::model::annotations`]) this
    /// surface may create and remove: any family a document's schema
    /// declares [`crate::model::MarkSpec::annotated`]. Pasted annotations
    /// of other kinds are dropped.
    ///
    /// A set rather than a flag, because unlike an atom an annotation is
    /// not one capability: a surface may well want comments without
    /// suggestions. Empty means none.
    pub annotations: BTreeSet<String>,
    /// The key bindings.
    pub keymap: Keymap,
}

impl SurfaceConfig {
    /// Everything on: every block type the built-in schema knows, input
    /// rules, formatting, inline atoms and tables. Keymap for the current
    /// platform.
    ///
    /// No annotation kinds: a document's schema declares those for
    /// purposes only the host knows (comments, suggestions, ...), so a
    /// surface names the ones it takes with [`Self::annotations`] or
    /// [`Self::every_annotation_of`]. A surface over a document with a
    /// schema of its own sets its blocks from [`Self::every_block_of`].
    pub fn rich_text() -> SurfaceConfig {
        SurfaceConfig::rich_text_for(Platform::current())
    }

    /// [`Self::rich_text`] with an explicit platform for the keymap.
    pub fn rich_text_for(platform: Platform) -> SurfaceConfig {
        SurfaceConfig {
            name: "rich-text".into(),
            allowed_blocks: SurfaceConfig::every_block_of(&Schema::builtin()),
            input_rules: true,
            formatting: true,
            atoms: true,
            tables: true,
            annotations: BTreeSet::new(),
            keymap: Keymap::defaults(platform),
        }
    }

    /// Only these block types may be created ([`Self::allowed_blocks`]),
    /// in place of whatever was allowed before.
    #[must_use]
    pub fn blocks<I, S>(mut self, names: I) -> SurfaceConfig
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_blocks = names.into_iter().map(Into::into).collect();
        self
    }

    /// Turn the input rules on or off ([`Self::input_rules`]).
    #[must_use]
    pub fn input_rules(mut self, on: bool) -> SurfaceConfig {
        self.input_rules = on;
        self
    }

    /// Turn formatting on or off ([`Self::formatting`]).
    #[must_use]
    pub fn formatting(mut self, on: bool) -> SurfaceConfig {
        self.formatting = on;
        self
    }

    /// Turn inline atoms on or off ([`Self::atoms`]).
    #[must_use]
    pub fn atoms(mut self, on: bool) -> SurfaceConfig {
        self.atoms = on;
        self
    }

    /// Turn tables on or off ([`Self::tables`]).
    #[must_use]
    pub fn tables(mut self, on: bool) -> SurfaceConfig {
        self.tables = on;
        self
    }

    /// Only these annotation kinds may be created and removed
    /// ([`Self::annotations`]), in place of whatever was allowed before.
    #[must_use]
    pub fn annotations<I, S>(mut self, kinds: I) -> SurfaceConfig
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.annotations = kinds.into_iter().map(Into::into).collect();
        self
    }

    /// Every block type name a schema knows, containers included: what
    /// [`Self::rich_text`] puts in [`Self::allowed_blocks`] for the
    /// built-in schema, and what a surface over a user-defined schema
    /// should use.
    pub fn every_block_of(schema: &Schema) -> BTreeSet<String> {
        schema.blocks().map(|spec| spec.name.clone()).collect()
    }

    /// True when this block may be created here: its own type and every
    /// container in its parent chain are allowed. An instanced
    /// container's entry (`aside:7f3c`) is allowed by its type name.
    pub fn allows_block(&self, block: &Block) -> bool {
        self.allows_block_name(&block.type_name)
            && block.parents.iter().all(|p| {
                self.allows_block_name(p)
                    || p.split_once(':')
                        .is_some_and(|(name, _)| self.allows_block_name(name))
            })
    }

    /// True when one block type name may be created here.
    pub fn allows_block_name(&self, name: &str) -> bool {
        self.allowed_blocks.contains(name)
    }

    /// True when annotations of this kind may be created and removed
    /// here ([`Self::annotations`]).
    pub fn allows_annotation(&self, kind: &str) -> bool {
        self.annotations.contains(kind)
    }

    /// Every annotation kind a schema declares: what a surface over a
    /// document that should take all of them uses.
    pub fn every_annotation_of(schema: &Schema) -> BTreeSet<String> {
        schema
            .annotation_marks()
            .map(|spec| spec.name.clone())
            .collect()
    }

    /// Replace the keymap.
    #[must_use]
    pub fn with_keymap(mut self, keymap: Keymap) -> SurfaceConfig {
        self.keymap = keymap;
        self
    }
}

/// Why a command was not carried out. Never a bug: the surface or the
/// document state simply does not permit it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Rejection {
    /// Formatting is off for this surface.
    FormattingDisabled,
    /// Inline atoms are off for this surface ([`SurfaceConfig::atoms`]).
    AtomsDisabled,
    /// Annotations of this kind are off for this surface
    /// ([`SurfaceConfig::annotations`]).
    AnnotationsDisabled(String),
    /// The document's schema does not declare this kind
    /// [`crate::model::MarkSpec::annotated`], so there is no such
    /// annotation to make.
    UnknownAnnotationKind(String),
    /// No annotation with this id.
    UnknownAnnotation(InstanceId),
    /// The document's schema does not declare this mark family
    /// [`crate::model::MarkSpec::atomic`], so there is no such atom to
    /// insert.
    UnknownAtomFamily(String),
    /// The document's schema does not declare this mark, so there is no
    /// such formatting to apply: a surface over a smaller schema refuses
    /// the shortcut for a mark it does not have.
    UnknownMark(String),
    /// No inline atom with this id.
    UnknownAtom(InstanceId),
    /// No inline container with this id: neither a token nor an
    /// attribute object ([`crate::engine::Command::RepairInline`]).
    UnknownInline(InstanceId),
    /// The derived inline tree refuses the edit, in the model's words
    /// ([`crate::model::ModelError::BadInlineEdit`]).
    InlineEdit(String),
    /// The edit would leave an inline container's content refused by its
    /// type's content expression ([`crate::model::InlineSpec::content`],
    /// [`crate::model::ModelError::InlineContent`]): text typed where the
    /// expression takes none, an atom it does not take there, a deletion
    /// of part of a node's content that the rest cannot stand without.
    /// Nothing changed.
    InlineContent {
        /// The node's type.
        family: String,
        /// The node, or `None` for one the command was making.
        id: Option<InstanceId>,
    },
    /// The command would split an inline container whose type refuses
    /// to be split ([`crate::model::InlineSpec::on_split`]): Enter inside
    /// it, or anything else that splits its block there. Nothing changed.
    InlineSplit {
        /// The node's type.
        family: String,
        /// The node.
        id: InstanceId,
    },
    /// The caret is in a block that holds no text (a block atom: a
    /// horizontal rule, an image), so there is nothing to type into.
    AtomBlock,
    /// Tables are off for this surface ([`SurfaceConfig::tables`]).
    TablesDisabled,
    /// The command needs the selection to be inside a table and it is
    /// not.
    NotInTable,
    /// A ported key handler declined the key (the original's `false`):
    /// nothing about this selection is that handler's business, and the
    /// caller should do what the key does anywhere else.
    NotThisHandler,
    /// The command needs a **cell selection** over more than one cell
    /// ([`crate::engine::CellSelection`]).
    NoCellSelection,
    /// The grid refuses the edit, in its own words: a merge over a
    /// rectangle a cell crosses, a split of a cell that spans nothing,
    /// a delete that would take every row or every column.
    TableEdit(String),
    /// The surface does not allow creating this block.
    BlockTypeNotAllowed(Block),
    /// The command needs a list item at the selection and there is none.
    NotAListItem,
    /// The command needs a non-empty selection.
    NothingSelected,
    /// The keystroke is not bound and not printable.
    Unbound(Keystroke),
    /// The command is not available while an IME composition is in progress.
    Composing,
    /// No composition is in progress.
    NotComposing,
    /// A link command was given no target and none could be inferred from
    /// the selected text. The view should ask the user for a URL and issue
    /// [`crate::engine::Command::SetLink`] with it.
    NoLinkTarget,
    /// A link command was given a target no link may have: a scheme other
    /// than the web, mail and phone ones (`javascript:`, `data:`,
    /// `vbscript:`, `file:` ...). TipTap's link extension refuses the same
    /// targets (`isAllowedUri`), and so do this engine's paste and copy.
    LinkTargetNotAllowed,
    /// Nothing at the selection can be lifted out of a container.
    NothingToLift,
    /// The selection is in list items and none of them can nest one
    /// level deeper: the first item of a list has no item above it to go
    /// under (prosemirror-schema-list's `sinkListItem` returns `false`).
    NothingToIndent,
    /// The selection is a **gap cursor** (prosemirror-gapcursor's
    /// `GapCursor`: a position between blocks with no text on either
    /// side, [`crate::engine::Selection::Gap`]), which this command has nothing
    /// to act on -- the reference's command returns `false` there.
    GapCursor,
    /// There is no neighboring block of the same type to join with.
    NothingToJoin,
    /// The command needs the caret inside a code block.
    NotInCodeBlock,
    /// Undo with nothing to undo (the reference's `undo` returns `false`,
    /// so a menu item is disabled and the key falls through).
    NothingToUndo,
    /// Redo with nothing to redo.
    NothingToRedo,
    /// The command would have had to retype text that **range
    /// annotations** cover — a comment, a highlight, any kind —
    /// which would give them new identities. No built-in command answers
    /// it: [`crate::engine::Command::TransformCase`] keeps the annotations
    /// over the words it recases. A plugin may still refuse with it.
    WouldDropAnnotations,
    /// The key would have reached into text the reader cannot see:
    /// Backspace at the start of a block right after a block hidden whole,
    /// or Delete at the end of one right before such a block, whose join
    /// would carry visible text into hidden text or hidden text into view
    /// ([`crate::engine::hidden`]).
    HiddenText,
    /// The edit reached a drawn run ([`crate::engine::drawn`]) and could
    /// not go on. Either the run's provider refused it
    /// ([`crate::engine::drawn::Materialized::Refused`]), or the provider
    /// left the run drawn and the key would have removed what is on the
    /// far side of it: Backspace from a run's end stop, Delete from its
    /// start stop, or either over a selection that holds a drawn run and
    /// no stored text. A drawn run is not in the document, so there is
    /// nothing of it to remove.
    DrawnText,
    /// [`crate::engine::Command::Custom`] named a command no feature on the
    /// document added ([`crate::document::Feature::command`]).
    UnknownCommand(String),
    /// A plugin refused the command, in its own words
    /// ([`crate::document::Plugin::allows`]).
    Plugin(String),
    /// No block of the document names this container instance
    /// ([`crate::engine::Command::SetContainerAttrs`]).
    UnknownContainer(ContainerId),
    /// The schema refuses a container command: the type is not an
    /// instanced container, or its spec refuses the attributes
    /// ([`crate::engine::Command::WrapInContainer`],
    /// [`crate::engine::Command::SetContainerAttrs`]).
    ContainerSchema(SchemaError),
    /// The selected blocks cannot be wrapped in a container where they
    /// stand, or the surface does not take the type
    /// ([`crate::engine::Command::WrapInContainer`], and the wrap of
    /// [`crate::engine::Command::ToggleBlockType`] with a wrapper, a
    /// quote toggled on in a list item's own paragraph).
    CannotWrap,
    /// No such node to move, no such place, a place inside the node
    /// itself, or a new chain the schema refuses
    /// ([`crate::engine::Command::MoveNode`]).
    CannotMove,
    /// No field where the attribute reference points: no side object of
    /// that name, or none holding a field text at the key
    /// ([`crate::engine::Command::EditTextAttr`]).
    UnknownField(crate::model::AttrRef),
    /// The document is not a field ([`crate::document::Field`]).
    NotBound,
    /// The document is read-only ([`crate::engine::Access::ReadOnly`]) and
    /// the command or the composition would write to it.
    ReadOnly,
    /// A command whose effect is [`crate::engine::Effect::Moves`] changed
    /// the document. What it wrote was rolled back.
    NotAMove,
    /// The input method's composition was canceled: its text is gone
    /// ([`crate::document::Plugin::finished`]).
    Canceled,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rejection::FormattingDisabled => write!(f, "formatting is disabled on this surface"),
            Rejection::AtomsDisabled => write!(f, "inline atoms are disabled on this surface"),
            Rejection::AnnotationsDisabled(kind) => {
                write!(f, "{kind} annotations are disabled on this surface")
            }
            Rejection::UnknownAnnotationKind(kind) => {
                write!(f, "{kind} is not an annotation kind in this schema")
            }
            Rejection::UnknownAnnotation(id) => write!(f, "no annotation {id}"),
            Rejection::UnknownAtomFamily(name) => {
                write!(f, "{name} is not an atom family in this schema")
            }
            Rejection::UnknownAtom(id) => write!(f, "no atom {id}"),
            Rejection::UnknownInline(id) => write!(f, "no inline container {id}"),
            Rejection::InlineEdit(why) => write!(f, "{why}"),
            Rejection::InlineContent { family, id } => match id {
                Some(id) => write!(f, "{id} does not take that content"),
                None => write!(f, "a {family} does not take that content"),
            },
            Rejection::InlineSplit { id, .. } => write!(f, "{id} cannot be split"),
            Rejection::UnknownMark(name) => write!(f, "{name} is not a mark in this schema"),
            Rejection::AtomBlock => write!(f, "this block holds no text"),
            Rejection::TablesDisabled => write!(f, "tables are disabled on this surface"),
            Rejection::NotInTable => write!(f, "the selection is not in a table"),
            Rejection::NotThisHandler => write!(f, "the key is not this handler's"),
            Rejection::NoCellSelection => write!(f, "no cells are selected"),
            Rejection::TableEdit(why) => write!(f, "{why}"),
            Rejection::BlockTypeNotAllowed(block) => match block.parent() {
                Some(parent) => write!(
                    f,
                    "block type {} within {parent} is not allowed on this surface",
                    block.type_name
                ),
                None => write!(
                    f,
                    "block type {} is not allowed on this surface",
                    block.type_name
                ),
            },
            Rejection::NotAListItem => write!(f, "the selection is not in a list item"),
            Rejection::NothingSelected => write!(f, "nothing is selected"),
            Rejection::Unbound(key) => write!(f, "{key} is not bound"),
            Rejection::Composing => write!(f, "not available during IME composition"),
            Rejection::NotComposing => write!(f, "no composition in progress"),
            Rejection::NoLinkTarget => write!(f, "no link target"),
            Rejection::LinkTargetNotAllowed => write!(f, "links may not point there"),
            Rejection::NothingToLift => write!(f, "nothing to lift"),
            Rejection::NothingToIndent => write!(f, "nothing to indent"),
            Rejection::GapCursor => write!(f, "the selection is a gap cursor"),
            Rejection::NothingToJoin => write!(f, "nothing to join"),
            Rejection::NotInCodeBlock => write!(f, "the caret is not in a code block"),
            Rejection::NothingToUndo => write!(f, "nothing to undo"),
            Rejection::NothingToRedo => write!(f, "nothing to redo"),
            Rejection::WouldDropAnnotations => {
                write!(f, "the selection carries range annotations")
            }
            Rejection::HiddenText => write!(f, "that would reach into hidden text"),
            Rejection::DrawnText => write!(f, "that would reach across drawn text"),
            Rejection::UnknownCommand(name) => write!(f, "no command named {name}"),
            Rejection::Plugin(reason) => f.write_str(reason),
            Rejection::UnknownContainer(id) => write!(f, "no container {id}"),
            Rejection::ContainerSchema(error) => write!(f, "{error}"),
            Rejection::CannotWrap => write!(f, "the selection cannot be wrapped there"),
            Rejection::CannotMove => write!(f, "that node cannot be moved there"),
            Rejection::UnknownField(attr) => write!(f, "no field at {attr}"),
            Rejection::NotBound => write!(f, "the editor is not bound to a field"),
            Rejection::ReadOnly => write!(f, "the document is read-only"),
            Rejection::NotAMove => write!(f, "a command that only moves wrote to the document"),
            Rejection::Canceled => write!(f, "the composition was canceled"),
        }
    }
}

impl std::error::Error for Rejection {}
