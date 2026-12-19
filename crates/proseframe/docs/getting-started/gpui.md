# Add Proseframe to a GPUI app

Add an editor to your GPUI app so you can type, format and save a document.

[`EditorView`](https://docs.rs/proseframe/latest/proseframe/gpui/struct.EditorView.html) is a GPUI view over an editor with a document and selection. The example builds a pane that opens a saved note, holds the view, focuses it, saves on every change, and has a Bold button. Two lines differ between the two GPUIs, and the file marks both.

## Which GPUI are you using

GPUI comes from two places, and Proseframe has a feature for each.

| Your app gets GPUI from | Turn on | Screen readers | Follows the system's reduced-motion setting |
|---|---|---|---|
| Zed's repository | `gpui` | Yes | Yes |
| crates.io (GPUI 0.2) | `gpui-crates` | No | No |

GPUI 0.2 from crates.io has no accessibility tree and does not report the reduced-motion setting, so Proseframe cannot offer either there. Proseframe and your app must use the same GPUI package. Two copies produce incompatible view and window types, so the example does not compile.

For GPUI from Zed's repository, add Proseframe with `gpui` and `automerge` and one patch line that points its `gpui` dependency at your copy:

```toml
# Cargo.toml
[dependencies]
gpui = "0.2"
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "<the Zed commit your app uses>", features = ["font-kit"] }
proseframe = { version = "0.2", features = ["automerge", "gpui"] }

[patch.crates-io]
gpui = { git = "https://github.com/zed-industries/zed", rev = "<the Zed commit your app uses>", version = "0.2" }
```

Keep `version = "0.2"` on the patch line. Zed's repository also holds a lint fixture named `gpui`; without the version, Cargo finds two candidates. This guide was tested with Zed commit `0a514d7ef59c6357878a244fdf8365d03c504767`.

For GPUI from crates.io, add these dependencies.

```toml
# Cargo.toml
[dependencies]
gpui = "0.2"
proseframe = { version = "0.2", features = ["automerge", "gpui-crates"] }
```

Here is the whole file, written for GPUI from Zed's repository. The two comments give the crates.io form of the line under them; the pane saves to `trip-notes.automerge`.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# fn main() { #[cfg(all(feature = "gpui", feature = "automerge"))] {
// src/main.rs
use gpui::{App, Context, Entity, Focusable, Render, Window, WindowOptions, div, prelude::*};
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::gpui::{EditorEvent, EditorView};
use proseframe::model::{Document, Mark, builtin};

fn main() {
    // crates.io GPUI: gpui::Application::new().run(|cx: &mut App| {
    gpui_platform::application().run(|cx: &mut App| {
        let pane = |window: &mut Window, cx: &mut App| cx.new(|cx| NotesPane::new(window, cx));
        cx.open_window(WindowOptions::default(), pane).unwrap();
    });
}

struct NotesPane {
    editor_view: Entity<EditorView>,
}

impl NotesPane {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> NotesPane {
        let document = match std::fs::read("trip-notes.automerge") {
            Ok(bytes) => Document::load(&bytes).expect("a note this program saved"),
            Err(_) => Document::new(),
        };
        let editor = Editor::with_document(document, SurfaceConfig::rich_text());
        let editor_view = cx.new(|_| EditorView::from_editor(editor));
        // crates.io GPUI: window.focus(&editor_view.focus_handle(cx));
        window.focus(&editor_view.focus_handle(cx), cx);
        cx.subscribe(&editor_view, |this, _, event: &EditorEvent, cx| {
            if *event == EditorEvent::Changed {
                this.save(cx);
            }
        })
        .detach();
        NotesPane { editor_view }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let bytes = self.editor_view.update(cx, |view, _| view.with_document_mut(|doc| doc.save()));
        std::fs::write("trip-notes.automerge", bytes.expect("the Automerge store saves")).ok();
    }
}

impl Render for NotesPane {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bold = Mark::flag(builtin::BOLD);
        let editor = self.editor_view.read(cx).editor();
        let is_on = editor.is_mark_active(&bold);
        let is_enabled = editor.can(&Command::ToggleFormat(bold));
        let bold_button = div().id("bold").px_2().child(if is_on { "Bold: on" } else { "Bold" })
            .when(!is_enabled, |b| b.opacity(0.4))
            .on_click(cx.listener(|this, _, _, cx| this.editor_view.update(cx, |view, cx| {
                view.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD))).ok();
                cx.notify();
            })));
        div().size_full().flex().flex_col()
            .child(div().flex().p_2().child(bold_button))
            .child(div().flex_1().child(self.editor_view.clone()))
    }
}
# } }
```

## Create or open a document

The pane opens the note it saved last time, or starts empty. Imports omitted; this and the later samples are lines of the file above.

```rust,ignore
let document = match std::fs::read("trip-notes.automerge") {
    Ok(bytes) => Document::load(&bytes).expect("a note this program saved"),
    Err(_) => Document::new(),
};
```

Both constructors put the document on Automerge, the [store](../concepts/stores.md) the `automerge` feature turns on, which saves, loads and merges. `Document::in_memory()` cannot save. Instead, use it for temporary text. `load` refuses bytes that are not a saved document instead of panicking; the `expect` is for a file this program wrote itself.

## Create the editor view

Create the editor and place it in a GPUI entity.

```rust,ignore
let editor = Editor::with_document(document, SurfaceConfig::rich_text());
let editor_view = cx.new(|_| EditorView::from_editor(editor));
```

`SurfaceConfig::rich_text()` allows everything the built-in schema has: every block type, every mark, tables and the typing shortcuts. A comment box or a title field [narrows it](../concepts/editor-and-commands.md#surface-configuration). The view owns the editor from here on; `editor()` reads it, and every change goes through the view so the layout follows.

## Put it in your layout

`EditorView` is an ordinary view, so it goes wherever a child can. The focus call puts the caret in the editor as soon as the window opens, and it is one of the two lines that differ:

```rust,ignore
// crates.io GPUI: window.focus(&editor_view.focus_handle(cx));
window.focus(&editor_view.focus_handle(cx), cx);
```

The window's Tab order passes the view by unless you make it a stop: `editor_view.set_tab_stop(true)` puts it among your layout's other stops, where it is drawn.

Text you only show inside a control of your own, such as a quotation in a card that is chosen by a click, can be drawn without being interactive: `view.style_mut().set_interactive(false)` leaves presses, the pointer and the wheel to the elements around the view, and neither a press nor Tab focuses it. Assistive technology still reads it.

The view takes its text family from the element around it, as any GPUI text would, and uses the platform's monospace font for code. No font setup is required. After this step you can type, select, cut, copy, paste, undo, use the formatting shortcuts and move with the keyboard. Commands that take a [position](../concepts/documents.md#positions) use code point indices, with block markers counted.

## Save the document

Borrow the document through the view to save it.

```rust,ignore
let bytes = self.editor_view.update(cx, |view, _| view.with_document_mut(|doc| doc.save()));
```

`save` returns the whole document as bytes or a store error. `Document::load` opens those bytes again. The undo history is not saved.

The pane saves from its subscription to the view's events: `EditorEvent::Changed` arrives once per change to the document, from a keystroke, a paste, an undo or a command, and never for a selection that only moved, for focus, scrolling or styling. `Failed` carries an error from user input so you can log it or display it. `HeightChanged` and `Reveal` matter only to a view that [fits its content](../how-to/fit-to-content.md). The rest are for hosts that go further:

- `HeightChanged(height)` says the view's height changed while it fits its content, so a host that places what is around the view can move it.
- `SettledHeightChanged(height)`, with the `reflow` feature, says where the height will come to rest when hiding or showing text slides it, ahead of the `HeightChanged` of every frame on the way.
- `Reveal(bounds)` says what the host's scroller should bring into view, in the view's coordinates, since a view that fits its content does not scroll the caret itself.
- `AutoscrollRequested { dy }` asks the host's scroller to scroll by `dy` pixels, once a frame, while a drag is held at or past the visible edge of a view that fits its content.
- `FocusLeft` says an element hosted inside the view, such as a field in a card, took the keyboard; the selection is kept. `FocusReturned` says the view has the keyboard again.
- `ForwardUndo` and `ForwardRedo` say the user asked to undo or redo in a view bound to another editor's field. The outer editor runs it; the view did not.

## Add a toolbar

Use the editor's queries for the button's active and enabled states.

```rust,ignore
let is_on = editor.is_mark_active(&bold);
let is_enabled = editor.can(&Command::ToggleFormat(bold));
```

When the button is pressed, run the command through the view, then notify, so the next frame shows the change:

```rust,ignore
view.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD))).ok();
cx.notify();
```

A command the surface does not allow returns a rejection and changes nothing. The sample discards the result with `.ok()`. Headings, lists, links and tables work the same way; [Build a toolbar](../how-to/build-a-toolbar.md) covers link prompts and disabled buttons, and [Commands](../reference/commands.md) lists every command.

## Make it yours

Customize the view through its theme, font and typography settings. `set_themes(light, dark)` gives it a color scheme for each window appearance. A font on the element around the view, such as `div().font_family("Georgia")`, reaches the text inside it. `EditorView::with_typography` at creation, or `set_typography` later, sets sizes and spacing. Naming font families in the typography stops the view from inheriting them. `doc.set_access(Access::ReadOnly)` shows the document without a caret and refuses every edit; moving, selecting and copying still work. [Style the editor](../how-to/style.md) has the details.

Run the app, type a sentence, select it and press Bold. Quit and reopen the app. The sentence is still bold.

## See also

- [Getting started](README.md)
- [Build a toolbar](../how-to/build-a-toolbar.md)
- [Save, load and merge documents](../how-to/save-load-and-merge.md)
- [Style the editor](../how-to/style.md)
- [Commands](../reference/commands.md)
