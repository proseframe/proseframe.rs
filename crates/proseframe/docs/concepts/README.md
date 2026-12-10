# How Proseframe fits together

Learn the five parts of Proseframe and the words the rest of these docs use.

Proseframe has five layers. The document store has no window dependencies, and the view has no UI framework dependencies. Features select the store and front-end adapter your app uses.

## The five parts

A store holds one sequence of characters and block markers, the marks over it, and named maps and lists beside it. It also gives a feed of what changed, stable cursors and a version to compare. [`Store`](https://docs.rs/proseframe/latest/proseframe/store/trait.Store.html) is the trait that Automerge, the in-memory store and Yrs implement. The other layers use that trait. [Stores](stores.md) says what each store can do.

The model makes a [`Document`](https://docs.rs/proseframe/latest/proseframe/model/struct.Document.html) of that sequence. It reads the document as blocks and text runs, writes every edit as one store change and one undo entry, and holds the schema that says which block types and marks are legal. [Documents and positions](documents.md) is where to start.

The engine adds the [`Editor`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Editor.html): a document plus a selection, stored marks, commands, a keymap, input rules and the clipboard. It knows nothing about lines or pixels. The view computes geometry and passes the result to the engine in a command. [The editor, selection and commands](editor-and-commands.md) covers it.

The view lays the document out, hit-tests it, paints it in document space and hosts view extensions. A front-end adapter supplies text shaping and a painter. [The view and front-end adapters](view-and-front-ends.md) explains their responsibilities.

A front-end adapter connects Proseframe to a UI framework and adds what needs a window: the widget or element, text shaping, the system clipboard, the input method and the accessibility tree. The crate ships one for GPUI and one for egui, and you can write your own against the view's traits.

An application usually imports from two layers. This sample builds an editor with no window, types a title and makes it bold; change the text or mark and update the assertions to match.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/overview.rs
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::model::{Document, Mark, builtin};

let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.execute(Command::InsertText("Trip notes".into())).unwrap();
editor.execute(Command::SelectAll).unwrap();
editor.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD))).unwrap();

assert_eq!(editor.document().block_text(0).as_deref(), Some("Trip notes"));
assert!(editor.document().marks_at(1).contains(&Mark::flag(builtin::BOLD)));
```

The front-end adapter adds one more import, [`EditorView`](https://docs.rs/proseframe/latest/proseframe/gpui/struct.EditorView.html) for GPUI or [`EditorWidget`](https://docs.rs/proseframe/latest/proseframe/egui/struct.EditorWidget.html) for egui; the view's types appear only in an extension or a front-end adapter.

## One crate, several features

The store and the front-end adapter you use are features of the one crate; the model, the engine, the view and the in-memory store build with no feature at all. No feature is on by default.

| Feature | What it turns on |
|---|---|
| `automerge` | The Automerge store, `proseframe::store::automerge`, and the constructors on it: `Document::new`, `Document::load`, `Document::with_schema` and `Editor::new` |
| `yrs` | The Yrs store, `proseframe::store::yrs` |
| `gpui` | The GPUI adapter, `proseframe::gpui`, built against GPUI from Zed's repository, which adds the accessibility tree and the platform's reduced-motion setting |
| `gpui-crates` | The same adapter built against GPUI 0.2 from crates.io |
| `egui` | The egui adapter, `proseframe::egui` |
| `reflow` | Animated reflow when hidden text changes, `proseframe::view::reflow` |
| `gpui-fork-runs` | With `gpui`, for a GPUI whose text runs take their own size, baseline shift and letter spacing: superscript, subscript and made-up small capitals set smaller and off the baseline, and letter and word spacing. Without it, GPUI sets text with neither spacing |
| `testing` | Test support: the store conformance cases, the switch that runs a test suite on a named store, and a key, a composition and a headless frame for a test with no window |
| `internals` | `testing`, and the layers under the handle: the model document, the editor and a front-end adapter with no window, for Proseframe's own suites and a front-end adapter's |

The Yrs store and the egui adapter are experimental. They demonstrate the store and front-end adapter traits. The core team does not actively develop them.

## What is deliberately not here

Proseframe does not sync documents over a network. Instead, your application moves bytes between replicas and calls merge. It does not import or export Markdown. Its clipboard uses HTML and plain text; Markdown-style shortcuts rewrite typed text.

It has no built-in syntax highlighting; code blocks use a monospace font. Instead, use the view's `TextColors` hook to color ranges. The image block draws a placeholder box with its width, height and alt text. Instead, register a block renderer under the same name to decode and draw images.

The GPUI accessibility focus fix and HTML pasteboard are macOS-only because they use AppKit. The test suites run on macOS and Linux; Windows is untested.

## Vocabulary

These terms describe the document and the editor. The linked pages explain the less common terms where you need them.

| Term | Meaning |
|---|---|
| document | One sequence, with metadata and side objects, held in a document store. |
| block, block marker | A paragraph-level unit and the element that starts it. |
| position | A code point index into the sequence, including markers. |
| offset | A code point index within one block's text. |
| range | A half-open pair of positions, `start..end`. |
| mark | Formatting over a range. |
| span, text run | A block marker or a run of text with uniform marks. |
| schema | The block types, mark types and attributes a document may hold. |
| container, parent chain | A type with no marker and a block's containing types, outermost first. |
| instance, payload | A mark named `family:id` and its metadata in a side object. |
| caret, cursor | A collapsed selection and a stable element reference, respectively. |
| command, outcome, rejection | An editor action, its result and a reason it cannot run. |
| engine plugin, view extension | A command hook and a feature that draws or handles input in the view. |
| merge, fork, replica | Combine changes, copy a document for another actor, and that copy. |

[Schema: blocks and marks](schema.md) explains types and parent chains. [Inline atoms, block atoms and annotations](atoms-and-annotations.md) explains instances and side objects. [Tables](tables.md) explains the cell grid. [Undo, history and merging](undo-and-merging.md) explains undo groups and replicas. [The view and front-end adapters](view-and-front-ends.md) explains shaping, painting and extension types.

## Where to go next

The following pages explain each layer in detail. Read [Documents and positions](documents.md) next. It defines the positions that commands, selections and annotations use. The [reference](../reference/README.md) lists commands, shortcuts and input rules.
