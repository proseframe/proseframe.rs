//! Commands and what executing one reports.

use std::collections::BTreeMap;
use std::fmt;

use crate::model::tablemap::CellRef;
use crate::model::{
    Annotation, AttrValue, Block, Change, ContainerId, InlineRepair, InstanceId, Mark, Payload,
    Range, TableId,
};

use crate::engine::clipboard::ClipboardPayload;
use crate::engine::config::Rejection;

/// How much a delete command removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Granularity {
    /// One extended grapheme cluster.
    Grapheme,
    /// To the nearest word boundary.
    Word,
}

/// The unit of a [`Command::MoveBy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MoveUnit {
    /// One extended grapheme cluster.
    Grapheme,
    /// To the end of the next word (forward) or the start of the previous
    /// word (backward).
    Word,
    /// To the end (forward) or start (backward) of the block; from there,
    /// to the end or start of the neighboring block.
    BlockBoundary,
    /// To the end (forward) or start (backward) of the document: a Mac's
    /// Cmd-Down and Cmd-Up (`moveToEndOfDocument:`), Ctrl-End and
    /// Ctrl-Home elsewhere.
    DocumentBoundary,
}

/// What [`Command::TransformCase`] does to the selected text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Case {
    /// Every character upper case.
    Upper,
    /// Every character lower case.
    Lower,
    /// The first letter of every word upper case, the rest lower case.
    Title,
}

/// Direction of movement or deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Toward the start of the document.
    Backward,
    /// Toward the end of the document.
    Forward,
}

/// What [`Command::SelectUnit`] selects around a position: what a double
/// click and a triple click select.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextUnit {
    /// A word (see `crate::engine::segmentation::word_at`).
    Word,
    /// The block's whole text.
    Block,
}

/// A command that names places in the text ([`crate::model::Place`],
/// [`crate::model::TextRange`]) rather than flat positions. Each runs as
/// the [`Command`] of the same name.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Placed {
    /// Delete the range's visible text, as [`Command::DeleteVisibleText`].
    DeleteVisibleText(crate::model::TextRange),
    /// Annotate a range, or the selection with `None`, as
    /// [`Command::Annotate`].
    Annotate {
        /// The range to annotate, or `None` for the selection.
        range: Option<crate::model::TextRange>,
        /// The kind and the payload.
        annotation: Annotation,
    },
    /// Put the head at `place`, as [`Command::MoveTo`]; `extend` keeps the
    /// anchor.
    MoveTo {
        /// Where the head goes.
        place: crate::model::Place,
        /// Keep the anchor where it is.
        extend: bool,
    },
    /// Select the node at `place`, as [`Command::SelectNode`]: with a
    /// `level`, the container of that level that starts at `place`'s
    /// block; without one, the inline atom or inline container that
    /// starts at `place`, or `place`'s block when it is a block atom.
    SelectNode {
        /// The node's place.
        place: crate::model::Place,
        /// The container's level, or `None` for an atom.
        level: Option<usize>,
    },
    /// Select the word or the block's text around `place`, as
    /// [`Command::SelectUnit`].
    SelectUnit {
        /// A place inside the thing to select.
        place: crate::model::Place,
        /// What to select.
        unit: TextUnit,
    },
}

impl From<Placed> for Command {
    fn from(placed: Placed) -> Command {
        Command::Placed(placed)
    }
}

impl Placed {
    fn effect(&self) -> Effect {
        match self {
            Placed::DeleteVisibleText(_) => Effect::Writes(Writes::Text),
            Placed::Annotate { .. } => Effect::Writes(Writes::Content),
            Placed::MoveTo { .. } | Placed::SelectNode { .. } | Placed::SelectUnit { .. } => {
                Effect::Moves
            }
        }
    }
}

