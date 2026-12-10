# Documents and positions

A **document** is your content as Proseframe holds it: the paragraphs, headings, list items and formatted text someone is writing. In code it's a [`Document`](https://docs.rs/proseframe/latest/proseframe/model/struct.Document.html). You make one, hand it to an editor, and read the text and formatting back out when you need them. This page covers how to make a document, how a place in it is named, how to read it, and the handful of direct edits a typical app makes.

## Making a document

`Document::in_memory()` gives you a fresh document that lives in your program's memory. It needs no feature, and it's the right choice for a scratch buffer, a test, or an app that saves some other way. It starts with one empty paragraph, so there is always somewhere to type. What it can't do is save itself or merge with another copy.

For a document you will save, turn on the `automerge` feature. [Automerge](https://automerge.org) keeps the document's history, so it can save to bytes and merge copies that were edited apart. With the feature on, `Document::new()` makes a document on an Automerge store, `save()` turns it into bytes, and `Document::load(&bytes)` opens those bytes again.

```toml
# Cargo.toml
[dependencies]
proseframe = { version = "0.2", features = ["automerge"] }
```

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;

let mut document = Document::new();
document.insert(1, "Pack the tent.").unwrap();
let bytes = document.save().unwrap();

let again = Document::load(&bytes).unwrap();
assert_eq!(again.block_text(0).as_deref(), Some("Pack the tent."));
# }
```

Once a document exists, it reads and edits the same way whichever store is underneath. [Stores](stores.md) explains the choice, including Yrs and stores you write yourself, and [Save, load and merge documents](../how-to/save-load-and-merge.md) has the saving recipes.

## Positions

A place in a document is one number, its **position**. Think of the whole document as one long string: the first paragraph's text, then the second's, and so on. A position is an index into that string, counted in characters (Unicode code points, Rust's `char`), not bytes. An `é` takes one position whatever its byte length, and a position never falls in the middle of a character.

The one thing to get used to is that a paragraph break takes a position too. Each block starts with a **block marker**, a character-sized element that holds the block's type and attributes. Position 0 is the first block's marker, so the first character of text is at position 1, and a document holding one empty paragraph has a length of 1, not 0. "Pack the tent." typed into a fresh document covers positions 1 through 14, and `len()` answers 15.

Treat the marker like the newline in a plain string. It's part of the content, and it's how a paragraph break is written. The first marker can never be deleted, which is what keeps every character inside some block.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::Document;

let mut document = Document::in_memory();
assert_eq!(document.len(), 1); // Only the first paragraph's marker.

document.insert(1, "Pack the tent.").unwrap();
assert_eq!(document.len(), 15);
assert_eq!(document.block_text(0).as_deref(), Some("Pack the tent."));

// Position 0 is the marker, so nothing can go in front of it.
assert!(document.insert(0, "Reminder: ").is_err());
```

Why count paragraph breaks this way? Because then splitting a paragraph is inserting one marker, and joining two paragraphs is deleting one. Those are character edits like any other. When two people split and join the same paragraph at the same time, their edits merge the way simultaneous typing merges, and undo takes back a split the way it takes back a typed character. A tree of paragraphs, which is how ProseMirror holds a document, would need its own rules for both. [Undo, history and merging](undo-and-merging.md) is where this pays off.

Every position in Proseframe's API is one of these. Commands, selections, ranges and annotations all use them.

## Ranges

A [`Range`](https://docs.rs/proseframe/latest/proseframe/model/struct.Range.html) is a stretch of positions, `start..end`, with the end one past the last position covered, like a Rust slice. Every method that takes a range also takes a plain `start..end`, so `document.delete(5..9)` works. A range that covers a block marker covers the boundary between two blocks. That's why deleting such a range joins the blocks, and why a selection dragged across a paragraph break removes the break.

## Blocks and markers

A **block** is a paragraph-level unit: a paragraph, a heading, a list item, a code block, or the paragraph inside a table cell. Its marker carries three things: the block's type name (`paragraph`, `heading`), its attributes (a heading's `level`), and its **parent chain**, the containers the block sits inside, outermost first. A paragraph inside a quotation has `blockquote` as its parent, and a list item nested two deep lists the items above it. The container itself has no marker of its own. It exists as a name in its children's chains, so a quotation is as long as the run of blocks that name it. The [schema](schema.md) says which types, attributes and parents are allowed.

In code, a block is a [`Block`](https://docs.rs/proseframe/latest/proseframe/model/struct.Block.html): the type name, parents and attributes as plain fields. For the built-in types, [`BlockType`](https://docs.rs/proseframe/latest/proseframe/model/enum.BlockType.html) is shorter to write (`BlockType::Paragraph`, `BlockType::Heading { level: 2 }`, `BlockType::bullet(0)`), and every method that takes a block accepts either.

To read blocks, `blocks()` walks them in order as [`PositionedBlock`](https://docs.rs/proseframe/latest/proseframe/model/struct.PositionedBlock.html)s, each with its `index`, the `range` of positions it covers (marker included), and its `block`. `block_at(pos)` finds the block holding a position, `block(index)` fetches one by number, and `block_text(index)` is a block's text without its marker.

To change structure, `split_block(pos, block)` inserts a marker at `pos`, so the text from there on starts a new block of the given type. `join_block(pos)` removes the marker at `pos`, and the text after it joins the block before. `set_block_type(index, block)` rewrites a block's marker in place, which is how a paragraph becomes a heading.

This example types one paragraph, splits it in two, and turns the first half into a heading.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::{BlockType, Document};

let mut document = Document::in_memory();
document.insert(1, "Trip planBuy fuel and check the forecast.").unwrap();

// The new marker takes position 10, and "Buy fuel..." moves into block 1.
document.split_block(10, BlockType::Paragraph).unwrap();
document.set_block_type(0, BlockType::Heading { level: 1 }).unwrap();

assert_eq!(document.block_count(), 2);
assert_eq!(document.block(0).unwrap().block.type_name, "heading");
assert_eq!(document.block_at(11).index, 1);
assert_eq!(document.block_text(1).as_deref(), Some("Buy fuel and check the forecast."));
```

## Reading a document

`text()` is the whole document as one `String`, with each block marker written as U+FFFC (the object replacement character), so an index into it is a position in the document. `block_text(index)` is one block's text without its marker, which is usually what you want to show or search. `text_range(range)` reads only a stretch of positions.

To read formatting as well, ask for spans. `spans()` is the document as a flat list of [`Span`](https://docs.rs/proseframe/latest/proseframe/model/enum.Span.html)s: each block's marker, followed by its text in runs, where a run is a [`TextRun`](https://docs.rs/proseframe/latest/proseframe/model/struct.TextRun.html) of text that carries one set of marks throughout. Where the formatting changes, a new run begins. This is the shape a renderer, an exporter or a test walks. `spans_in(range)` gives the spans of only the blocks a range touches, and `marks_at(pos)` gives the marks on one character.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::{Document, Mark, Span, builtin};

let mut document = Document::in_memory();
document.insert(1, "Meeting moved to ten.").unwrap();
document.set_mark(18..21, &Mark::flag(builtin::BOLD), true).unwrap();

for span in document.spans() {
    match span {
        Span::Block(block) => println!("[{}]", block.type_name),
        Span::Text(run) => println!("{:?} with {} mark(s)", run.text, run.formatting.len()),
    }
}
assert!(document.marks_at(18).contains(&Mark::flag(builtin::BOLD)));
```

It prints `[paragraph]` and then three runs: `"Meeting moved to "` with no marks, `"ten"` with one, and `"."` with none.

## Editing a document

Most of the time your app edits through the [editor](editor-and-commands.md) and its commands, which know about the selection, the keyboard and the schema's typing rules. The document's own methods sit underneath those, and you call them directly from an importer, a migration or a test.

- `insert(pos, text)` and `delete(range)`, or `replace(range, text)` for both at once.
- `set_mark(range, &mark, on)` applies or clears formatting such as `Mark::flag(builtin::BOLD)` over a range.
- `split_block`, `join_block` and `set_block_type`, as above.

Each call is one change to the store and one step for undo. An insert at position 0 or past the end returns an error rather than panicking, and so does a block or mark the schema refuses. When several edits should undo as one, put them between `begin_undo_group` and `end_undo_group` ([Undo, history and merging](undo-and-merging.md#grouping)).

## Reacting to changes

The ready-made GPUI and egui adapters redraw what changed on their own. If you build something else on a document, such as an outline sidebar, a word count or an autosave timer, you need to know when it changed and where. `take_changes()` hands you the [`Change`](https://docs.rs/proseframe/latest/proseframe/model/struct.Change.html) records since you last asked. Each one names the `blocks` to look at again, as a range of block indices counted after the change, and says whether blocks were added or removed (`structure_changed`). `has_changes()` tells you whether anything is waiting without taking it.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::{Document, Range};

let mut document = Document::in_memory();
document.insert(1, "Meeting at nine.").unwrap();
document.take_changes(); // Clear the record the setup left.

document.replace(12..16, "ten").unwrap();
let changes = document.take_changes();
assert_eq!(changes.len(), 1);
assert_eq!(changes[0].blocks, Range::new(0, 1)); // Only block 0 changed.
assert!(!changes[0].structure_changed);
```

Taking the records works when one part of your app reads them. If more than one does, give the others a [`ChangeMark`](https://docs.rs/proseframe/latest/proseframe/model/struct.ChangeMark.html) from `change_mark()` and let them read with `changes_since(mark)`. A reader with a mark sees every change whether or not someone else took the records. It gets `None` if its mark is so old that the records are gone, and then rereads the document.

## Cursors: a place that survives edits

A position is a number. Insert a word in front of it and it points at different text. When you need to remember a place for longer than the current edit, such as a bookmark, an anchor your app stores beside the document, or the selection you save with it, ask for a [`Cursor`](https://docs.rs/proseframe/latest/proseframe/store/enum.Cursor.html) instead. `cursor_at(pos)` makes one, and `position(&cursor)` tells you where that place is now, after whatever edits came between. If the character under a cursor is deleted, the cursor moves to the next character that survives.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::Document;

let mut document = Document::in_memory();
document.insert(1, "Buy fuel.").unwrap();
let fuel = document.cursor_at(5).unwrap(); // The "f" of "fuel".

document.insert(1, "Pack the tent. ").unwrap();
assert_eq!(document.position(&fuel).unwrap(), 20); // It moved with the text.
```

Typing over a selection is different, because the new text takes the old text's place. The first character typed stands for the first character it replaced, so a cursor on that one moves to the new one, on every store. A passage that started on a misheard word still starts on the corrected word once you type over it. A cursor on any later character of the selection moves to the character after the new text.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::Document;

let mut document = Document::in_memory();
document.insert(1, "We went to the shop.").unwrap();
let went = document.cursor_at(4).unwrap(); // The "w" of "went".

document.replace(4..8, "drove").unwrap(); // "We drove to the shop."
assert_eq!(document.position(&went).unwrap(), 4); // On the "d".
```

That holds for `replace`, for typing over a selection in the editor, and for pasting over one: each is a single change that removes the selection and writes where it began.

Text typed in a later change, such as pressing Backspace and then typing, isn't a replacement. A cursor on a deleted character then lands at one end of the new text, and which end depends on the store. The in-memory store and Automerge put the cursor after it; Yrs puts it at the start.

A cursor also follows its character through undo and redo. Undo brings deleted text back as new characters, and `position` finds them instead of the text after them. The same goes for a letter `respell` rewrote, the first character typed over a selection, and a block that `MoveNode` moved.

Only this document, while it's open, knows which new character stands for which old one, and it forgets once its undo history no longer needs to know. So if you keep cursors, refresh each one after every change with `current_cursor(&cursor)` and keep the cursor it returns. That's the one to save, and the one another replica can find. Refreshing reads no text, so refreshing many cursors on every change is cheap.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::Document;

let mut document = Document::in_memory();
document.insert(1, "Buy fuel.").unwrap();
document.close_history(); // So undo takes back only the deletion.
let mut fuel = document.cursor_at(5).unwrap(); // The "f" of "fuel".

document.delete(5..9).unwrap(); // "Buy ."
document.undo().unwrap(); // "Buy fuel." again, with a new "f".
fuel = document.current_cursor(&fuel); // Now on the new "f".
assert_eq!(document.position(&fuel).unwrap(), 5);
```

Resolving a cursor can mean scanning the document, so cursors are for things you keep, not for every frame of drawing.

## Named ranges: a passage the document keeps for you

When you want to find a passage again later, like the words a comment is about, save it inside the document under a name. `save_range(name, range)` saves it, `saved_range(name)` tells you where those words are now, `saved_ranges()` lists every one, and `forget_range(name)` drops one. A named range has no look and puts no marks on the text, so nothing changes on screen and the text reads the same.

The document keeps a named range on the same characters for you, so there's nothing to refresh. Typing, deleting and a teammate's edits move it the way they move a cursor. When undo, redo, a respelling or a block move brings characters back as new ones, the same change rewrites every named range that was on them. So a teammate's copy, and this document after a reload, find the same words this one does. If two people save the same name at once, the store settles it the way it settles any value. A named range ends at the character just after it, so it shares one quirk with cursors: if someone deletes that character and text is later written right where it was, which side of the new text the range ends on is up to the store.

Saving and forgetting a range are edits, so undo takes them back. If you already keep a range as two cursors, `save_cursor_range(name, &start, &end)` saves those exact cursors.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::Document;

let mut document = Document::in_memory();
document.insert(1, "Buy fuel and bread.").unwrap();
document.save_range("errand", 5..9).unwrap(); // "fuel"
document.close_history(); // So undo takes back only the deletion.

document.delete(1..14).unwrap(); // "bread."
document.undo().unwrap(); // "Buy fuel and " is back, as new characters.
let errand = document.saved_range("errand").unwrap();
assert_eq!(document.text_range(errand), "fuel");
```

## Metadata

Every document has an id, a [`DocumentId`](https://docs.rs/proseframe/latest/proseframe/model/struct.DocumentId.html), which is a UUID string that every copy and every save shares, and `id()` reads it. Beside the text sits a small map of strings for whatever your app keeps with the document, such as a title or the name of the template it came from. `set_meta(key, value)` writes an entry and `meta(key)` reads one. On a store that saves, the map is saved with the document. Setting a value is not undoable.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::Document;

let mut document = Document::in_memory();
document.set_meta("title", "Trip plan").unwrap();
assert_eq!(document.meta("title").as_deref(), Some("Trip plan"));
```

Tables and annotations keep structured data beside the text too, each in its own way. [Tables](tables.md) and [Inline atoms, block atoms and annotations](atoms-and-annotations.md) explain them.

The [schema](schema.md) decides what a document may hold: which block types, marks and attributes, and how to add your own.
