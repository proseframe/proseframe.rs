# The view and front-end adapters

Understand what the framework-neutral view does and what a front-end adapter adds, so you know where a feature belongs.

The view lays out, measures, hit-tests and decorates an [editor](editor-and-commands.md)'s document without a window; a front-end adapter adds the window, text shaping, the clipboard, the input method and accessibility.

## What the view is

The view is the `proseframe::view` module; nothing in it names a UI framework. It uses document-space coordinates in logical pixels before scrolling. The x origin is the content column's left edge; the y origin is the first block's top. A front-end adapter adds its origin and subtracts the scroll offset.

## Layout and virtualization

[`DocumentLayout`](https://docs.rs/proseframe/latest/proseframe/view/layout/struct.DocumentLayout.html) is a per-block height cache with estimates for unmeasured blocks. Only blocks near the viewport are shaped, and the model's change records invalidate it. Text lays out left to right only.

## Shaping

A front-end adapter implements [`Shaper`](https://docs.rs/proseframe/latest/proseframe/view/shaper/trait.Shaper.html) over its own text system. It takes a `ShapeRequest` and returns `ShapedText`, with one x position per code point per visual row. `MonoShaper`, a monospace stand-in, runs the view's tests without a window.

## Painting

`frame::prepare` takes the scroll anchor, shapes the visible blocks, runs the extensions, clamps the scroll and reveals the caret. `paint::steps` turns the result into one ordered list in document space, and `paint::draw` walks it onto the front-end adapter's `Surface`. It calls the renderers, node views and extensions itself, through one `Painter` over that surface, and hands the surface only rectangles, lines and glyphs its own shaper made.

## The front-end adapter's state

[`FrontEnd`](https://docs.rs/proseframe/latest/proseframe/view/front_end/struct.FrontEnd.html) is the state every front-end adapter carries between events beside the engine and its layout: extensions, blink phase, clipboard cache, theme, focus and the clock. `FrontEnd::bind` borrows the three together for one event or frame.

## Theme and typography

`Theme` supplies the view's colors for light and dark appearances. `Typography` supplies its lengths and font settings. Both have plain defaults. See [Style the editor](../how-to/style.md).

## View extensions

An [`Extension`](https://docs.rs/proseframe/latest/proseframe/view/extension/trait.Extension.html) sees every pointer and key event before the view and stops it by answering `Handled::Consumed`. Once a frame its `prepaint` measures through a `Host`, and it paints in a `Slot` of one of four `Layer`s through a `Canvas`. A `BlockRenderer` draws a block type. An `InlineRenderer` draws an atom family. `TextColors` colors text without storing those colors in the document. A `Bundle` installs them in one call, and `InputOwner` determines who handles events that all extensions pass.

This sample installs an empty bundle on the test host and draws one frame.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/view_and_front_ends.rs
# #[cfg(feature = "testing")] {
use proseframe::model::Document;
use proseframe::extension::Bundle;
use proseframe::view::test_host::TestHost;

let mut host = TestHost::new(Document::in_memory());
host.install(Bundle::new());
host.type_text("Agenda for Monday");
let drawn = host.draw();
assert!(!drawn.is_empty());
# }
```

## Hidden text

A `HiddenText` provider returns the ranges the view leaves out, and the editor asks again after every change, so hidden ranges follow edits; nothing is deleted. `HideAnnotations` hides the ranges of some annotation kinds, `HideMarks` hides text whose formatting marks you pick, and the `reflow` feature slides text to its new place. See [Hide text and fold sections](../how-to/hide-text.md).

## Fitting content

A view fills its host's box and scrolls inside, or, with `Sizing::FitContent`, takes the height its content needs, up to a maximum, or only its first few lines with a `LineClamp`, the last one ending in an ellipsis. Fitting shapes every block up front, so use it for short documents such as note boxes. See [Fit the editor to its content](../how-to/fit-to-content.md).

## What a front-end adapter adds

A front-end adapter implements four things: a `Shaper`, a `Surface`, a `Pasteboard`, and the platform's objects for the element, focus, the input method and accessibility. It uses four shared components, `frame::prepare`, `paint::draw`, `control::Controller` and `blink`. [Write a front-end adapter](../integrations/write-a-front-end.md) walks through them.

This page left out the geometry contracts and the shipped adapters' event mapping. Read [Build a toolbar](../how-to/build-a-toolbar.md) next.