/// Everything the engine can be asked to do. Line-based movement (up, down,
/// home, end, page) is not here: the view owns layout, computes the target
/// position and issues [`Command::MoveTo`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Command {
    /// Insert text at the caret, replacing the selection if there is one.
    /// A single typed character also runs the input rules when the surface
    /// enables them.
    InsertText(String),
    /// Delete before the caret (or the selection).
    DeleteBackward(Granularity),
    /// Delete after the caret (or the selection).
    DeleteForward(Granularity),
    /// Delete the **visible** text in a range and leave its hidden text
    /// where it is ([`crate::engine::hidden`]): what an implicit delete of
    /// a reach does, a delete to the start or the end of a line, in as
    /// many pieces as the hidden text cuts it into. The caret goes where
    /// the first piece was. Nothing hidden in the range: the same as
    /// selecting it and deleting. Nothing visible in it: nothing happens.
    DeleteVisibleText(Range),
    /// Insert a hard line break (a literal newline) inside the current
    /// block, TipTap's `setHardBreak`; in a code block it is
    /// [`Command::ExitCode`] instead. Shift-Enter and Mod-Enter, as
    /// TipTap binds them.
    InsertLineBreak,
    /// Insert a horizontal rule beside the caret's block, TipTap's
    /// `setHorizontalRule`
    /// (`extension-horizontal-rule/src/horizontal-rule.ts:64-119`).
    ///
    /// The selection is replaced, and the rule goes **where a pasted
    /// rule goes**: before the caret's block from its very start, after
    /// it from its very end, splitting it anywhere in between, and in
    /// place of a block that holds no text. The caret lands at the start
    /// of whatever follows the rule; when nothing does, an empty block
    /// is added after it, as TipTap's does, so a caret can get past it.
    ///
    /// Bound to no key, because TipTap binds it to none: the `---`
    /// input rule is the other way to a rule.
    InsertHorizontalRule,

    /// Enter.
    SplitBlock,
    /// Set the type, parents and attributes of every block the selection
    /// touches.
    SetBlockType(Block),
    /// [`Command::SetBlockType`], or back to the schema's default block
    /// when every touched block already is this one (TipTap's
    /// `toggleHeading` / `toggleBlockquote` / `toggleCodeBlock`). A list
    /// item type behaves like [`Command::ToggleList`].
    ToggleBlockType(Block),
    /// Set how every text block the selection touches sets its rows
    /// (TipTap's `setTextAlign`; CSS `text-align`, Word's paragraph
    /// alignment). Over a cell selection, every selected cell's blocks.
    /// [`crate::model::Alignment::Start`] takes the attribute away, so a
    /// block set back to the start is stored as it was before.
    ///
    /// Only blocks whose type declares [`crate::model::builtin::ALIGN`]
    /// change: a code block among them keeps to the start. A block keeps
    /// its alignment when a command changes its type, splits it or lifts
    /// it, as long as its new type declares the attribute too.
    ///
    /// Refused with [`Rejection::FormattingDisabled`] on a surface without
    /// formatting, and [`Rejection::NotThisHandler`] when no touched block
    /// takes an alignment.
    SetAlignment(crate::model::Alignment),
    /// Set which way every text block the selection touches runs (HTML's
    /// `dir`, Word's paragraph direction). Over a cell selection, every
    /// selected cell's blocks. [`crate::model::TextDirection::Auto`] takes
    /// the attribute away, so the block's first strong character decides
    /// again and the block is stored as it was before.
    ///
    /// Only blocks whose type declares [`crate::model::builtin::DIR`]
    /// change. A block keeps its direction when a command changes its
    /// type, splits it or lifts it, as long as its new type declares the
    /// attribute too.
    ///
    /// Not formatting: a surface with formatting off takes it, as it takes
    /// a pasted language. Refused with [`Rejection::NotThisHandler`] when
    /// no touched block takes a direction.
    SetTextDirection(crate::model::TextDirection),
    /// Set where the first numbered list item the selection touches takes
    /// its number from (HTML's `<ol start>` and `<li value>`; Word's
    /// "Restart numbering", "Set numbering value" and "Continue
    /// numbering"). [`crate::model::ListNumbering::Counted`] takes the
    /// numbering away from every numbered item the selection touches, so
    /// they count on as items with none do.
    ///
    /// Only items whose type declares [`crate::model::builtin::START`] and
    /// [`crate::model::builtin::CONTINUE`] change: in the built-in schema,
    /// numbered items. An item split off by Enter counts on and takes
    /// neither.
    ///
    /// Refused with [`Rejection::NotThisHandler`] when the selection
    /// touches no numbered item.
    SetListNumbering(crate::model::ListNumbering),
    /// Set what the markers of every list the selection touches show (CSS
    /// `list-style-type`, HTML's `<ol type>`, Word's number format and
    /// bullet). A list is a touched item with the items of the same type
    /// at its depth before and after it, up to a block that is not a list
    /// item or an item further out. `None` takes the marker away, so the
    /// items show the page's marker for their depth
    /// ([`crate::view::typography::Typography::number_markers`]).
    ///
    /// Only items whose type declares the marker change: a number style
    /// leaves bulleted items as they are, and a bullet shape numbered
    /// ones. Enter gives the new item the marker of the one it was split
    /// from.
    ///
    /// Refused with [`Rejection::NotThisHandler`] when no touched list
    /// takes the marker.
    SetListMarker(Option<crate::model::ListMarker>),
    /// Lift the blocks the selection touches one level out of their
    /// container: a nested list item outdents, a top-level list item or a
    /// blockquote becomes a paragraph (ProseMirror's `lift`).
    Lift,
    /// Join the block before the first block the selection touches into
    /// it (ProseMirror's `joinUp`).
    JoinUp,
    /// Join the block after the last block the selection touches into it
    /// (ProseMirror's `joinDown`).
    JoinDown,
    /// Select the node wrapping the selection (ProseMirror's
    /// `selectParentNode`): from a caret its block, from a block its
    /// item, then the list or quote, never the document. A node is
    /// selected as the range from its first marker to its last block's
    /// end.
    SelectParentBlock,
    /// A caret at the **start of the textblock** the selection starts in
    /// (prosemirror-commands' `selectTextblockStart`, `Ctrl-a` in both
    /// references' Mac keymaps). Refused with
    /// [`Rejection::NotThisHandler`] when the selection's start is not in
    /// a textblock (a selected rule, a cell selection).
    SelectTextblockStart,
    /// A caret at the **end of the textblock** the selection ends in
    /// (`selectTextblockEnd`, `Ctrl-e`); refused as
    /// [`Command::SelectTextblockStart`] is.
    SelectTextblockEnd,
    /// Leave a code block: the parent's default block right after it,
    /// with the caret in it (ProseMirror's `exitCode`). Bound to no key
    /// of its own: [`Command::InsertLineBreak`] runs it first, as
    /// TipTap's `setHardBreak` does.
    ExitCode,
    /// Nest the list items the selection touches one level deeper (Tab).
    /// At the start of a block right after a list, outside every item,
    /// move the block into the list's last item (TipTap's list keymap).
    IndentListItem,
    /// Tab for a surface where Tab types a tab, as in a word processor: at
    /// a caret outside every list item, [`Command::InsertText`] of `"\t"`,
    /// also at the start of a block right after a list, which stays out of
    /// it; anywhere else (a list item, a range, a selected node)
    /// [`Command::IndentListItem`], so a range is never typed over. In a
    /// table, Tab goes to the next cell, as it does from
    /// [`Command::IndentListItem`]. Bound to no key by default: bind it to
    /// `tab` in place of [`Command::IndentListItem`].
    IndentListItemOrInsertTab,
    /// Lift the list items the selection touches one level; a top-level
    /// item becomes a paragraph.
    OutdentListItem,
    /// TipTap's `toggleList` for this item type (`unordered-list-item`,
    /// `ordered-list-item`, or any type the schema gives a
    /// [`crate::model::ListStyle`]): inside a list of this kind, lift the
    /// items the selection is in one level; inside a list of another
    /// kind, change the whole list's kind; otherwise wrap the selected
    /// blocks in a new list, each paragraph opening an item.
    ToggleList(String),

    /// Toggle a mark over the selection, or as a stored mark when
    /// collapsed. The mark carries its attributes, so a link is
    /// `Mark::with_attr("link", "href", ..)`. Rejected with
    /// [`crate::engine::Rejection::UnknownMark`] for a mark the document's schema does
    /// not declare.
    ToggleFormat(Mark),
    /// Remove all formatting from the selection (stored: none, when collapsed).
    ClearFormatting,
    /// Link the selection to `href`, replacing any link already on it.
    /// Rejected when the selection is collapsed.
    SetLink {
        /// The target.
        href: String,
    },
    /// Remove every link mark touching the selection (which is widened to
    /// cover whole links, so the caret inside a link removes all of it).
    UnsetLink,
    /// [`Command::UnsetLink`] when the selection is already fully linked,
    /// else [`Command::SetLink`]. An empty `href` means "use the selected
    /// text when it looks like a URL", and is otherwise rejected with
    /// [`crate::engine::Rejection::NoLinkTarget`] so the view can prompt (this is
    /// what `mod-k` is bound to).
    ToggleLink {
        /// The target, or empty to infer one.
        href: String,
    },
    /// Recase the selected text, keeping its formatting and its range
    /// annotations.
    ///
    /// Undo changes back, in place, only the recased letters still there.
    /// Letters a peer typed among them or beside them stay where they
    /// are, a letter a peer deleted stays deleted, and each letter written
    /// back takes the range annotations its recased letter holds then, so
    /// a comment a peer moved off the word stays off. The letters written
    /// back get exactly the formatting they had. Redo is the same the
    /// other way.
    ///
    /// No store records a change of case: it writes the letters again.
    /// Typing, annotations and cursors made on another replica at the same
    /// moment as the change of case do not follow it, and a peer's undo of
    /// letters it wrote again does nothing.
    TransformCase(Case),

    /// Annotate a range: one mark `<kind>:<id>` and one payload beside
    /// the text ([`crate::model::annotations`]).
    ///
    /// One undo entry. Refused with
    /// [`Rejection::AnnotationsDisabled`] when the surface does not take
    /// this kind ([`crate::engine::SurfaceConfig::annotations`]),
    /// [`Rejection::UnknownAnnotationKind`] when the document's schema
    /// does not declare it, and [`Rejection::NothingSelected`] when
    /// there is no range to annotate.
    Annotate {
        /// The range to annotate, or `None` for the selection.
        range: Option<Range>,
        /// The kind and the payload.
        annotation: Annotation,
    },
    /// Remove a range annotation: its mark and its payload.
    RemoveAnnotation(InstanceId),

    /// Insert an inline atom of `family` at the caret, replacing the
    /// selection if there is one: one sentinel character, indivisible,
    /// with `meta` in its side object ([`crate::model::atoms`]).
    ///
    /// One undo entry, whatever the selection was. Refused with
    /// [`Rejection::AtomsDisabled`] when the surface does not take
    /// atoms and [`Rejection::UnknownAtomFamily`] when the document's
    /// schema does not declare the family atomic.
    InsertAtom {
        /// The schema's atomic mark family (`"citation"`, `"mention"`).
        family: String,
        /// Its metadata; the `text` key is the fallback text.
        meta: Payload,
    },
    /// Remove an inline atom: its sentinel and its metadata.
    RemoveAtom(InstanceId),

    /// Restore, unwrap or remove an inline container instance, whole or
    /// broken ([`InlineWriter::repair`](crate::document::InlineWriter::repair)): what a host
    /// decides for what [`Contents::inline_problems`](crate::model::Contents::inline_problems)
    /// reports, and the way to take a whole node away. One undo entry;
    /// the selection follows the text through the edit.
    ///
    /// Refused with [`Rejection::UnknownInline`] for an id with no token
    /// and no attributes, and [`Rejection::InlineEdit`] for a restore of
    /// an instance with no token left to restore it from.
    RepairInline {
        /// The instance.
        id: InstanceId,
        /// What to do with it.
        how: InlineRepair,
    },
    /// Leave the innermost inline container holding the selection: a
    /// caret just after its close token (`forward`) or just before its
    /// open token, on the nearest caret stop that way
    /// ([`crate::engine::stops`]). From a node selection of an inline
    /// container, that node; from one of an inline atom, the node holding
    /// it. ProseMirror has no such command (slice 0 of
    /// `docs/tickets/proseframe-inline-containers.md`, §6: there,
    /// `selectParentNode` and then an arrow).
    ///
    /// Refused with [`Rejection::NotThisHandler`] when no inline container
    /// holds the selection.
    ExitInline {
        /// After the node, rather than before it.
        forward: bool,
    },

    /// Wrap the blocks the selection touches in a new **instance** of the
    /// [instanced](crate::model::BlockSpec::instanced) container type
    /// `name`, holding `attrs` (ProseMirror's `wrapIn`, with TipTap's
    /// `UniqueID` minting the id). The new instance's id comes back in
    /// [`Applied::container`].
    ///
    /// The range wrapped is the selection's block range
    /// (`$from.blockRange($to)`): the whole siblings, in the innermost
    /// node holding both ends, that the selection touches. Refused with
    /// [`Rejection::CannotWrap`] where the reference's `findWrapping`
    /// finds no wrapping: the range's parent cannot hold a container
    /// there (a list, whose children are items; an item's first child,
    /// which must be a paragraph; a table, whose children are rows), or
    /// the surface does not take the type. Refused with
    /// [`Rejection::ContainerSchema`] for a type the schema does not
    /// declare an instanced container, or attributes its spec refuses
    /// (one without a default left out included).
    ///
    /// To put **new** content in a new instance, a host inserts the
    /// blocks and wraps them inside one [`Command::Custom`] handler, which
    /// is one undo entry.
    WrapInContainer {
        /// The container type.
        name: String,
        /// Its attributes; one left out takes its default.
        attrs: BTreeMap<String, AttrValue>,
    },
    /// Set some of a container instance's attributes
    /// (ProseMirror's `setNodeMarkup` of a wrapper): each key named is
    /// written on its own, and a key not named is left as it is. One
    /// undo entry, an ordinary edit of the document like any other
    /// command's; changes to one instance in quick succession group
    /// into one, as consecutive `setNodeMarkup` steps on one node do.
    ///
    /// Refused with [`Rejection::UnknownContainer`] when no block names
    /// the instance, and [`Rejection::ContainerSchema`] for attributes
    /// its spec refuses.
    SetContainerAttrs {
        /// The instance.
        container: ContainerId,
        /// The attributes to set.
        attrs: BTreeMap<String, AttrValue>,
    },
    /// Move a node to another place between blocks: what a drag of a
    /// selected node ends in (prosemirror-view's `drop` of a moved
    /// selection; `crate::engine::moving`). The node is a container, a
    /// block atom or a textblock ([`crate::engine::NodeRef`]); the place is
    /// a block boundary at a depth ([`crate::engine::Boundary`];
    /// [`crate::extension::layout::DocumentLayout::boundary_at`] finds the one
    /// under a point).
    ///
    /// The node keeps everything it is: its blocks' types, attributes and
    /// text with every mark on it, a container's id and with it its
    /// attributes, and what it holds. Only the chain above it changes, to
    /// the new parent's. A node that was all its parent held leaves the
    /// parent's default block behind. Afterwards the moved node is
    /// selected: a container or a block atom as a node, a textblock's
    /// text as a range. One undo entry, joined to no edit before or after
    /// it.
    ///
    /// A list item's own block names the item: it moves with what is
    /// nested under it.
    ///
    /// Refused with [`Rejection::CannotMove`] when there is no such node
    /// (nothing inside a table cell is one, and nothing that holds only
    /// some of a table's blocks, as when a merge leaves a table's rows
    /// in two containers), no such place (at a list's
    /// edge inside it, inside a table or between two of its blocks, past
    /// an item's start), when the place is
    /// inside the node itself, or when the schema refuses a moved block's
    /// new chain; and with [`Rejection::HiddenText`] when the node or the
    /// place is in hidden text.
    ///
    /// The move writes a copy and deletes the original. Undo moves back
    /// what the copy holds then: what a peer typed at its start, inside it
    /// or at its end, a block they split off inside it, their range
    /// annotations, and the block settings they wrote on it. The move's
    /// own change of chain goes back, and what a peer deleted from the
    /// copy stays deleted. Redo is the same move again.
    ///
    /// No store can move text, so the move and its undo each write the
    /// letters again. This replica's cursors follow them. Typing,
    /// annotations and cursors made on another replica at the same moment
    /// as the move or its undo do not: letters a peer types into the block
    /// while it moves stay where it was, and join the block before. A
    /// peer's undo of letters a move or its undo wrote again does nothing.
    MoveNode {
        /// The node.
        node: crate::engine::NodeRef,
        /// Where it goes.
        to: crate::engine::Boundary,
    },
    /// Move a **run** of sibling nodes to a place between blocks, as
    /// [`Command::MoveNode`] moves one: what a drag of a multi-block
    /// selection and a keyboard move do. The nodes are given in any order
    /// and must stand one right after the other with the same chain above
    /// each. A list item's own block names the item, which moves with
    /// what is nested under it. Afterwards a run of several is selected as
    /// text from its first block to its last, one node as `MoveNode`
    /// selects it. One undo entry, joined to no edit before or after it.
    ///
    /// Refused with [`Rejection::CannotMove`] when any node is not one or
    /// they are not such a run, and as `MoveNode` is refused otherwise.
    ///
    /// What undo moves back, and what a peer's edit made at the same
    /// moment or a peer's undo afterwards loses, is as for `MoveNode`.
    MoveNodes {
        /// The nodes.
        nodes: Vec<crate::engine::NodeRef>,
        /// Where they go.
        to: crate::engine::Boundary,
    },
    /// Edit a field by `splices`, each in the field's own character
    /// positions as the one before left them
    /// ([`crate::document::Edit::edit_text_attr`]): a container's text
    /// attribute or a named side object's field
    /// ([`crate::model::AttrRef`]). One undo entry, grouped as typing is:
    /// splices on one field that touch, inside the delay, join; a field's
    /// never join the body's or another field's. The selection is left
    /// where it is: a field is not flow content.
    ///
    /// What a field's edits become in the outer document
    /// ([`crate::document::Field::take_edits`]). Refused with
    /// [`Rejection::UnknownField`] when the field is not there, and
    /// [`Rejection::ContainerSchema`] for a value the attribute's spec
    /// refuses (a line break in a single-line field, more than its
    /// length); a splice past the field's end is an error.
    EditTextAttr {
        /// The field.
        attr: crate::model::AttrRef,
        /// The edits, in order.
        splices: Vec<crate::model::Splice>,
    },

    /// Insert an empty `rows` x `cols` table where the caret is, with
    /// the caret in its first cell ([`crate::model::tables`]).
    ///
    /// **Where**, as TipTap's `insertTable` has it
    /// (`extension-table/src/table/table.ts:422-436`, which is
    /// `tr.replaceSelectionWith(table)`): an empty block the caret is in
    /// is *replaced* by the table; otherwise the table goes beside that
    /// block — before it from its very start, after it from its very
    /// end, and splitting it anywhere in between.
    ///
    /// Refused with [`Rejection::TablesDisabled`] when the surface does
    /// not take tables.
    InsertTable {
        /// How many rows.
        rows: usize,
        /// How many columns.
        cols: usize,
        /// Whether the first row is a row of header cells (`<th>`),
        /// TipTap's `withHeaderRow`, whose default is `true`.
        header_row: bool,
    },
    /// Add a row above the selected cells (prosemirror-tables'
    /// `addRowBefore`).
    AddRowBefore,
    /// Add a row below the selected cells (`addRowAfter`).
    AddRowAfter,
    /// Add a column left of the selected cells (`addColumnBefore`).
    AddColumnBefore,
    /// Add a column right of the selected cells (`addColumnAfter`).
    AddColumnAfter,
    /// Delete every row the selection touches (`deleteRow`). Refused
    /// when that is every row the table has.
    DeleteRow,
    /// Delete every column the selection touches (`deleteColumn`).
    DeleteColumn,
    /// Delete the table around the selection (`deleteTable`).
    DeleteTable,
    /// Merge the selected cells into one (`mergeCells`). Needs a
    /// [`Command::SelectCells`] selection over more than one cell and a
    /// rectangle no cell crosses.
    MergeCells,
    /// Split the selected merged cell back into one cell per slot it
    /// covered (`splitCell`).
    SplitCell,
    /// Toggle whether the selected rows hold header cells
    /// (`toggleHeaderRow`).
    ToggleHeaderRow,
    /// Toggle whether the selected columns hold header cells
    /// (`toggleHeaderColumn`).
    ToggleHeaderColumn,
    /// Toggle whether the selected cells are header cells
    /// (`toggleHeaderCell`).
    ToggleHeaderCell,
    /// Move the caret to the next cell in reading order
    /// (`goToNextCell(1)`). Tab, inside a table.
    GoToNextCell,
    /// Move the caret to the previous cell (`goToNextCell(-1)`).
    /// Shift-Tab, inside a table.
    GoToPreviousCell,
    /// Set one cell attribute on every selected cell (`setCellAttr`).
    /// Refused when all of them already have that value, for any other
    /// key, and for a span that would reach past the table or over
    /// another cell.
    SetCellAttr {
        /// The attribute (`rowspan`, `colspan`, `header`).
        key: String,
        /// Its new value.
        value: AttrValue,
    },
    /// Select the rectangle of cells between the cells two document
    /// positions are in -- what a drag across a table produces.
    ///
    /// The selection snaps to the hull of the cells it touches, so a
    /// merged cell is always selected whole ([`crate::engine::CellSelection`]).
    SelectCells {
        /// A position in the anchor cell.
        anchor: usize,
        /// A position in the head cell.
        head: usize,
    },
    /// An arrow key as prosemirror-tables' key handlers take it
    /// (`arrow(axis, dir)`, and `shiftArrow(axis, dir)` when `extend`):
    /// out of a cell at its edge, a cell selection made or moved, a cell
    /// selection collapsed (`crate::engine::table_arrows`).
    ///
    /// Refused with [`Rejection::NotInTable`] when the original handler
    /// would return `false`, which is the caller's cue to move the caret
    /// as it would anywhere else. [`Command::MoveBy`] by a grapheme asks
    /// this first by itself; the variant exists for Up and Down, whose
    /// owner is the view.
    TableArrow {
        /// Left and Right, or Up and Down.
        axis: crate::model::tablemap::Axis,
        /// Which way.
        direction: Direction,
        /// Shift is held.
        extend: bool,
        /// prosemirror-view's `endOfTextblock(dir)`: for a vertical axis,
        /// whether the head is on its block's first (up) or last (down)
        /// visual line. Ignored for a horizontal one.
        end_of_textblock: bool,
    },
    /// A plain Up or Down as TipTap's **code block** takes it
    /// (`extension-code-block/src/code-block.ts:372-424`, its `ArrowUp`
    /// and `ArrowDown` shortcuts, `exitOnArrowUp` / `exitOnArrowDown`,
    /// both on by default): Up with a caret at the very start of a code
    /// block that opens the document puts an empty default block above
    /// it and the caret in it, the only way to get a caret above such a
    /// block; Down with a caret at the very end of a code block moves
    /// the caret to the selection nearest after it when a node follows
    /// in its parent, and opens the default block after it
    /// ([`Command::ExitCode`]) when nothing does.
    ///
    /// An extension's shortcut runs before the view's own arrow handling,
    /// so this is bound to `up` and `down` in the default keymap, and a
    /// view that moves by visual rows asks it before it moves. Refused
    /// with [`Rejection::NotThisHandler`] wherever the original returns
    /// `false`: a selection that is not a caret, a caret not in a code
    /// block, or not at its edge.
    CodeBlockArrow {
        /// Up ([`Direction::Backward`]) or Down ([`Direction::Forward`]).
        direction: Direction,
    },
    /// An arrow key as prosemirror-gapcursor's key handler takes it
    /// (`arrow(axis, dir)` in `src/index.ts`, bound to the four plain
    /// arrows; `crate::engine::gap_cursor`): from the edge of a textblock, from a
    /// node selection or from a gap cursor, the nearest **gap cursor**
    /// that way -- a position between blocks where no text is, before a
    /// rule or a table that opens the document, after one that ends it,
    /// between two adjacent ones ([`crate::engine::Selection::Gap`]).
    ///
    /// The plugin's keymap runs after prosemirror-tables' and before
    /// prosemirror-view's `captureKeyDown`, so this is asked between
    /// [`Command::TableArrow`] and [`Command::CaptureArrow`]. Refused with
    /// [`Rejection::NotThisHandler`] when the original handler would
    /// return `false`, and for a Shift- or Mod-arrow, which its keymap
    /// does not bind. [`Command::MoveBy`] by a grapheme asks this by
    /// itself; the variant exists for Up and Down, whose owner is the
    /// view.
    GapArrow {
        /// Left and Right, or Up and Down.
        axis: crate::model::tablemap::Axis,
        /// Which way.
        direction: Direction,
        /// Shift is held: the handler declines.
        extend: bool,
        /// prosemirror-view's `endOfTextblock(dir)`: for a vertical axis,
        /// whether the head is on its block's first (up) or last (down)
        /// visual line. Ignored for a horizontal one.
        end_of_textblock: bool,
    },
    /// An arrow key as prosemirror-view's **backdrop** handler takes it
    /// (`captureKeyDown`'s arrow branches: `selectHorizontally` and
    /// `selectVertically`; `crate::engine::capture_keys`): a rule or an image
    /// selected, a caret moved off one, a cell selection left for the
    /// selection beyond the table.
    ///
    /// Refused with [`Rejection::NotThisHandler`] when the original handler
    /// would return `false`, which is the caller's cue to move the caret
    /// as it would anywhere else -- by a visual row, or to the row's
    /// edge. [`Command::MoveBy`] by a grapheme asks this by itself,
    /// after [`Command::TableArrow`]; the variant exists for Up and
    /// Down and for Mod-Left and Mod-Right, whose owner is the view.
    CaptureArrow {
        /// Left and Right, or Up and Down.
        axis: crate::model::tablemap::Axis,
        /// Which way.
        direction: Direction,
        /// Shift is held.
        extend: bool,
        /// prosemirror-view's `endOfTextblock(dir)`: for a vertical axis,
        /// whether the head is on its block's first (up) or last (down)
        /// visual line. Ignored for a horizontal one, which
        /// `crate::engine::capture_keys` answers itself.
        end_of_textblock: bool,
    },

    /// One of the commands that name places in the text rather than flat
    /// positions: what code built on the document sends
    /// ([`crate::Document::execute`]). The editor turns it into the flat
    /// command it names before anything else sees it, plugins included,
    /// and refuses it with [`crate::model::ModelError::Place`] when a
    /// place's paragraph changed since it was read.
    Placed(Placed),
    /// Put the head at `pos` (the view calls this after hit testing);
    /// `extend` keeps the anchor.
    MoveTo {
        /// Target position (clamped to the legal range).
        pos: usize,
        /// Keep the anchor where it is.
        extend: bool,
    },
    /// Select the **node** at `pos` (`prosemirror-state`'s
    /// `NodeSelection.create(doc, pos)`, as a click on a leaf makes one:
    /// `prosemirror-view/src/input.ts` `selectClickedLeaf`): with no
    /// `level`, the block atom whose marker is at `pos` (a rule, an
    /// image), the inline atom whose sentinel is, or the inline container
    /// whose open token is, when its type is
    /// [`selectable`](crate::model::InlineSpec::selectable); with a `level`, the
    /// container at that level of the chain of the block whose marker is
    /// at `pos` ([`Contents::container_at`](crate::model::Contents::container_at)), which must
    /// start there and be [`selectable`](crate::model::BlockSpec::selectable).
    /// The selection becomes [`crate::engine::Selection::Node`].
    ///
    /// Over a selected container, as over a selected block atom, Enter
    /// is `createParagraphNear` (the parent's default block after it, or
    /// before it when it starts its parent and something follows), Backspace
    /// and Delete delete it, typing and a paste replace it, and copy and
    /// cut take it whole.
    ///
    /// Refused with [`Rejection::NotThisHandler`] when nothing selectable
    /// is there: text, a hard break (`selectable: false`), a block that
    /// holds text, a container that is not selectable or does not start
    /// at `pos`.
    SelectNode {
        /// The node's position: a block atom's marker, an inline atom's
        /// sentinel, an inline container's open token, or a container's
        /// first marker.
        pos: usize,
        /// The container's level, or `None` for an atom.
        level: Option<usize>,
    },
    /// A press in the space **between two blocks** (prosemirror-gapcursor's
    /// `handleClick`, `crate::engine::gap_cursor`): the gap cursor at `boundary`
    /// -- the index of the block after the gap, or the block count --
    /// when a gap cursor is valid there. The view asks this when the
    /// pointer is in the gap after a block and on no selectable leaf.
    ///
    /// Refused with [`Rejection::NotThisHandler`] when no gap cursor may
    /// stand at that boundary (two paragraphs), which is the view's cue
    /// to place the caret as it would anywhere else.
    ClickGap {
        /// The index of the block after the gap, or the block count.
        boundary: usize,
    },
    /// Put the head at `end`: a position and an offset into the run drawn
    /// there ([`crate::engine::drawn`]); `extend` keeps the anchor, offset
    /// and all. What the view issues for a press, a drag, a vertical move
    /// and a row's edge, all of which land among a drawn run's characters
    /// as among stored ones. The head stands on the stop at `end` or the
    /// nearest one (`crate::engine::stops`): inside a text run at a
    /// grapheme boundary, inside a chrome run at its nearer edge. With no
    /// run drawn at `end.pos` it is [`Command::MoveTo`].
    MoveToEnd {
        /// Target position and offset (the position clamped to the legal
        /// range).
        end: crate::engine::drawn::TextEnd,
        /// Keep the anchor where it is.
        extend: bool,
    },
    /// Move the head by a unit.
    MoveBy {
        /// What to move by.
        unit: MoveUnit,
        /// Which way.
        direction: Direction,
        /// Keep the anchor where it is.
        extend: bool,
    },
    /// Select the whole document.
    SelectAll,
    /// Select the word or the block's text around `pos`, trimmed of
    /// whitespace: a double click and a triple click.
    SelectUnit {
        /// A position inside the thing to select.
        pos: usize,
        /// What to select.
        unit: TextUnit,
    },
    /// [`Command::SelectUnit`] at an end with an offset into the run drawn
    /// at its position ([`crate::engine::drawn`]): a double click among a
    /// drawn run's characters selects the word they are in, drawn
    /// characters and stored ones alike.
    SelectUnitAt {
        /// An end inside the thing to select.
        end: crate::engine::drawn::TextEnd,
        /// What to select.
        unit: TextUnit,
    },

    /// Undo the last entry and restore its recorded selection.
    Undo,
    /// Redo.
    Redo,

    /// Copy the selection; the payload comes back in the outcome.
    Copy,
    /// Copy the selection and delete it.
    Cut,
    /// Insert a payload at the selection.
    Paste(ClipboardPayload),

    /// Run the command a feature added under this name
    /// ([`crate::document::Feature::command`]), with these arguments.
    ///
    /// The command is plain data — a name and a small attribute map — so
    /// it stays `Clone + PartialEq + Debug` and a keymap that binds it
    /// can be written down and read back by name. An unregistered name is
    /// [`Rejection::UnknownCommand`], never an error.
    Custom {
        /// The registered handler's name.
        name: String,
        /// Its arguments.
        args: CommandArgs,
    },
}

