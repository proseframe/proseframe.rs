# Add Proseframe to an egui app

Add an editor to your egui app so you can type, format and save a document.

## Experimental

The egui adapter is experimental. The core team does not actively develop it, and contributors are welcome to take it on. It covers typing, selection, tables, the clipboard, input methods and screen readers. The example builds an app that opens a saved note, draws the widget every frame, saves on every change, and has a Bold button.

## Which egui are you using

Proseframe works with any egui 0.36 release. Add these dependencies.

```toml
# Cargo.toml
[dependencies]
eframe = "0.36"
egui = "0.36"
proseframe = { version = "0.2", features = ["egui", "automerge"] }
```

An app on another egui line gets two egui crates, and the widget's `ui` call does not type-check against the other `Ui`. Instead, move the app to 0.36. This complete app saves to `trip-notes.automerge`.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# fn main() { #[cfg(all(feature = "egui", feature = "automerge"))] {
// src/main.rs
use proseframe::egui::EditorWidget;
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::model::{Document, Mark, builtin};
use proseframe::view::theme::Theme;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions::default();
    eframe::run_native("Trip notes", options, Box::new(|_| Ok(Box::new(NotesApp::new()))))
}

struct NotesApp {
    widget: EditorWidget,
}

impl NotesApp {
    fn new() -> NotesApp {
        let document = match std::fs::read("trip-notes.automerge") {
            Ok(bytes) => Document::load(&bytes).expect("a note this program saved"),
            Err(_) => Document::new(),
        };
        let editor = Editor::with_document(document, SurfaceConfig::rich_text());
        NotesApp { widget: EditorWidget::from_editor(editor) }
    }
}

impl eframe::App for NotesApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // egui does not tell the editor about a scheme change, so follow it here.
        let dark = ui.visuals().dark_mode;
        self.widget.style_mut().set_theme(if dark { Theme::dark() } else { Theme::light() });
        ui.horizontal(|ui| {
            let bold = Mark::flag(builtin::BOLD);
            let is_on = self.widget.editor().is_mark_active(&bold);
            let is_enabled = self.widget.editor().can(&Command::ToggleFormat(bold.clone()));
            if ui.add_enabled(is_enabled, egui::Button::new("Bold").selected(is_on)).clicked() {
                self.widget.execute(Command::ToggleFormat(bold)).ok();
            }
        });
        if self.widget.ui(ui).changed() {
            let bytes = self.widget.editor_mut().document_mut().save().expect("the Automerge store saves");
            std::fs::write("trip-notes.automerge", bytes).ok();
        }
    }
}
# } }
```

## Create or open a document

The app opens the note it saved last time, or starts empty. Imports omitted; this and the later samples are lines of the file above.

```rust,ignore
let document = match std::fs::read("trip-notes.automerge") {
    Ok(bytes) => Document::load(&bytes).expect("a note this program saved"),
    Err(_) => Document::new(),
};
```

Both constructors put the document on Automerge, the [store](../concepts/stores.md) the `automerge` feature turns on, which saves, loads and merges. `Document::in_memory()` cannot save; use it for text that is thrown away. `load` refuses bytes that are not a saved document.

## Create the editor widget

Create the editor and keep its [`EditorWidget`](https://docs.rs/proseframe/latest/proseframe/egui/struct.EditorWidget.html) in your app state.

```rust,ignore
let editor = Editor::with_document(document, SurfaceConfig::rich_text());
NotesApp { widget: EditorWidget::from_editor(editor) }
```

`SurfaceConfig::rich_text()` allows everything the built-in schema has; a comment box [narrows it](../concepts/editor-and-commands.md#surface-configuration). egui redraws everything every frame, but the editor keeps its document, caret and undo history between frames, so the widget lives in your app state. After this step nothing is on screen yet.

## Put it in your layout

Draw the widget every frame, wherever the editor goes:

```rust,ignore
if self.widget.ui(ui).changed() {
    let bytes = self.widget.editor_mut().document_mut().save().expect("the Automerge store saves");
    std::fs::write("trip-notes.automerge", bytes).ok();
}
```

The widget takes focus the first time it is drawn, so the window can be typed in without a click; set its `autofocus` field to false to leave focus where it is. The text is set in Noto Serif, which the crate embeds, because egui cannot use the system's fonts; code is set in egui's bundled monospace face. After this step you can type, select, undo, use the formatting shortcuts, and copy and paste. egui's clipboard carries plain text only, so a paste loses its formatting even when the text came from this widget. Instead, format after pasting with the commands below.

## Save the document

Borrow the document from the widget to save it.

```rust,ignore
let bytes = self.widget.editor_mut().document_mut().save().expect("the Automerge store saves");
```

`save` returns the whole document as bytes or a store error. `Document::load` opens those bytes again. The undo history is not saved. The response from `ui` is `changed()` on a frame in which the document changed, and never for a caret that only moved, for focus, scrolling or a theme change, so the app saves inside that `if`.

## Add a toolbar

Use the editor's queries for the button's active and enabled states.

```rust,ignore
let is_on = self.widget.editor().is_mark_active(&bold);
let is_enabled = self.widget.editor().can(&Command::ToggleFormat(bold.clone()));
if ui.add_enabled(is_enabled, egui::Button::new("Bold").selected(is_on)).clicked() {
    self.widget.execute(Command::ToggleFormat(bold)).ok();
}
```

Run the command through the widget. Its `execute` method updates the layout and requests a frame; calling the editor directly bypasses that work. Headings, lists, links and tables work the same way; [Build a toolbar](../how-to/build-a-toolbar.md) covers link prompts and disabled buttons, and [Commands](../reference/commands.md) lists every command.

## Make it yours

`style_mut().set_theme` on the widget sets the colors; egui does not announce a scheme change, so the file reads `ui.visuals().dark_mode` each frame. `EditorWidget::with_typography` at creation, or `set_typography` later, sets sizes and spacing. The text family cannot be chosen yet. The egui adapter uses its embedded Noto Serif regardless of the families named in `Typography`. `doc.set_access(Access::ReadOnly)` shows the document without a caret and refuses every edit; moving, selecting and copying still work. The `a11y_label` field is what a screen reader calls the editor, "Document" unless you change it. [Style the editor](../how-to/style.md) has the details.

Run the app, type a sentence, select it and press Bold. Quit and reopen the app. The sentence is still bold.

## See also

- [Getting started](README.md)
- [Build a toolbar](../how-to/build-a-toolbar.md)
- [Save, load and merge documents](../how-to/save-load-and-merge.md)
- [Style the editor](../how-to/style.md)
- [Write a front-end adapter](../integrations/write-a-front-end.md)
