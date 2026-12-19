# Write a front-end adapter

Build a front-end adapter for your framework using Proseframe's shared layout, painting and input code.

The [view](../concepts/view-and-front-ends.md) handles editing and layout without a window. Your adapter connects its traits to your framework, as GPUI and egui do.

## What is already done

The view lays out blocks and shapes those near the viewport. It hit-tests clicks and drags, handles event ordering and the keymap, and chooses a paste format. It also orders drawing operations in document space, derives accessibility runs and hosts [view extensions](../how-to/annotations-extension.md).

## The four things you implement

1. A [`Shaper`](https://docs.rs/proseframe/latest/proseframe/view/shaper/trait.Shaper.html) over your text system: rows with one x per code point, each row's shaped line handed back behind `ShapedLineData`, which the view enumerates and you downcast to paint. Honor a request's no-break ranges. Ending a row inside one cuts an inline atom in two. Honor its `direction`: the view orders right-to-left and mixed text itself and asks for each directional run of a row on its own, `Rtl` or `Ltr`; lay an `Rtl` request out from the right, its first character rightmost, with mirrored brackets. Whatever the direction, a row's `xs` count the characters' advances in their order.
2. A [`Surface`](https://docs.rs/proseframe/latest/proseframe/adapter/front_end/trait.Surface.html) over your drawing API: two rectangle fills, a polyline, the glyphs your shaper made (`Glyphs`), a clip, a part, and the opacity glyphs are drawn at. Its `native` hands your own painter to an extension that paints natively.
3. A [`Pasteboard`](https://docs.rs/proseframe/latest/proseframe/view/clipboard/trait.Pasteboard.html) over the system clipboard, if your framework can read it inside an event handler.
4. The platform's objects: the widget, focus, the input method bound to `view::ime`, accessibility nodes from `view::a11y`, and the conversion of keystrokes, pointer events and cursor icons.

## The four calls you make

`frame::prepare` prepares a frame in document space, and `paint::draw` draws it onto your surface. `control::Controller` handles an event and reports whether to consume it, redraw, focus or animate. `blink` tracks the caret's phase using your timer. [`FrontEnd`](https://docs.rs/proseframe/latest/proseframe/view/front_end/struct.FrontEnd.html) holds the state every front-end adapter carries between events and makes the first three calls with it. The sample's clipboard stub is hidden.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/widget.rs
use proseframe::engine::{Editor, Keystroke, SurfaceConfig};
use proseframe::model::Document;
use proseframe::adapter::front_end::{Bound, FrontEnd};
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::Shaper;
use proseframe::view::MonoShaper;
use proseframe::view::typography::Typography;
# use proseframe::adapter::front_end::clipboard::Pasteboard;

pub struct MyWidget {
    pub editor: Editor,
    pub layout: DocumentLayout,
    core: FrontEnd,
    // The platform's own: its shaper, its node ids, its click counting, its timers.
}

impl MyWidget {
    pub fn new(document: Document, typography: Typography) -> MyWidget {
        let (editor, layout, core) = FrontEnd::open(document, SurfaceConfig::rich_text(), typography);
        MyWidget { editor, layout, core }
    }

    fn bound(&mut self) -> Bound<'_> {
        self.core.bind(&mut self.editor, &mut self.layout)
    }

    /// A key from the platform; answers whether to redraw.
    pub fn key(&mut self, key: &Keystroke, shaper: &dyn Shaper) -> bool {
        let response = self.bound().key_down(key, shaper, &mut NoClipboard);
        // Also stop the event, take focus and ask for a frame as it says.
        response.redraw
    }
}

# struct NoClipboard;
# impl Pasteboard for NoClipboard {
#     fn read_text(&mut self) -> Option<String> { None }
#     fn read_html(&mut self) -> Option<String> { None }
#     fn read_token(&mut self) -> Option<String> { None }
#     fn write_text(&mut self, _text: &str, _token: Option<&str>) {}
#     fn write_html(&mut self, _html: &str) {}
# }
let mut widget = MyWidget::new(Document::in_memory(), Typography::with_family("Mono", None));
widget.key(&Keystroke::parse("enter").unwrap(), &MonoShaper { advance: 10.0 });
assert_eq!(widget.editor.document().block_count(), 2);
```

The engine and the layout stay fields because a host borrows both for every geometry query.

## The order to work in

1. Draw text. Implement the shaper, the surface's rectangle verbs, `part` (a part whose `layer` is set is a compositing layer), and `draw_glyphs` for `Glyphs::Text`. Paint each of the block's paint lines where `BlockText::lines` places it: `layout.line_left(line)` to the right of the block's origin and `layout.row_top(line.row)` below it. `line_left` is zero except for the first line of a paragraph with a [first-line indent](../how-to/style.md#indent-the-first-line-of-each-paragraph), the lines under the first of one with a [hanging indent](../how-to/style.md#hang-the-lines-under-the-first), and the lines of an [aligned paragraph](../how-to/align-text.md). An aligned paragraph has a paint line per row, and a justified row a paint line per word, several on one row; a row with [right-to-left text](../how-to/right-to-left-text.md) has a paint line per directional run, in the text's order rather than left to right. Paint each where `line_left` says. Your shaper never sees any of it. Call `FrontEnd::open`, then `prepare` and `paint::draw` each frame. The step list has no step for the page itself, so fill the viewport with the theme's background first. Apply the returned `effects` through `control::apply_prepared` to carry out extension requests. Use `prepare_settled` for a still image. Scrolling over unmeasured blocks otherwise settles on the next frame.
2. Draw the caret and decorations. Draw the rest of `Glyphs` (list markers, labels and shadows) and use `next_blink` and `caret_visible` for the caret. For a line clamp, implement `clip` over your framework's clip rectangle; a surface that draws unclipped shows the clamped line whole under its ellipsis. The ellipsis comes as a label: set it on the row's baseline in the face that measured it.
3. Handle the pointer. Call `place` each frame with the view's top-left, deliver `PointerInput`s with the click count right on the press, focus the view before a press, and pass the pointer handlers your pasteboard.
4. Handle keys and text. Send shortcuts to `key_down` and text input to `insert_from_input`. The controller leaves printable keystrokes unhandled so the platform can deliver text input. Without `insert_from_input`, the editor cannot insert typed characters.
5. Connect the input method. Bind its protocol to `view::ime` for the text, selected and marked ranges, in UTF-16 within the caret's block, and to `insert_from_input`, `replace_and_mark`, `accept_marked_text` and `delete_surrounding`.
6. Handle scrolling. The frame reveals the caret; add the wheel through `Bound::wheel`. During a drag outside the view, run the autoscroll step once a frame and keep asking for frames while the page is on its way. The step scrolls by the time since the last one, read from the view's clock.
7. Build accessibility nodes from `a11y::text_runs_with_tables` as children of the view's node. Read the selection from `selection_runs` and map incoming selections back with `document_position`. A run's bounds, character positions and widths are in the window's logical pixels. If your platform's accessibility coordinates are device pixels, as AccessKit's are, multiply them by the window's scale factor. Give a text input's node the runs' joined values as its value: AccessKit reads a multiline input's value from the node only. The runs already end each block's paragraph with a `\n`, so you add nothing between blocks.

## Test it without a window

`view::test_host`, behind the `internals` feature, is a front-end adapter with no window, shaped by `MonoShaper`, that records what each frame draws. Compare your adapter's drawing operations with the test host's for the same document.

## The two adapters to copy from

`proseframe::gpui` is retained-mode: an element over the view, a shaper over GPUI's text system, and a pasteboard that adds the HTML flavor on macOS. `proseframe::egui` is immediate-mode: it counts clicks itself because egui counts them on release, and takes the clipboard as egui pushes it, through the controller's `paste`, `copy` and `cut`. That clipboard carries plain text only. The egui adapter is experimental. The core team does not actively develop it, and contributors are welcome to take it on.

## Tell us

Open an issue or a pull request at [github.com/proseframe/proseframe.rs](https://github.com/proseframe/proseframe.rs).

## See also

- [The view and front-end adapters](../concepts/view-and-front-ends.md)
- [Add Proseframe to an egui app](../getting-started/egui.md)
- [Draw comments with a view extension](../how-to/annotations-extension.md#test-with-the-test-host)