/// What a command does to the document: whether it only moves, steps
/// through history, writes, or moves in some states and writes in
/// others ([`Command::effect`]).
///
/// A read-only document ([`Access::ReadOnly`]) runs what moves and
/// refuses the rest. The engine holds every command to its effect: a
/// command whose effect is [`Effect::Moves`] that changes the document is
/// rolled back and refused with [`Rejection::NotAMove`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Effect {
    /// The selection or the clipboard only.
    Moves,
    /// [`Command::Undo`] and [`Command::Redo`].
    History,
    /// A write to the document, of this kind.
    Writes(Writes),
    /// A move, which in some states writes this kind instead:
    /// [`Command::MoveBy`] out of a code mark at a block's end types a
    /// space, and [`Command::CodeBlockArrow`] at a document's edge opens a
    /// block. A read-only document runs it only where it moves.
    MovesOrWrites(Writes),
}

impl Effect {
    /// True when the effect can change the document: anything but
    /// [`Effect::Moves`].
    pub fn may_write(self) -> bool {
        !matches!(self, Effect::Moves)
    }
}

/// What kind of write a command makes ([`Effect::Writes`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Writes {
    /// Text: typing, deleting, line breaks, cutting, pasting, a case
    /// change, a field's text.
    Text,
    /// Marks: bold, italic, code, links, clearing them; and a block's
    /// alignment.
    Formatting,
    /// Blocks: splitting, joining, block types, lists, lifting,
    /// containers, moving blocks, a rule.
    Structure,
    /// Atoms, annotations, inline repairs and tables.
    Content,
}

