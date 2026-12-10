# Draw comments with a view extension

Draw comment annotations, handle clicks, color text and test your extension without a window.

An [annotation](../concepts/atoms-and-annotations.md#annotations) is an instance over a range of text with a payload beside it. The document stores and merges it, the view measures it into rows every frame, and a [view extension](../concepts/view-and-front-ends.md#view-extensions) draws it. The steps below build a `comment` kind and its extension, install both as one bundle, and drive them on the test host. The repository's `crates/proseframe-review` has a complete extension. The `egui_view --review` example shows it in a window.

## Declare the kind

Call `annotated()` last on the mark spec. It forces expansion to none, so text typed at a comment's edge stays outside it.

```rust
// src/comments.rs
use proseframe::model::{MarkSpec, Schema};
let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("comment").annotated()).unwrap();
```

## Annotate a range

A surface creates only the kinds its configuration names. The command takes a range, or the selection when the range is `None`, and returns the new instance's id. Imports omitted from here on.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Outcome, SurfaceConfig};
# use proseframe::model::{Annotation, Document, MarkSpec, Schema};
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("comment").annotated()).unwrap();
let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "TODO: meet at the north gate at nine.").unwrap();
let config = SurfaceConfig::rich_text().annotations(["comment"]);
let mut editor = Editor::with_document(document, config);
let outcome = editor.execute(Command::Annotate {
    range: Some((19..29).into()),
    annotation: Annotation::of_kind("comment").with("author", "Ada").with("text", "Which gate?"),
}).unwrap();
let Outcome::Applied(applied) = outcome else { panic!("the surface takes comments") };
let id = applied.instance.unwrap();
assert_eq!(editor.document().annotation(&id).unwrap().range, Some((19..29).into()));
```

The document now holds one comment over `north gate`, made in one undo entry. `annotations_at` finds it by position and `remove_annotation` takes it out. Deleting all its text leaves it dangling and keeps its payload.

## Paint under the text

An extension declares the slots it paints in and paints each from a canvas carrying this frame's annotations, measured into rows. Paint the comment highlight below the selection so both remain visible.

```rust
# use proseframe::extension::{Canvas, Extension, Layer, Painter, Slot};
# use proseframe::view::theme::Color;
const WASH: Color = Color::rgb(0xfff1a8);
#[derive(Default)]
struct Comments;
impl Extension for Comments {
    fn slots(&self) -> Vec<Slot> {
        vec![Layer::BelowSelection.into()]
    }
    fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
        // Collect the rows first because filling also borrows the canvas.
        let lines: Vec<_> = canvas.annotations_of("comment").flat_map(|a| a.lines()).collect();
        for line in lines {
            canvas.fill_rect(line, 2.0, WASH);
        }
    }
}
```

Nothing is drawn yet. The canvas carries only the annotation kinds declared by a bundle. Geometry of your own is measured in `prepaint` through the host.

## See pointer events first

Every pointer and key event reaches the extensions before the view, in installation order, and stops at the first that returns `Handled::Consumed`. A pointer event arrives with the document position under it. This handler selects the comment under a press and consumes it, so the view places no caret.

```rust
# use proseframe::extension::{Canvas, Extension, Handled, Host, Layer, Painter, PointerEvent, Slot};
# struct Comments;
# impl Extension for Comments {
#     fn slots(&self) -> Vec<Slot> { vec![Layer::BelowSelection.into()] }
    fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
        let Some(id) = host.document().annotations_at(event.pos).into_iter().next() else {
            return Handled::Pass;
        };
        if let Some(range) = host.document().annotation(&id).and_then(|a| a.range) {
            host.set_selection(range);
        }
        Handled::Consumed
    }
# }
```

Consume only the events your extension handles. Consuming every pointer move would stop the view's drag selection. The host also runs commands, writes the clipboard and reveals a range.

## Color text from outside

[`TextColors`](https://docs.rs/proseframe/latest/proseframe/view/extension/trait.TextColors.html) colors ranges without storing the colors in the document. Use it for syntax highlighting or other computed colors. It is asked once per layout of the block and sees the block's text and type, not its marks. This one colors every `TODO`.

```rust
# use proseframe::extension::{ColoredRange, TextBlock, TextColors};
# use proseframe::view::theme::Color;
const FLAG: Color = Color::rgb(0xc62828);
struct Todos;
impl TextColors for Todos {
    fn colors(&self, block: &TextBlock<'_>) -> Vec<ColoredRange> {
        let chars = block.text.chars().count();
        (0..chars).filter(|&i| block.text.chars().skip(i).take(4).eq("TODO".chars()))
            .map(|i| ColoredRange::new(i..i + 4, FLAG)).collect()
    }
}
```

The block's layout caches these colors. Call `DocumentLayout::recolor` when they change without a document edit.

## Install it as a bundle

A [`Bundle`](https://docs.rs/proseframe/latest/proseframe/view/extension/struct.Bundle.html) installs a feature in one call. Without the `annotations` line the canvas never carries comments; without the `configure` line the surface refuses to create them.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::extension::{Bundle, ColoredRange, Extension, TextBlock, TextColors};
# #[derive(Default)] struct Comments;
# impl Extension for Comments {}
# struct Todos;
# impl TextColors for Todos { fn colors(&self, _: &TextBlock<'_>) -> Vec<ColoredRange> { vec![] } }
let bundle = Bundle::new()
    .extension(Comments::default())
    .text_colors("todos", Todos)
    .annotations("comment")
    .configure(|config| { config.annotations.insert("comment".to_owned()); });
# let _ = bundle;
```

