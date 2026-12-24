# Hide text and fold sections

Leave words or whole sections out of the view without changing the document, and animate the change.

The document keeps every word, and other replicas never see what one view hides. The fragments below are from the hidden text example, `crates/proseframe-examples/examples/hidden_text.rs`.

## Who decides what is hidden

Your application supplies a [`HiddenText`](https://docs.rs/proseframe/latest/proseframe/engine/hidden/trait.HiddenText.html) provider that returns the document's hidden ranges. The editor asks again after every change to the document, so a range anchored to the text follows edits, merges and undo by itself.

## Hide annotated words

`HideAnnotations` hides the ranges of annotation kinds you choose. Install it under a name with `set_hidden_text`; `hidden()` returns those ranges.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/hide_text.rs
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenKind, HideAnnotations};
use proseframe::engine::{Editor, SurfaceConfig};
use proseframe::model::{Annotation, Document, MarkSpec, Range, Schema};

// A schema with an annotation kind for filler words, and one filler marked.
let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("filler").annotated())?;
let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "So um, we went down to the river.")?;
document.annotate(Range::new(4, 8), &Annotation::of_kind("filler"))?;

let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
editor.set_hidden_text("fillers", Rc::new(HideAnnotations::new(HiddenKind::Omitted, ["filler"])));

let hidden = editor.hidden();
assert_eq!(hidden.omitted(), &[Range::new(4, 8)]);
let text = editor.document().block_text(0).unwrap();
let visible = hidden.block_hiding(0, 1, text.chars().count()).visible(&text, false);
assert_eq!(visible.text, "So we went down to the river.");
# Ok::<(), Box<dyn std::error::Error>>(())
```

`HiddenKind::Omitted` leaves the words out of copies too; `HiddenKind::Folded` copies them with a selection across them. `remove_hidden_text` with the same name shows them again.

## Hide marked text

When the words to hide already carry a formatting mark, `HideMarks` hides them by that mark. You give it a check that looks at the marks on a stretch of text and says whether to hide it.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenKind, HideMarks};
use proseframe::engine::{Editor, SurfaceConfig};
use proseframe::model::{Document, Mark, MarkSpec, Range, Schema};

// A schema with a formatting mark for filler words, and one filler marked.
let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("filler"))?;
let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "So um, we went down to the river.")?;
document.set_mark(Range::new(4, 8), &Mark::flag("filler"), true)?;

let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
let fillers = HideMarks::new(HiddenKind::Omitted, |marks| {
    marks.iter().any(|mark| mark.name == "filler")
});
editor.set_hidden_text("fillers", Rc::new(fillers));

assert_eq!(editor.hidden().omitted(), &[Range::new(4, 8)]);
# Ok::<(), Box<dyn std::error::Error>>(())
```

The check sees all the marks on the text at once, so it can weigh one against another: hide what a `cleanup` mark names, say, unless a `keep` mark is there too. Give the same answer for the same marks every time. To hide by a different rule, such as when a reader turns a layer on, install a new `HideMarks` under the same name.

`HideMarks` stays fast in long documents. After a change it reads only the paragraphs that changed, so typing a letter costs the same in a short page as in a book-length document with a mark on every word.

## Fold a section

A section folds with a `HiddenRange::folded` over the blocks under a heading; a block covered whole takes no height. A placeholder reserves room for a band your application paints and handles clicks on. This fragment folds the blocks under a heading.

```rust,ignore
HiddenRange::folded(Range::new(block.range.end, last.range.end))
    .with_placeholder(Placeholder::block(30.0, label).with_key(block.index as u64)),
```

The example paints the band with a view extension and unfolds on a click.

## Tell the editor it changed

Document changes update hidden ranges automatically. When your own state changes, such as folding a section or disabling a layer, call `rehide`. On GPUI, also notify the view.

```rust,ignore
view.editor_mut().rehide();
cx.notify();
```

Installing or removing a provider is itself a change and needs no `rehide`.

## Animate the reflow

With the `reflow` feature, off by default and adding no dependency, a change of what is hidden slides and fades the text to its new place instead of snapping. One call on the view or widget turns it on:

```rust,ignore
view.set_reflow(true);
```

With reduced motion, the text moves without animation. The reflow motion example, `crates/proseframe-examples/examples/reflow_motion.rs`, has sliders for the animation settings.

## What hidden text does to editing

Hidden text takes no width, and lines break as if it were absent. A paragraph whose text is all hidden takes no room, unless an inline placeholder stands at its first character: then it keeps one line, with the placeholder on it. An inline placeholder's room stays on the line of the words beside it; `with_breaks(PlaceholderBreaks::Before)`, `After` or `Both` lets a line break there. The room itself is never cut in two. The caret never sits inside it; an arrow key steps over a hidden range in one move. A selection containing hidden text deletes it with the rest; Backspace and Delete beside a hidden range skip it and remove the visible character beyond. Typing at the edge of a hidden range goes outside it.

## See also

- [Hidden text](../concepts/view-and-front-ends.md#hidden-text)
- [Annotations](../concepts/atoms-and-annotations.md#annotations)
- [Fit the editor to its content](fit-to-content.md)