/// Whether a document may be written ([`crate::Document::set_access`]).
///
/// A read-only document still moves the caret, selects, copies and takes
/// in a teammate's changes. It refuses every command whose effect writes
/// or steps through history, and a composition, before any plugin is
/// asked, and [`crate::Document::can`] answers `false` for them, so a
/// button for a refused edit looks disabled. A command whose effect is
/// [`Effect::MovesOrWrites`] runs only where it moves. Edits from code
/// ([`crate::Document::edit`]) are refused too.
///
/// Access is a permission: what this replica may write, as a viewer's
/// session has it ([`crate::document::Session::access`]). A document the
/// application edits itself while its reader may not type in stays
/// writable, and its view takes no input instead
/// (`style_mut().set_text_input(false)` on GPUI's view or egui's
/// widget).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Access {
    /// Every command may run.
    #[default]
    Writable,
    /// Moving, selecting and copying only.
    ReadOnly,
}

impl Access {
    /// True for [`Access::Writable`].
    pub fn is_writable(self) -> bool {
        self == Access::Writable
    }

    pub(crate) fn refuses(self, effect: Effect) -> bool {
        self == Access::ReadOnly && matches!(effect, Effect::History | Effect::Writes(_))
    }
}

impl Command {
    /// What this command does to the document. A [`Command::Custom`]
    /// command is a [`Writes::Content`] write here; the document it runs
    /// on knows the effect its feature gave it
    /// ([`crate::document::Read::effect`]).
    pub fn effect(&self) -> Effect {
        use Command::*;
        use Writes::*;
        match self {
            Placed(placed) => placed.effect(),
            SelectParentBlock
            | SelectTextblockStart
            | SelectTextblockEnd
            | ExitInline { .. }
            | GoToNextCell
            | GoToPreviousCell
            | SelectCells { .. }
            | TableArrow { .. }
            | GapArrow { .. }
            | CaptureArrow { .. }
            | MoveTo { .. }
            | SelectNode { .. }
            | ClickGap { .. }
            | MoveToEnd { .. }
            | SelectAll
            | SelectUnit { .. }
            | SelectUnitAt { .. }
            | Copy => Effect::Moves,
            MoveBy { .. } => Effect::MovesOrWrites(Text),
            CodeBlockArrow { .. } => Effect::MovesOrWrites(Structure),
            Undo | Redo => Effect::History,
            InsertText(_)
            | DeleteBackward(_)
            | DeleteForward(_)
            | DeleteVisibleText(_)
            | InsertLineBreak
            | TransformCase(_)
            | EditTextAttr { .. }
            | Cut
            | Paste(_) => Effect::Writes(Text),
            ToggleFormat(_)
            | ClearFormatting
            | SetLink { .. }
            | UnsetLink
            | ToggleLink { .. }
            | SetAlignment(_) => Effect::Writes(Formatting),
            InsertHorizontalRule
            | SplitBlock
            | SetBlockType(_)
            | ToggleBlockType(_)
            | Lift
            | JoinUp
            | JoinDown
            | ExitCode
            | IndentListItem
            | IndentListItemOrInsertTab
            | OutdentListItem
            | ToggleList(_)
            | WrapInContainer { .. }
            | SetContainerAttrs { .. }
            | MoveNode { .. }
            | MoveNodes { .. }
            | SetListNumbering(_)
            | SetListMarker(_)
            | SetTextDirection(_) => Effect::Writes(Structure),
            Annotate { .. }
            | RemoveAnnotation(_)
            | InsertAtom { .. }
            | RemoveAtom(_)
            | RepairInline { .. }
            | InsertTable { .. }
            | AddRowBefore
            | AddRowAfter
            | AddColumnBefore
            | AddColumnAfter
            | DeleteRow
            | DeleteColumn
            | DeleteTable
            | MergeCells
            | SplitCell
            | ToggleHeaderRow
            | ToggleHeaderColumn
            | ToggleHeaderCell
            | SetCellAttr { .. }
            | Custom { .. } => Effect::Writes(Content),
        }
    }
}

