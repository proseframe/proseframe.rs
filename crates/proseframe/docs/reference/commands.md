# Commands

Find every editor command, its payload, its effect and the reasons it can be rejected.

A command is one variant of the [`Command`](https://docs.rs/proseframe/latest/proseframe/engine/enum.Command.html) enum, and `execute` returns an outcome; see [Commands and outcomes](../concepts/editor-and-commands.md#commands-and-outcomes). The tables list the enum's 72 variants, grouped by what they do.

## How to read this table

The payload column says what the variant carries, in words. The effect column says what a successful run does and names the rejection the command returns when it cannot run; every command can also answer a surface rejection such as `FormattingDisabled`. The key column is the default binding, with `Mod` standing for Cmd on a Mac and Ctrl elsewhere. Nine commands carry layout results. `MoveTo`, `MoveToEnd`, `SelectNode`, `SelectUnitAt`, `ClickGap`, `TableArrow`, `CodeBlockArrow`, `GapArrow` and `CaptureArrow` take a position or a line fact the view computed, and an app rarely builds them by hand.

This sample runs Undo and handles either outcome. With no history, the editor rejects it.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/commands.rs
use proseframe::engine::{Command, Outcome, Rejection};
use proseframe::model::Document;
use proseframe::{Editor, SurfaceConfig};

let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
let outcome = editor.execute(Command::Undo).unwrap();
match &outcome {
    Outcome::Applied(applied) => println!("undid {} change(s)", applied.changes.len()),
    Outcome::Rejected(why) => println!("not now: {why}"),
    // Only an editor bound to another document's field forwards its Undo.
    Outcome::Forward(_) => {}
}
assert_eq!(outcome.rejection(), Some(&Rejection::NothingToUndo));
```

## Text

| Command | Payload | Effect | Key |
|---|---|---|---|
| `InsertText` | the text | Inserts at the caret, replacing the selection. One typed character also runs the input rules. | typing |
| `DeleteBackward` | a `Granularity`: grapheme or word | Deletes before the caret, or the selection. | Backspace; Alt-Backspace (Ctrl-Backspace off a Mac) for a word |
| `DeleteForward` | a granularity | Deletes after the caret, or the selection. | Delete; Alt-Delete (Ctrl-Delete off a Mac) for a word |
| `DeleteVisibleText` | a range | Deletes visible text in the range and leaves hidden text in place. If none is visible, nothing happens. | the view's line deletes |
| `InsertLineBreak` | none | Inserts a hard line break in the block; in a code block runs `ExitCode` instead. | Shift-Enter, Mod-Enter |
| `InsertHorizontalRule` | none | Inserts a rule before, after or in place of the caret's block, with the caret after it. | none; the `---` input rule |
| `EditTextAttr` | a field and its splices | Edits a container's text attribute or a side object's field; the selection stays where it is. `UnknownField` for a field that is not there; `ContainerSchema` for a value its spec refuses. | none; a bound field's editor sends it |

## Blocks and lists

| Command | Payload | Effect | Key |
|---|---|---|---|
| `SplitBlock` | none | Splits the block at the caret. | Enter |
| `SetBlockType` | a `Block`: type, parents, attributes | Retypes every block the selection touches. `BlockTypeNotAllowed` on a surface that does not allow it. | Mod-Alt-0 for a paragraph |
| `ToggleBlockType` | a block | `SetBlockType`, or back to the default block when every touched block already is this one. A list item type behaves as `ToggleList`. | Mod-Alt-1 to Mod-Alt-6 for headings; Mod-Shift-9, Mod-Shift-B for a quote; Mod-Alt-C for a code block |
| `Lift` | none | Lifts the touched blocks one level out of their container. `NothingToLift` otherwise. | Shift-Tab |
| `JoinUp` | none | Joins the block before the selection into it. `NothingToJoin` otherwise. | none |
| `JoinDown` | none | Joins the block after the selection into it. `NothingToJoin` otherwise. | none |
| `SelectParentBlock` | none | Selects the node wrapping the selection: block, then item, then list or quote. | none |
| `SelectTextblockStart` | none | Places a caret at the start of the selection's text block. `NotThisHandler` when the selection does not start in one. | Ctrl-A on a Mac |
| `SelectTextblockEnd` | none | Places a caret at the end of the selection's text block. | Ctrl-E on a Mac |
| `ExitCode` | none | Leaves a code block for a new default block after it. `NotInCodeBlock` otherwise. | none; `InsertLineBreak` runs it |
| `IndentListItem` | none | Nests the touched list items one level deeper. `NothingToIndent` for a first item. | Tab |
| `IndentListItemOrInsertTab` | none | At a caret outside every list item, inserts a tab character, also at the start of a block right after a list, which stays out of the list. Anywhere else (a list item, a range, a selected node) it is `IndentListItem`, so a range is never typed over. In a table, Tab bound to it goes to the next cell. For a surface where Tab types a tab. | none; bind it to Tab in place of `IndentListItem` |
| `OutdentListItem` | none | Lifts the touched list items one level; a top-level item becomes a paragraph. `NotAListItem` otherwise. | none |
| `ToggleList` | a list item type name | Wraps the selection in a list of this kind, changes a list of another kind, or lifts out of a list of this kind. | Mod-Shift-8 bullet, Mod-Shift-7 ordered |
| `SetListNumbering` | a `ListNumbering`: counted, start at a number, or continue | Sets where the first numbered item the selection touches takes its number from. `Counted` takes the setting away from every touched numbered item. `NotThisHandler` when no numbered item is touched. See [Number lists](../how-to/number-lists.md). | none |
| `SetListMarker` | a `ListMarker`, or none for the page's | Sets the marker style of every list the selection touches, on the items whose type takes that marker. `NotThisHandler` when none does. See [Number lists](../how-to/number-lists.md). | none |
| `SetTextDirection` | a `TextDirection`: auto, ltr or rtl | Sets which way every text block the selection touches runs (every selected cell's blocks over a cell selection). `Auto` takes the setting away, so the block's first strong letter decides. Not formatting: a surface with formatting off takes it. `NotThisHandler` when no touched block takes a direction. See [Write right to left](../how-to/right-to-left-text.md). | none |
| `WrapInContainer` | a container type and its attributes | Wraps the touched blocks in a new instance of an instanced container type; the id comes back in the outcome. `CannotWrap` where no wrapping fits; `ContainerSchema` for a type or attributes the schema refuses. | none |
| `SetContainerAttrs` | a container id and attributes | Sets the named attributes of a container instance and leaves the rest. `UnknownContainer` when no block names it; `ContainerSchema` for attributes its spec refuses. | none |
| `MoveNodes` | several nodes and a block boundary | Moves a run of neighboring nodes, one right after the other under the same parents, to another place between blocks as one undo entry, and selects them. `CannotMove` when they are not such a run, and as `MoveNode` otherwise. | none |
| `MoveNode` | a node and a block boundary | Moves a container, block atom or text block to another place between blocks and selects it. `CannotMove` for no such node or place; `HiddenText` when either is hidden. | none |

## Formatting and links

| Command | Payload | Effect | Key |
|---|---|---|---|
| `ToggleFormat` | a `Mark` with its attributes | Toggles the mark over the selection, or stores it for a caret. `UnknownMark` for a mark the schema lacks. | Mod-B, Mod-I, Mod-U, Mod-Shift-X, Mod-E |
| `ClearFormatting` | none | Removes every mark from the selection. | Mod-\ |
| `SetAlignment` | an `Alignment`: start, center, end, justify or justify-all | Sets how every text block the selection touches (every selected cell's blocks over a cell selection) sets its rows. `Start` takes the setting away. A code block is left as it is; `NotThisHandler` when no touched block takes an alignment. See [Align paragraphs](../how-to/align-text.md). | none |
| `SetLink` | the target | Links the selection, replacing any link on it. `NothingSelected` for a caret; `LinkTargetNotAllowed` for an unsafe scheme. | none |
| `UnsetLink` | none | Removes every link touching the selection, widened to whole links. | none |
| `ToggleLink` | the target, or empty to infer one | `UnsetLink` when fully linked, else `SetLink`. An empty target that is not a URL returns `NoLinkTarget` so the app can prompt. | Mod-K |
| `TransformCase` | a `Case`: upper, lower or title | Recases the selected text, keeping marks and annotations. | none |

## Atoms and annotations

| Command | Payload | Effect | Key |
|---|---|---|---|
| `Annotate` | an optional range, else the selection, and an `Annotation` | Adds one annotation mark and its payload. `AnnotationsDisabled`, `UnknownAnnotationKind` or `NothingSelected`. | none |
| `RemoveAnnotation` | an instance id | Removes the mark and its payload. `UnknownAnnotation` otherwise. | none |
| `InsertAtom` | a family and a payload | Inserts one sentinel with its metadata, replacing the selection. `AtomsDisabled` or `UnknownAtomFamily`. | none |
| `RemoveAtom` | an instance id | Removes the sentinel and its metadata. `UnknownAtom` otherwise. | none |
| `RepairInline` | an instance id and a repair | Restores, unwraps or removes an inline container instance, whole or broken. `UnknownInline` for an unknown id; `InlineEdit` for a restore with no token left. | none |

## Tables

Every command here returns `TablesDisabled` on a surface without tables, and the row and column commands return `NotInTable` outside one. Cell-level refusals come as `TableEdit` with the grid's own reason.

| Command | Payload | Effect | Key |
|---|---|---|---|
| `InsertTable` | rows, columns, header row | Inserts an empty table beside or in place of the caret's block, caret in its first cell. | none |
| `AddRowBefore` | none | Adds a row above the selected cells. | none |
| `AddRowAfter` | none | Adds a row below. | none |
| `AddColumnBefore` | none | Adds a column to the left. | none |
| `AddColumnAfter` | none | Adds a column to the right. | none |
| `DeleteRow` | none | Deletes every row the selection touches; refused when that is every row. | none |
| `DeleteColumn` | none | Deletes every column the selection touches. | none |
| `DeleteTable` | none | Deletes the table around the selection. | none |
| `MergeCells` | none | Merges a cell selection into one cell. `NoCellSelection` for one cell; `TableEdit` for a rectangle a cell crosses. | none |
| `SplitCell` | none | Splits a merged cell back into one per slot. | none |
| `ToggleHeaderRow` | none | Toggles header cells in the selected rows. | none |
| `ToggleHeaderColumn` | none | Toggles header cells in the selected columns. | none |
| `ToggleHeaderCell` | none | Toggles whether the selected cells are header cells. | none |
| `GoToNextCell` | none | Moves the caret to the next cell. | Tab in a table |
| `GoToPreviousCell` | none | Moves the caret to the previous cell. | Shift-Tab in a table |
| `SetCellAttr` | a key and a value | Sets `rowspan`, `colspan` or `header` on every selected cell. | none |
| `SelectCells` | two positions | Selects the rectangle of cells between them, snapped to whole merged cells. | a drag across a table |
| `TableArrow` | axis, direction, extend, end of text block | An arrow at a cell edge, as prosemirror-tables handles it. `NotThisHandler` when it declines. | arrows; the view asks |

## Selection and movement

| Command | Payload | Effect | Key |
|---|---|---|---|
| `MoveTo` | a position and extend | Puts the head at the position, clamped; extend keeps the anchor. | a click; the view's row keys |
| `SelectNode` | a position | Selects the atom at the position. `NotThisHandler` when nothing selectable is there. | a click on an atom |
| `ClickGap` | a block boundary | Places a gap caret between two blocks. `NotThisHandler` where none may stand. | a click between blocks |
| `MoveBy` | a `MoveUnit`, a direction and extend | Moves the head by a grapheme, a word, a block boundary or the document boundary. | Left, Right; Alt or Ctrl for a word; Alt-Up and Alt-Down (Ctrl off a Mac) for a block; Cmd-Up and Cmd-Down (Ctrl-Home, Ctrl-End) for the document |
| `MoveToEnd` | a position with an offset into the run drawn there, and extend | Puts the head among the characters of a drawn run, such as chrome text, as `MoveTo` does among stored ones. With no run drawn there it is `MoveTo`. | a click or drag; the view's row keys |
| `SelectAll` | none | Selects the whole document. | Mod-A |
| `ExitInline` | forward or not | Puts a caret just after, or just before, the innermost inline container holding the selection. `NotThisHandler` when none holds it. | none |
| `SelectUnit` | a position and a `TextUnit`: word or block | Selects the word or the block's text around the position. | double and triple click |
| `SelectUnitAt` | an end with an offset into a drawn run, and a `TextUnit` | `SelectUnit` for a position inside a drawn run: selects the word its characters are in. | double click on drawn text |
| `CodeBlockArrow` | a direction | Up out of a code block that opens the document, or Down out of the end of one. `NotThisHandler` otherwise. | Up, Down |
| `GapArrow` | axis, direction, extend, end of text block | Moves to the nearest gap caret in that direction. `NotThisHandler` otherwise. | arrows; the view asks |
| `CaptureArrow` | axis, direction, extend, end of text block | Selects or steps off a rule or image, following prosemirror-view. `NotThisHandler` otherwise. | arrows; the view asks |

## History and clipboard

| Command | Payload | Effect | Key |
|---|---|---|---|
| `Undo` | none | Undoes the last entry and restores its selection. `NothingToUndo` otherwise. | Mod-Z |
| `Redo` | none | Redoes the last undone entry. `NothingToRedo` otherwise. | Mod-Shift-Z; also Ctrl-Y off a Mac |
| `Copy` | none | Copies the selection; the payload comes back in the outcome. | Mod-C |
| `Cut` | none | Copies the selection and deletes it. | Mod-X |
| `Paste` | a `ClipboardPayload` | Inserts the payload at the selection. | Mod-V, through the view |

## Custom

| Command | Payload | Effect | Key |
|---|---|---|---|
| `Custom` | a name and `CommandArgs` | Runs the handler registered under the name. `UnknownCommand` for a name nobody registered. | whatever you bind |

## Rejections

A [`Rejection`](https://docs.rs/proseframe/latest/proseframe/engine/enum.Rejection.html) means the surface or document state does not permit the command. The enum has 43 variants.

| Rejection | Meaning |
|---|---|
| `FormattingDisabled` | Formatting is off for this surface. |
| `AtomsDisabled` | Inline atoms are off for this surface. |
| `AnnotationsDisabled` | Annotations of this kind are off for this surface. |
| `UnknownAnnotationKind` | The schema declares no annotation kind of this name. |
| `UnknownAnnotation` | No annotation has this id. |
| `UnknownAtomFamily` | The schema declares no atomic family of this name. |
| `UnknownMark` | The schema declares no mark of this name. |
| `UnknownAtom` | No inline atom has this id. |
| `UnknownInline` | No inline container has this id. |
| `InlineEdit` | The inline tree refuses the edit, with its reason. |
| `InlineContent` | The edit would leave content an inline container's type refuses. |
| `InlineSplit` | The edit would split an inline container whose type refuses to be split. |
| `AtomBlock` | The caret is in a block that holds no text. |
| `TablesDisabled` | Tables are off for this surface. |
| `NotInTable` | The selection is not inside a table. |
| `NotThisHandler` | A ported key handler declined; do what the key does anywhere else. |
| `NoCellSelection` | The command needs a cell selection over more than one cell. |
| `TableEdit` | The grid refuses the edit, with its reason. |
| `BlockTypeNotAllowed` | The surface does not allow creating this block. |
| `NotAListItem` | The selection is not in a list item. |
| `NothingSelected` | The command needs a non-empty selection. |
| `Unbound` | The keystroke is not bound and types nothing. |
| `Composing` | The command cannot run during an input-method composition. |
| `NotComposing` | No composition is in progress. |
| `NoLinkTarget` | No target was given and none could be inferred; ask the user for a URL and send `SetLink`. |
| `LinkTargetNotAllowed` | The target's scheme is not one a link may have. |
| `NothingToLift` | Nothing at the selection can be lifted out of a container. |
| `NothingToIndent` | No touched list item can nest deeper. |
| `GapCursor` | The selection is a gap caret, which this command cannot act on. |
| `NothingToJoin` | There is no neighboring block of the same type to join with. |
| `NotInCodeBlock` | The caret is not inside a code block. |
| `NothingToUndo` | The history has nothing to undo. |
| `NothingToRedo` | The history has nothing to redo. |
| `WouldDropAnnotations` | The command would retype text that annotations cover and give them new identities. No built-in command answers it; `TransformCase` keeps the annotations. |
| `HiddenText` | The key would join visible text with hidden text. |
| `UnknownCommand` | `Custom` named a handler nobody registered. |
| `Plugin` | A plugin's interceptor refused the command, with its own reason. |
| `UnknownContainer` | No block names this container instance. |
| `ContainerSchema` | The schema refuses a container command's type or attributes. |
| `CannotWrap` | The blocks cannot be wrapped in a container where they stand, or the surface does not take the type. |
| `CannotMove` | There is no such node or place to move to, the place is inside the node, or the schema refuses the move. |
| `UnknownField` | No field is where the attribute reference points. |
| `NotBound` | The editor is not bound to a field. |

The default bindings in the key column are listed in full in [Keyboard shortcuts and input rules](keymap-and-input-rules.md).
