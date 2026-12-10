# Tables

Learn how tables use ordinary blocks and a derived grid, including merged cells, cell selections and editing limits.

A table's cells are ordinary blocks with three extra attributes. Its shape is one side object, so cell text uses the same positions as other text.

## Cells are blocks

A cell's content is ordinary text blocks carrying the attributes `table`, `row` and `col`, with the `table` container in their parent chain ([Documents and positions](documents.md#blocks-and-markers)). A cell holding three paragraphs has three blocks sharing those attributes, and everything that works on a block works inside a cell.

## The grid

A side object named `table:<id>` holds two lists of ids, `rows` and `cols`, and a `widths` map. Two replicas that each insert a row keep both, because a cell names its row by id, not by index.

The grid you read, a [`TableMap`](https://docs.rs/proseframe/latest/proseframe/model/struct.TableMap.html), is derived from the lists and the cells' attributes and never written back. An overlong span is clamped, an empty slot gets a phantom cell, and a cell naming a row or column the lists no longer hold is an orphan, reported with its text intact. prosemirror-tables writes repairs to its document. Concurrent replicas could merge conflicting repairs, so Proseframe derives the grid without changing the document.

This sample inserts a table from the editor and reads its grid. Change the counts or header flag and update the assertions to match.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/tables.rs
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::model::Document;

let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
let table = Command::InsertTable { rows: 2, cols: 3, header_row: true };
assert!(editor.execute(table).unwrap().is_applied());

let document = editor.document();
let id = document.tables()[0].clone();
let map = document.table(&id).unwrap();
assert_eq!((map.height(), map.width()), (2, 3));
assert!((0..map.width()).all(|col| map.cell_at(0, col).is_some_and(|cell| cell.header)));
// The caret lands in the first cell.
assert_eq!(editor.table_at_caret(), Some(id));
```

## Merged cells

`rowspan` and `colspan` are cell attributes. A merged cell owns its origin slot and extends over free slots; a span that would cross another cell stops at it. `SplitCell` reverses `MergeCells`.

## Cell selection

A rectangle of cells can include noncontiguous text, so it needs its own selection kind. The editor uses `Selection::Cells`, holding the table, an anchor cell and a head cell ([The editor, selection and commands](editor-and-commands.md#selection-kinds)). A drag from one cell into another makes one.

## Table commands

`InsertTable` puts an empty table at the caret and leaves the caret in its first cell; `GoToNextCell` and its reverse are Tab and Shift-Tab inside a table; `MergeCells` needs a cell selection over more than one cell. The rest are in [Commands](../reference/commands.md#tables). The table commands are a port of prosemirror-tables.

## What a table cannot do yet

A table cannot move a row or a column. Instead, insert one where you want it and move the content. A table pasted inside a cell is flattened into that cell's blocks, because the model has no nested tables. Cells have no alignment or background; `set_cell_attr` accepts only `header`, `rowspan` and `colspan`. The pointer gestures are a drag across cells and a drag on a column edge; there are no grips or context menu. No key deletes a table. Instead, send `DeleteTable` from a toolbar.

This page left out how the view draws a table. [The editor, selection and commands](editor-and-commands.md) is the page to read next.