/// One argument of a [`Command::Custom`]: a scalar, a list or a nested
/// map.
///
/// Scalars are [`AttrValue`], the same three kinds a block's or a mark's
/// attributes hold, so an application can pass its schema's attribute
/// values through unchanged. Lists and maps are here because the atoms
/// and tables milestone needs them — a citation's authors, a table's row
/// and column ids — and widening a type callers have bound to is worse
/// than widening one nobody has yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgValue {
    /// A string, an integer or a boolean.
    Scalar(AttrValue),
    /// An ordered list.
    List(Vec<ArgValue>),
    /// A nested map, with the same accessors as the top level.
    Map(CommandArgs),
}

impl ArgValue {
    /// The scalar, if this is one.
    pub fn as_scalar(&self) -> Option<&AttrValue> {
        match self {
            ArgValue::Scalar(v) => Some(v),
            _ => None,
        }
    }

    /// The string, if this is a string scalar.
    pub fn as_str(&self) -> Option<&str> {
        self.as_scalar().and_then(AttrValue::as_str)
    }

    /// The integer, if this is an integer scalar.
    pub fn as_int(&self) -> Option<i64> {
        self.as_scalar().and_then(AttrValue::as_int)
    }

    /// The boolean, if this is a boolean scalar.
    pub fn as_bool(&self) -> Option<bool> {
        self.as_scalar().and_then(AttrValue::as_bool)
    }

