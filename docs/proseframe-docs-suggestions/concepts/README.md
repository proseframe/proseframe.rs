# How Proseframe fits together

Proseframe has five parts. The document store has no window dependencies, and the view has no UI framework dependencies. Features select the store and front-end adapter your app uses.

## The five parts

A **document** is your content as Proseframe understands it: paragraphs, headings, lists, and formatted text. It reads its store's content as blocks and text runs, writes every edit as one store change and one undo entry, and holds the schema that says which kinds of blocks and marks are allowed.

[→ Documents and positions](documents.md)

Every document has a **document store** underneath it, which holds the working copy of the document's content. The store keeps the text, its formatting, and the data that goes with them, and it tracks what changed after each edit. [`Store`](https://docs.rs/proseframe/latest/proseframe/store/trait.Store.html) is the trait every store implements. Proseframe comes with a built-in in-memory store and ready-made store adapters for Automerge and Yrs, and you can write an adapter for another storage library. Automerge and Yrs are CRDTs (**C**onflict-free **R**eplicated **D**ata **T**ypes), so they can merge edits made on other copies of a document, and each can also save itself in its own file format. A store still isn't the same thing as a file format: the in-memory store holds your document while the application runs, but has no file format of its own. To save to a portable format such as `.md` or `.rtf`, write a conversion helper that reads an in-memory document out to that format and builds one back when a file opens, and give the document a schema that allows only what the format can represent.

[→ Stores](stores.md)

The **editor** wraps a document and handles everything about the act of editing it: where the cursor or selection is, what typing does, keyboard shortcuts, commands like bolding or italicizing text, and what copying and pasting do to the content. It knows nothing about how the document looks.

[→ The editor, selection and commands](editor-and-commands.md)

The **view** lays out the document: it works out where lines wrap, where every letter sits, and which character a click lands on. Essentially, the view determines what gets drawn where. The view is independent of any UI toolkit, so it relies on a front-end adapter to measure text and to draw.

The **front-end adapter** lets you use Proseframe in a real app by connecting it to the UI framework your app's front end is built with. It puts the pixels on the screen, measures text in real fonts, connects to the system clipboard and the input method for languages like Japanese, and supports accessibility features like screen readers. You can use the ready-made GPUI and egui adapters, or write your own.

[→ The view and front-end adapters](view-and-front-ends.md)

## What your app brings

Proseframe is the editing part of a writing app. A few neighboring jobs are left to you, so you can use the tools that fit your app.

**Saving and syncing.** Proseframe gives you a document's bytes and can merge one copy into another. Your app decides where files are kept and how copies reach each other, whether that's a server, peer-to-peer or a cloud folder.

**Collaboration extras.** Proseframe merges everyone's edits, but showing who else is in the document is up to your app: send each person's cursor over your own connection, and draw their carets and selections with a view extension.

**File formats.** Proseframe doesn't read or write Markdown or other formats directly; a small conversion helper can (see the store above). Copying puts HTML and plain text on the clipboard, and Markdown-style shortcuts like `**bold**` and `# Heading` work as you type.

**Toolbars and menus.** The editor tells you whether each command can run and whether its formatting is active, so you can build buttons that match your app.

**Code and images.** Code blocks are set in a monospace font; to color them, use the view's `TextColors` hook with the highlighter you like. Images show as a placeholder box until you register a renderer that decodes and draws them.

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
