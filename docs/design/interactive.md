# A view that is only drawn

Meaning's case: the excerpt cards in the inspector draw their quotation with Proseframe, for its
hyphenation, pretty rows and right-to-left text. A card is chosen by a click anywhere on it and
shows a pointing hand. A view over the quotation would take the press (it starts a selection and
stops the event), take focus from the list, and show its own arrow or I-beam.

## What it is

| Item | What |
| --- | --- |
| `gpui::ViewStyleMut::set_interactive(&mut self, on: bool)` | on by default. Off: the view registers no mouse, wheel or key listener, sets no cursor and tracks no focus handle |

The user guide is the "Put it in your layout" section of
[`crates/proseframe/docs/getting-started/gpui.md`](../../crates/proseframe/docs/getting-started/gpui.md).

Focus goes with the pointer because GPUI focuses any element that tracks a focus handle when it is
pressed, and then stops its ancestors from taking focus (`Interactivity::paint_mouse_listeners`
in GPUI's `div.rs`). A view that kept its focus handle would still take focus from its host on a
click. Assistive technology still reads the view: its node, role and text runs are unchanged.

Tested in `tests/gpui_front_end/input.rs`: a click on a view that is not interactive reaches the
host's click handler and leaves the view unfocused; on an interactive view it focuses the view
and the host sees no click.

## What it costs the adapters

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none |
| Shapers | none |
| GPUI fork | none |
| GPUI front end | a flag read in `EditorView::render` (`gpui/view.rs`, the root's listeners, cursor and focus) and in `EditorElement::paint` (the wheel and move listeners) |
| egui front end | none: not offered there; the egui widget is placed by its host's `Ui`, which already decides what a click hits |
| Cosmic renderer | none |