    /// The list, if this is one.
    pub fn as_list(&self) -> Option<&[ArgValue]> {
        match self {
            ArgValue::List(items) => Some(items),
            _ => None,
        }
    }

    /// The nested map, if this is one.
    pub fn as_map(&self) -> Option<&CommandArgs> {
        match self {
            ArgValue::Map(map) => Some(map),
            _ => None,
        }
    }
}

impl From<AttrValue> for ArgValue {
    fn from(value: AttrValue) -> ArgValue {
        ArgValue::Scalar(value)
    }
}

macro_rules! arg_value_from {
    ($($t:ty),* $(,)?) => {
        $(impl From<$t> for ArgValue {
            fn from(value: $t) -> ArgValue {
                ArgValue::Scalar(AttrValue::from(value))
            }
        })*
    };
}

arg_value_from!(&str, String, i64, u8, bool);

impl From<Vec<ArgValue>> for ArgValue {
    fn from(items: Vec<ArgValue>) -> ArgValue {
        ArgValue::List(items)
    }
}

impl From<CommandArgs> for ArgValue {
    fn from(map: CommandArgs) -> ArgValue {
        ArgValue::Map(map)
    }
}

impl fmt::Display for ArgValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArgValue::Scalar(v) => write!(f, "{v}"),
            ArgValue::List(items) => {
                f.write_str("[")?;
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            ArgValue::Map(map) => write!(f, "{{{map}}}"),
        }
    }
}

