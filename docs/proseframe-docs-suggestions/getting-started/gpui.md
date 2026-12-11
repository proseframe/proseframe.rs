# Add Proseframe to a GPUI app

By following this example, you'll build a pane that opens a saved note, holds the view, focuses it, saves on every change, and has a Bold button using [`EditorView`](https://docs.rs/proseframe/latest/proseframe/gpui/struct.EditorView.html), a GPUI view over a Proseframe.

## Which GPUI are you using?

GPUI comes from two places, and Proseframe has a feature for each.

| Your app gets GPUI from | Turn on | Screen readers | Follows the system's reduced-motion setting |
|---|---|---|---|
| Zed's repository (recommended) | `gpui` | Yes | Yes |
| crates.io (GPUI 0.2) | `gpui-crates` | No | No |

GPUI 0.2 from crates.io has no accessibility tree and does not report the reduced-motion setting, so Proseframe cannot offer either there. Proseframe and your app must use the same GPUI package. Two copies produce incompatible view and window types.

For GPUI from Zed's repository, add Proseframe with `gpui` and one patch line that points its `gpui` dependency at your copy:

```toml
# Cargo.toml
[dependencies]
gpui = "0.2"
gpui_platform = { git = "https://github.com/zed-industries/zed", rev = "<the Zed commit your app uses>", features = ["font-kit"] }
proseframe = { version = "0.2", features = ["gpui"] }

[patch.crates-io]
gpui = { git = "https://github.com/zed-industries/zed", rev = "<the Zed commit your app uses>", version = "0.2" }
```

Keep `version = "0.2"` on the patch line. Zed's repository also holds a lint fixture named `gpui`. Without the version, Cargo finds two candidates. <- [Make this a tip aside or something. It's good to document but it breaks up the flow.]

For GPUI from crates.io, add these dependencies.

```toml
# Cargo.toml
[dependencies]
gpui = "0.2"
proseframe = { version = "0.2", features = ["gpui-crates"] }
```
## Adding a Proseframe view

Now that you've lined up Proseframe with your chosen version of GPUI, you're ready to add a Proseframe view to your app. The example below shows our recommended setup using GPUI from Zed's repository with comments in the two spots where the crates.io version diverges.

First, write `use` statements for GPUI and Proseframe and the `fn` to create a GPUI app.

```rust,no_run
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
```

Next, create a `struct` for the `EditorView`'s pane. The example calls it `NotesPane` but you can name it whatever you like.

```rust,no_run
struct NotesPane {
    editor_view: Entity<EditorView>,
}
```



```rust,no_run
impl NotesPane {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> NotesPane {
        let document = match std::fs::read("trip-notes.automerge") {
            Ok(bytes) => Document::load(&bytes).expect("a note this program saved"),
            Err(_) => Document::new(),
        };
        let editor = Editor::with_document(document, SurfaceConfig::rich_text());
        let editor_view = cx.new(|_| EditorView::new(editor));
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
        std::fs::write("trip-notes.automerge", bytes.expect("the default store saves")).ok();
    }
}
```



```rust,no_run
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
```

## Create or open a document

The pane opens the note it saved last time, or starts empty. Imports omitted; this and the later samples are lines of the file above.

```rust,ignore
let document = match std::fs::read("trip-notes.automerge") {
    Ok(bytes) => Document::load(&bytes).expect("a note this program saved"),
    Err(_) => Document::new(),
};
```

Both constructors put the document on Automerge, the default [store](../concepts/stores.md), which saves, loads and merges. `Document::in_memory()` cannot save. Instead, use it for temporary text. `load` refuses bytes that are not a saved document instead of panicking; the `expect` is for a file this program wrote itself.

## Create the editor view

Create the editor and place it in a GPUI entity.

```rust,ignore
let editor = Editor::with_document(document, SurfaceConfig::rich_text());
let editor_view = cx.new(|_| EditorView::new(editor));
```

`SurfaceConfig::rich_text()` allows everything the built-in schema has: every block type, every mark, tables and the typing shortcuts. A comment box or a title field [narrows it](../concepts/editor-and-commands.md#surface-configuration). The view owns the editor from here on; `editor()` reads it, and every change goes through the view so the layout follows.

## Put it in your layout

`EditorView` is an ordinary view, so it goes wherever a child can. The focus call puts the caret in the editor as soon as the window opens, and it is one of the two lines that differ:

```rust,ignore
// crates.io GPUI: window.focus(&editor_view.focus_handle(cx));
window.focus(&editor_view.focus_handle(cx), cx);
```

The view takes its text family from the element around it, as any GPUI text would, and uses the platform's monospace font for code. No font setup is required. After this step you can type, select, cut, copy, paste, undo, use the formatting shortcuts and move with the keyboard. Commands that take a [position](../concepts/documents.md#positions) use code point indices, with block markers counted.

## Save the document

Borrow the document through the view to save it.

```rust,ignore
let bytes = self.editor_view.update(cx, |view, _| view.with_document_mut(|doc| doc.save()));
```

`save` returns the whole document as bytes or a store error. `Document::load` opens those bytes again. The undo history is not saved.

The pane saves from its subscription to the view's events: `EditorEvent::Changed` arrives once per change to the document, from a keystroke, a paste, an undo or a command, and never for a selection that only moved, for focus, scrolling or styling. `Failed` carries an error from user input so you can log it or display it. `HeightChanged` and `Reveal` matter only to a view that [fits its content](../how-to/fit-to-content.md).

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

Customize the view through its theme, font and typography settings. `set_themes(light, dark)` gives it a color scheme for each window appearance. A font on the element around the view, such as `div().font_family("Georgia")`, reaches the text inside it. `EditorView::with_typography` at creation, or `set_typography` later, sets sizes and spacing. Naming font families in the typography stops the view from inheriting them. `set_editable(false)` shows the document without a caret and ignores typing. [Style the editor](../how-to/style.md) has the details.

Run the app, type a sentence, select it and press Bold. Quit and reopen the app. The sentence is still bold.

## See also

- [Getting started](README.md)
- [Build a toolbar](../how-to/build-a-toolbar.md)
- [Save, load and merge documents](../how-to/save-load-and-merge.md)
- [Style the editor](../how-to/style.md)
- [Commands](../reference/commands.md)