## Test with the test host

[`TestHost`](https://docs.rs/proseframe/latest/proseframe/view/test_host/struct.TestHost.html), behind the `internals` feature, is a front-end adapter with no window. It sequences events as a window does, lays out with a ten-pixel monospace shaper, and records what a frame draws, so every rectangle reads as a count of characters.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "testing")] {
# use proseframe::model::{Annotation, Document, MarkSpec, Schema};
# use proseframe::extension::{
#     Bundle, Canvas, ColoredRange, Extension, Handled, Host, Layer, Painter, PointerEvent,
#     PointerInput, Slot, TextBlock, TextColors,
# };
# use proseframe::view::test_host::{Drawn, TestHost};
# use proseframe::view::theme::Color;
# const WASH: Color = Color::rgb(0xfff1a8);
# const FLAG: Color = Color::rgb(0xc62828);
# #[derive(Default)] struct Comments;
# impl Extension for Comments {
#     fn slots(&self) -> Vec<Slot> { vec![Layer::BelowSelection.into()] }
#     fn paint(&mut self, _slot: Slot, canvas: &mut Canvas<'_>) {
#         let lines: Vec<_> = canvas.annotations_of("comment").flat_map(|a| a.lines()).collect();
#         for line in lines { canvas.fill_rect(line, 2.0, WASH); }
#     }
#     fn mouse_down(&mut self, event: &PointerEvent, host: &mut Host<'_>) -> Handled {
#         let Some(id) = host.document().annotations_at(event.pos).into_iter().next() else { return Handled::Pass };
#         if let Some(range) = host.document().annotation(&id).and_then(|a| a.range) { host.set_selection(range); }
#         Handled::Consumed
#     }
# }
# struct Todos;
# impl TextColors for Todos {
#     fn colors(&self, block: &TextBlock<'_>) -> Vec<ColoredRange> {
#         let chars = block.text.chars().count();
#         (0..chars).filter(|&i| block.text.chars().skip(i).take(4).eq("TODO".chars())).map(|i| ColoredRange::new(i..i + 4, FLAG)).collect()
#     }
# }
# let bundle = Bundle::new().extension(Comments::default()).text_colors("todos", Todos).annotations("comment")
#     .configure(|config| { config.annotations.insert("comment".to_owned()); });
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("comment").annotated()).unwrap();
# let mut document = Document::in_memory_with_schema(schema);
# document.insert(1, "TODO: meet at the north gate at nine.").unwrap();
# document.annotate(19..29, &Annotation::of_kind("comment").with("author", "Ada")).unwrap();
let mut host = TestHost::new(document);
host.install(bundle);
let drawn = host.draw();
let wash = drawn.iter().position(|d| d.fill() == Some(WASH)).expect("the wash");
assert!(wash < drawn.iter().position(Drawn::is_text).unwrap(), "under the glyphs");
// "north gate" starts at x = 180 px and spans 100 px at ten pixels per character.
assert_eq!(drawn[wash].rect().map(|r| (r.x, r.width)), Some((180.0, 100.0)));
host.pointer(PointerInput::down((200.0, 10.0)));
assert_eq!(host.selection(), (19, 29), "the press selected the comment");
assert_eq!(host.text_inks(0).unwrap()[0], (0..4, FLAG));
# }
```

The highlight is drawn before the glyphs, the press selects the comment, and the first four characters carry the flag color. In a window, the same bundle goes to the front-end adapter's `install`.

## Where extensions stop

The editor manages focus, the pointer, scrolling, accessibility and text layout. An extension cannot edit the document while painting. Instead, run a command through the host in an input handler. A geometry query lays out every block before the range it asks about, so measure what is on screen. An extension that takes over the gestures, such as a drawing tool, sets the input owner to the extensions, and the view then types nothing and draws no caret.

An extension that moves a reading position of its own, such as a highlight the arrow keys step through while the caret stays put, can have screen readers follow it. Return the range from `accessible_selection`, and the editor reports it to assistive technology as the selection, so a screen reader reads it at each move. Return `None` and the editor reports its own selection again. The range is only reported: the editor draws nothing there, and copying, typing and the input method still use the real selection. The editor asks only while a screen reader is connected, so the method costs nothing otherwise. Both front-end adapters report it with no work of their own.

## See also

- [Inline atoms, block atoms and annotations](../concepts/atoms-and-annotations.md#annotations)
- [The view and front-end adapters](../concepts/view-and-front-ends.md#view-extensions)
- [Add custom blocks and inline atoms](custom-blocks-and-atoms.md)