pub(crate) type Decision = dyn Fn(&crate::engine::Editor, &CommandArgs) -> bool;

/// What a [`Command::Custom`] command is: its name, what it does to the
/// document, and how to tell cheaply whether it would apply. A spec is
/// made with [`CommandSpec::new`] and has no effect until
/// [`CommandSpecWithoutEffect::effect`] gives it one, so a command
/// without an effect cannot be registered.
///
/// ```
/// use proseframe::engine::{CommandSpec, Effect, Writes};
///
/// let spec = CommandSpec::new("example.shout")
///     .effect(Effect::Writes(Writes::Text))
///     .decide(|read, _args| !read.selection().is_collapsed());
/// assert_eq!(spec.name(), "example.shout");
/// ```
#[derive(Clone)]
pub struct CommandSpec {
    name: String,
    effect: Effect,
    decide: Option<std::rc::Rc<Decision>>,
}

/// A [`CommandSpec`] still waiting for its effect.
#[derive(Clone, Debug)]
#[must_use = "a command spec needs an effect"]
pub struct CommandSpecWithoutEffect {
    name: String,
}

impl CommandSpec {
    /// A spec for the command named `name`. Give it its effect next.
    #[expect(
        clippy::new_ret_no_self,
        reason = "a spec without an effect is another type, so it cannot be registered"
    )]
    pub fn new(name: impl Into<String>) -> CommandSpecWithoutEffect {
        CommandSpecWithoutEffect { name: name.into() }
    }

    pub(crate) fn with_decision(mut self, decision: std::rc::Rc<Decision>) -> CommandSpec {
        self.decide = Some(decision);
        self
    }

    /// The command's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// What the command does to the document.
    pub fn effect(&self) -> Effect {
        self.effect
    }

    pub(crate) fn decision(&self) -> Option<std::rc::Rc<Decision>> {
        self.decide.clone()
    }
}

impl fmt::Debug for CommandSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandSpec")
            .field("name", &self.name)
            .field("effect", &self.effect)
            .field("decides", &self.decide.is_some())
            .finish()
    }
}

impl CommandSpecWithoutEffect {
    /// Say what the command does to the document ([`Command::effect`]).
    pub fn effect(self, effect: Effect) -> CommandSpec {
        CommandSpec {
            name: self.name,
            effect,
            decide: None,
        }
    }
}

/// The arguments of a [`Command::Custom`]: named [`ArgValue`]s, so the
/// whole command stays comparable and printable and a plugin can pass a
/// metadata map straight through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandArgs(BTreeMap<String, ArgValue>);

impl CommandArgs {
    /// No arguments.
    pub fn new() -> CommandArgs {
        CommandArgs(BTreeMap::new())
    }

    /// This map with one more argument (builder style). The value may be
    /// a scalar (`"x"`, `3_i64`, `true`), a `Vec<ArgValue>` or a nested
    /// `CommandArgs`.
    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<ArgValue>) -> CommandArgs {
        self.0.insert(key.into(), value.into());
        self
    }

    /// The value under a key.
    pub fn get(&self, key: &str) -> Option<&ArgValue> {
        self.0.get(key)
    }

    /// The value under a key as a string.
    pub fn str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(ArgValue::as_str)
    }

    /// The value under a key as an integer.
    pub fn int(&self, key: &str) -> Option<i64> {
        self.0.get(key).and_then(ArgValue::as_int)
    }

    /// The value under a key as a boolean.
    pub fn bool(&self, key: &str) -> Option<bool> {
        self.0.get(key).and_then(ArgValue::as_bool)
    }

    /// The value under a key as a list.
    pub fn list(&self, key: &str) -> Option<&[ArgValue]> {
        self.0.get(key).and_then(ArgValue::as_list)
    }

    /// The value under a key as a nested map.
    pub fn map(&self, key: &str) -> Option<&CommandArgs> {
        self.0.get(key).and_then(ArgValue::as_map)
    }

    /// True when there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many arguments there are.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Every argument, by key.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ArgValue)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }
}

impl From<BTreeMap<String, ArgValue>> for CommandArgs {
    fn from(map: BTreeMap<String, ArgValue>) -> CommandArgs {
        CommandArgs(map)
    }
}

impl From<BTreeMap<String, AttrValue>> for CommandArgs {
    fn from(map: BTreeMap<String, AttrValue>) -> CommandArgs {
        CommandArgs(
            map.into_iter()
                .map(|(k, v)| (k, ArgValue::Scalar(v)))
                .collect(),
        )
    }
}

impl fmt::Display for CommandArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (key, value)) in self.iter().enumerate() {
            if i > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{key}={value}")?;
        }
        Ok(())
    }
}

/// What a command handler asks the view for. Every field has a
/// do-nothing default, so a handler starts from
/// `CommandEffects::default()` and sets the fields it needs.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct CommandEffects {
    /// Scroll the head into view: [`Applied::scroll_to`].
    pub scroll: bool,
    /// A payload for the system clipboard: [`Applied::clipboard`].
    pub clipboard: Option<ClipboardPayload>,
    /// An **instance** the command created — an inline atom or a range
    /// annotation: [`Applied::instance`].
    pub instance: Option<InstanceId>,
    /// The table a table command reshaped: [`Applied::table`].
    pub table: Option<Box<TableChange>>,
    /// The container instance the command made:
    /// [`Applied::container`].
    pub container: Option<ContainerId>,
    /// The command had no cell-selection behavior, so the rectangle was
    /// collapsed to its anchor cell before it ran:
    /// [`Applied::cells_collapsed`].
    pub cells_collapsed: bool,
}

impl CommandEffects {
    /// Scroll the head into view and nothing else.
    pub fn scroll() -> CommandEffects {
        CommandEffects {
            scroll: true,
            ..CommandEffects::default()
        }
    }
}

