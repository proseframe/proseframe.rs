# Fit the editor to its content

Make a note box or chat input that grows with its text and stops at a maximum.

By default a view fills the box its host gives it and scrolls inside. For a note box, the host gives a width and the view measures the height the text needs, up to a maximum. The fragments below are from the note boxes example, `crates/proseframe-examples/examples/note_boxes.rs`.

## Fill or fit

Use [`Sizing::FitContent`](https://docs.rs/proseframe/latest/proseframe/view/fit/enum.Sizing.html) to fit the view and set a hint for an empty document.

```rust,ignore
view.set_sizing(Sizing::FitContent(fit));
view.set_empty_hint(Some(hint.to_owned()));
```

An empty document is one line tall, or as tall as its empty hint, the gray text shown before anything is typed. The egui widget has the same two calls.

## Set a minimum and maximum

A `FitContent` carries an optional minimum and maximum, padding included, and the minimum wins when they disagree. Past the maximum the view stops growing and scrolls inside. This example sets a maximum of 160 logical pixels.

```rust,ignore
FitContent::new().max_height(160.0),
```

This test measures a fitted view and checks that content taller than 120 logical pixels scrolls.

```rust
// src/fit_to_content.rs
# #[cfg(feature = "internals")] {
use proseframe::model::Document;
use proseframe::view::fit::{FitContent, Sizing};
use proseframe::view::test_host::TestHost;

let mut note = Document::in_memory();
note.insert(1, "A note long enough to wrap onto several lines at three hundred pixels wide, and then some.").unwrap();
let mut host = TestHost::new(note);
host.set_sizing(Sizing::FitContent(FitContent::new().max_height(120.0)));
let fitted = host.measure(300.0);
assert_eq!(fitted.height, 120.0);
assert!(fitted.scrolls()); // the content is taller than the box
# }
```

## Clamp to a few lines

A list of notes shows each one's first lines and offers the rest behind a "Show more". Give the fit a [`LineClamp`](https://docs.rs/proseframe/latest/proseframe/view/fit/struct.LineClamp.html): the view is as tall as its first lines, and when that cuts anything off the last line ends in an ellipsis, cut short of the room the host keeps at the line's end for its control.

```rust
// src/fit_to_content.rs
# #[cfg(feature = "internals")] {
use proseframe::model::Document;
use proseframe::view::fit::{FitContent, LineClamp, Sizing};
use proseframe::view::test_host::TestHost;

let mut note = Document::in_memory();
note.insert(1, "A note long enough to wrap onto several lines at three hundred pixels wide, and then some.").unwrap();
let mut host = TestHost::new(note);
let clamp = LineClamp::new(2).trailing_room(70.0);
host.set_sizing(Sizing::FitContent(FitContent::new().line_clamp(clamp)));
let fitted = host.measure(300.0);
assert!(fitted.truncated); // there was more than two lines
let last = fitted.last_line.unwrap(); // where "Show more" goes
assert!(last.end_x <= 300.0 - TestHost::typography().padding - 70.0);
# }
```

`Fitted::truncated` says whether to show the control, and `Fitted::last_line` where its line is, in the view's own coordinates. A right-to-left paragraph's line is cut on its left: `LineBox::rtl` says so, and the control goes to the left of `end_x`. To show the whole note, drop the clamp. To ease it open or closed, set `LineClamp::transition` for the frames in between: the view is then as tall as its whole content, for the host to clip as it reveals, and draws the ellipsis, the rest of the cut line and the lines after at the opacities given. Lift the clamp while the note is edited; it only draws.

## Follow the height

In a GPUI layout, the view's element requests its measured height when the frame gives it a width. The egui widget allocates that height when drawn. A host that places things itself subscribes to `EditorEvent::HeightChanged`, once per change, padding included. `measure` on the view or widget returns the height at a width before anything is on screen.

## Keep the caret in view

Below its maximum a fitted view does not scroll, so in a scrolling column the caret can leave the window. The view announces `EditorEvent::Reveal` with the rectangle to bring into view, in its own coordinates, and the host moves its scroller:

```rust,ignore
let EditorEvent::Reveal(rect) = event else {
    return;
};
```

During a drag past the visible edge, the view asks for a scroll each frame instead, with `EditorEvent::AutoscrollRequested { dy }`. Handle it too, or a selection cannot be dragged past the edge of the window. The steps are already timed, so scroll by all of `dy` at once, with no animation of your own. To ease them, [give the view an easing](style.md#scrolling-during-a-drag).

On egui the widget passes both to the enclosing scroll area itself.

## Submit on Enter

A chat input sends on Enter and starts a new line on Shift+Enter. An extension sees the key before the keymap does, so it takes Enter and passes the rest:

```rust,ignore
impl Extension for SubmitOnEnter {
    fn key_down(&mut self, key: &Keystroke, host: &mut Host<'_>) -> Handled {
        if *key != Keystroke::parse("enter").unwrap() || host.read().is_composing() {
            return Handled::Pass;
        }
```

Pass Enter through while an input method is composing. It uses the key to confirm the composition.

## Short documents only

A fitted view shapes every block before its first frame and keeps it shaped, because the height cannot be exact otherwise. Long documents still render correctly, but shaping all their text delays the first frame. Instead, use a filling view for long documents.

## See also

- [Fitting content](../concepts/view-and-front-ends.md#fitting-content)
- [Hide text and fold sections](hide-text.md)
- [Add Proseframe to a GPUI app](../getting-started/gpui.md)
