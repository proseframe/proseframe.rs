# Try the editor without a window

Build, edit, format and save a document from a plain Rust program, before you pick a framework.

An editor works without a window. This program runs commands, reads the resulting text and saves the document to bytes.

## Add the crate

Add `proseframe` to a new binary crate. No feature is on by default, so turn on `automerge`: it is the document store the program and its save at the end need.

```toml
# Cargo.toml
[dependencies]
proseframe = { version = "0.2", features = ["automerge"] }
```

This program types a sentence, makes it bold and saves it. Change the sentence to your own text.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# fn main() -> Result<(), Box<dyn std::error::Error>> {
# #[cfg(feature = "automerge")] {
// src/main.rs
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::model::{Mark, Span, builtin};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Allow all built-in block types, marks, tables and typing shortcuts.
    let mut editor = Editor::new(SurfaceConfig::rich_text());

    editor.execute(Command::InsertText("Pack the tent and the stove.".into()))?;
    editor.execute(Command::SelectAll)?;
    editor.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))?;

    for span in editor.document().spans() {
        match span {
            Span::Block(block) => println!("[{}]", block.type_name),
            Span::Text(run) => println!("{:?} with {} mark", run.text, run.formatting.len()),
        }
    }

    let bytes = editor.document_mut().save()?;
    println!("saved {} bytes", bytes.len());
    Ok(())
}
# main()?;
# }
# Ok(())
# }
```

It prints a paragraph marker, the sentence with one mark, and the size of the saved document in bytes.

## Create a document and an editor

[`Editor::new`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Editor.html#method.new) creates an editor with one empty paragraph on the Automerge store. The caret starts in that paragraph. It is short for `Editor::with_document(Document::new(), config)`, the form you use for a document you loaded. The configuration, `SurfaceConfig::rich_text()`, allows everything the built-in schema has; a comment box or a title field [narrows it](../concepts/editor-and-commands.md#surface-configuration).

## Type and format with commands

Every edit is a `Command` run through `execute`. `InsertText` types at the caret, `SelectAll` selects the paragraph, and `ToggleFormat` with the bold mark puts the mark over the selection. `execute` returns an `Outcome`. `Applied` reports what changed; `Rejected` reports why the command cannot run. A rejection does not panic. The `?` propagates model or store errors.

Imports omitted; this command shows a rejection at an empty caret.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
# use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
# let mut editor = Editor::new(SurfaceConfig::rich_text());
// The caret is collapsed, so there is nothing to link.
let outcome = editor.execute(Command::SetLink { href: "https://example.com".into() })?;
assert_eq!(outcome, Outcome::Rejected(Rejection::NothingSelected));
# }
# Ok::<(), proseframe::model::ModelError>(())
```

After the three commands the paragraph reads the sentence in bold, and the selection still covers it.

## Read the result

`document()` borrows the document. `spans()` is the flat list of what it holds: a block marker, then runs of text split where the marks change. `block_text(0)` is the text of the first block without its marker, and `text()` is the whole document with each marker written as U+FFFC. A [position](../concepts/documents.md#positions) is a code point index with the markers counted, so the text of the first paragraph starts at 1.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
# use proseframe::engine::{Command, Editor, SurfaceConfig};
# use proseframe::model::{Mark, builtin};
# let mut editor = Editor::new(SurfaceConfig::rich_text());
# editor.execute(Command::InsertText("Pack the tent and the stove.".into()))?;
# editor.execute(Command::SelectAll)?;
# editor.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))?;
assert_eq!(editor.document().block_text(0).as_deref(), Some("Pack the tent and the stove."));
assert!(editor.is_mark_active(&Mark::flag(builtin::BOLD)));
# }
# Ok::<(), proseframe::model::ModelError>(())
```

## Save the bytes

`save` returns the whole document as bytes, which `Document::load` opens again. The undo history is not in them. Only a store with persistence can save. The in-memory store cannot, as this comparison shows.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
# use proseframe::model::Document;
let mut document = Document::in_memory();
assert!(document.save().is_err()); // Does not work: the in-memory store cannot save.
let mut document = Document::new();
assert!(document.save().is_ok()); // Works: the Automerge store saves.
# }
```

## What you have now

You have built, formatted and saved a document without a window. The same `Editor` sits inside the GPUI view and the egui widget; a front-end adapter adds the window, text shaping, the clipboard, input methods and accessibility, and sends the commands you just sent by hand.

## See also

- [Add Proseframe to a GPUI app](gpui.md)
- [Add Proseframe to an egui app](egui.md)
- [Documents and positions](../concepts/documents.md)
- [The editor, selection and commands](../concepts/editor-and-commands.md)
- [Save, load and merge documents](../how-to/save-load-and-merge.md)