/// What a command handler — a built-in or one a feature added
/// ([`crate::document::Feature::command`]) — reports back to the engine,
/// which turns it into an [`Outcome`]: done (with the effects it wants) or
/// refused.
///
/// A handler that fails returns `Err` instead; the engine rolls its undo
/// group back and leaves the selection legal.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandStep {
    /// The command ran.
    Done(CommandEffects),
    /// The surface or the document state refuses it.
    Rejected(Rejection),
}

impl CommandStep {
    /// Done, asking for nothing.
    pub fn done() -> CommandStep {
        CommandStep::Done(CommandEffects::default())
    }

    /// Done, scrolling the head into view (what an editing command wants).
    pub fn scroll() -> CommandStep {
        CommandStep::Done(CommandEffects::scroll())
    }

    /// Refused, with the reason.
    pub fn rejected(reason: Rejection) -> CommandStep {
        CommandStep::Rejected(reason)
    }
}

/// What executing a command did.
///
/// `#[non_exhaustive]`: a command that learns to report something new
/// adds a field here, and a caller that reads the fields it cares about
/// should not have to be changed for it. Construct one with
/// [`Applied::default`] and fill in what you mean.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Applied {
    /// The model's change records, oldest first (empty when nothing
    /// changed): every record made since they were last taken, so a
    /// change the host made to the document directly before the command
    /// comes with the command's own.
    pub changes: Vec<Change>,
    /// True when the selection differs from before the command.
    pub selection_changed: bool,
    /// A position the view should scroll into view, usually the head.
    pub scroll_to: Option<usize>,
    /// The copied payload, for [`Command::Copy`] and [`Command::Cut`].
    pub clipboard: Option<ClipboardPayload>,
    /// The **instance** created by [`Command::InsertAtom`] or
    /// [`Command::Annotate`], so a plugin that asked for one can write
    /// more onto it.
    ///
    /// One field, because an atom and a range annotation are one
    /// concept ([`crate::model::instances`]) and a command makes at
    /// most one of them; the id carries its family, and the caller has
    /// the command it ran.
    pub instance: Option<InstanceId>,
    /// What a table command reshaped, so a plugin mirroring one table
    /// re-reads only the table that moved. `None` for every other
    /// command.
    ///
    /// The change records already say which *blocks* moved and which
    /// side objects did; this says it in the table's own words, which
    /// is what a caller holding a [`crate::engine::CellSelection`] needs to
    /// know whether its cells are still there.
    /// Boxed because it is the rarest thing an [`Outcome`] carries and
    /// the largest: every command's result would otherwise be two words
    /// wider for the sake of the table commands.
    pub table: Option<Box<TableChange>>,
    /// The container **instance** [`Command::WrapInContainer`] made, so a
    /// caller can address it ([`Command::SetContainerAttrs`]).
    pub container: Option<ContainerId>,
    /// True when a **cell selection** was collapsed to its anchor cell
    /// before the command ran, because the command has no defined
    /// behavior over a rectangle of cells.
    ///
    /// The commands that do have one — the table commands, `Copy`,
    /// `Cut`, `InsertText`, the two deletes and `ToggleFormat` — never
    /// set it. Everything else would otherwise have acted on the head
    /// cell's first block, which is one cell of the rectangle, and
    /// reported success; a caller drawing the selection needs to know
    /// that the rectangle it was showing is gone.
    pub cells_collapsed: bool,
    /// A composition this call ended and rolled back instead of
    /// committing it, because a plugin's follow-up to the commit
    /// ([`crate::document::Plugin::after_edit`]) was refused or failed. Set
    /// too when a teammate's change ended the composition:
    /// what the call took in stands, and the composed text is gone, as a
    /// canceled composition leaves it.
    /// `None` for every other call, and when the commit went through.
    /// Boxed, as `table` is: it is rare, and every outcome would
    /// otherwise be wider for it.
    pub composition_rolled_back: Option<Box<RolledBack>>,
}

/// Why a composition was rolled back instead of committed
/// ([`Applied::composition_rolled_back`]).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RolledBack {
    /// A plugin's commit command was refused, with the reason.
    Refused(Rejection),
    /// A plugin's commit command failed, with the error's message.
    Failed(String),
}

/// What a table command did: which table, and which cells it touched.
///
/// One value rather than two fields, because they are one fact — a
/// command reshapes at most one table — and because a caller that has
/// the cells always wants to know which table they are in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableChange {
    /// The table.
    pub table: TableId,
    /// The cells it touched, by identity: the ones a merge swallowed,
    /// the ones a new row added, the ones a split became.
    pub cells: Vec<CellRef>,
}

/// The result of a command that did not fail: either it was applied (maybe
/// with nothing to do) or the surface rejected it.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The command ran.
    Applied(Applied),
    /// The command was refused, with the reason.
    Rejected(Rejection),
    /// The command is another document's to run, and was not run here: a
    /// field's [`Command::Undo`] or [`Command::Redo`]
    /// ([`crate::document::Field`]), which the host runs on the outer
    /// document, whose history the field's edits are in.
    Forward(Command),
}

impl Outcome {
    /// True when the command ran.
    pub fn is_applied(&self) -> bool {
        matches!(self, Outcome::Applied(_))
    }

    /// The rejection reason, if any.
    pub fn rejection(&self) -> Option<&Rejection> {
        match self {
            Outcome::Rejected(r) => Some(r),
            Outcome::Applied(_) | Outcome::Forward(_) => None,
        }
    }

    /// The command to run elsewhere, when this editor passed it on
    /// ([`Outcome::Forward`]).
    pub fn forwarded(&self) -> Option<&Command> {
        match self {
            Outcome::Forward(command) => Some(command),
            Outcome::Applied(_) | Outcome::Rejected(_) => None,
        }
    }

    /// The model changes (empty when rejected, passed on, or nothing
    /// changed).
    pub fn changes(&self) -> &[Change] {
        match self {
            Outcome::Applied(a) => &a.changes,
            Outcome::Rejected(_) | Outcome::Forward(_) => &[],
        }
    }

    /// True when the document changed.
    pub fn document_changed(&self) -> bool {
        !self.changes().is_empty()
    }

    /// What a table command reshaped, if it was one.
    pub fn table(&self) -> Option<&TableChange> {
        match self {
            Outcome::Applied(a) => a.table.as_deref(),
            Outcome::Rejected(_) | Outcome::Forward(_) => None,
        }
    }

    /// Why a composition this call ended was rolled back, if it was
    /// ([`Applied::composition_rolled_back`]).
    pub fn composition_rolled_back(&self) -> Option<&RolledBack> {
        match self {
            Outcome::Applied(a) => a.composition_rolled_back.as_deref(),
            Outcome::Rejected(_) | Outcome::Forward(_) => None,
        }
    }

    /// True when the selection changed.
    pub fn selection_changed(&self) -> bool {
        matches!(self, Outcome::Applied(a) if a.selection_changed)
    }

    /// The copied payload, if the command produced one.
    pub fn clipboard(&self) -> Option<&ClipboardPayload> {
        match self {
            Outcome::Applied(a) => a.clipboard.as_ref(),
            Outcome::Rejected(_) | Outcome::Forward(_) => None,
        }
    }
}
