# The editor, selection and commands

The **editor** wraps a document and handles the act of editing it: where the caret or selection is, what typing does, keyboard shortcuts, commands like bolding text, and what copying and pasting do to the content. It knows nothing about how the document looks. Layout and pixels belong to [the view](view-and-front-ends.md).

This page is for anyone who drives the editor from code: a toolbar, a menu, a test, a custom shortcut. All of them do the same thing. They run a command and look at what came back.

## The editor

An [`Editor`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Editor.html) holds one [document](documents.md) and the state of editing it. You make one from a document and a configuration that says what this editing area allows. `SurfaceConfig::rich_text()` allows everything.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::model::Document;

let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.execute(Command::InsertText("Meeting notes".into())).unwrap();
assert_eq!(editor.document().block_text(0).as_deref(), Some("Meeting notes"));
```

A fresh document is one empty paragraph with the caret in it. `document()` reads the document, `selection()` reads the selection, and `config()` reads the configuration. With the `automerge` feature on, `Editor::new(config)` makes the document on the Automerge store for you.

In an app you seldom build an editor by hand. The GPUI view and the egui widget each own one, and both hand it to you (through `editor()` on the view and the `editor` field on the widget) so your toolbar can ask it questions and run commands on it.

## Commands and outcomes

Everything you ask the editor to do is a **command**. Typing is `InsertText`, Enter is `SplitBlock`, the Bold button is `ToggleFormat`, and Cmd-Z is `Undo`. [`Command`](https://docs.rs/proseframe/latest/proseframe/engine/enum.Command.html) is one enum with a variant for each, `execute` runs one, and [Commands](../reference/commands.md) lists them all.

`execute` returns a `Result<Outcome>`, and one of three things comes back:

- **Applied.** The command ran. The [`Outcome`](https://docs.rs/proseframe/latest/proseframe/engine/enum.Outcome.html) carries what the view needs to catch up: which parts of the document changed, whether the selection moved, and a position to scroll into view. `Copy` and `Cut` also carry the clipboard payload.
- **Rejected.** The command made sense but can't run here and now, and a [`Rejection`](https://docs.rs/proseframe/latest/proseframe/engine/enum.Rejection.html) says why: `NothingToUndo`, `FormattingDisabled`, `NotInTable`. Nothing changed.
- **An error.** Something went wrong in the document or its store, which is rare and has nothing to do with what the user asked for. The editor rolls back whatever the command had done so far, so the document stays consistent.

A rejection is not an error. "Undo, with nothing to undo" is an ordinary question with an ordinary answer, the same answer a disabled menu item gives. Your code decides how much to care: a toolbar can ignore it, and a test can assert on it.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
# use proseframe::model::Document;
let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());

// Nothing has happened yet, so there is nothing to undo.
let outcome = editor.execute(Command::Undo).unwrap();
assert_eq!(outcome, Outcome::Rejected(Rejection::NothingToUndo));

editor.execute(Command::InsertText("Book the ferry".into())).unwrap();
let outcome = editor.execute(Command::Undo).unwrap();
assert!(outcome.is_applied());
assert_eq!(editor.document().block_text(0).as_deref(), Some(""));
```

`Outcome` has one more variant, `Forward`, which only turns up when an editor is bound to a text field of another document and passes its undo to that document. If you match on an outcome, name it and move on.

## Can and active

A toolbar asks the editor two questions on every redraw: can this button's command run right now, and is its formatting on?

`can` answers the first. It makes the decision `execute` would make, without changing anything, so a button grayed out by `can` is one whose command `execute` would reject. Undo with an empty history, a table command outside a table, and Bold on a surface with formatting off all answer `false`.

`is_mark_active` and `is_block_active` answer the second. `is_mark_active` takes the mark the button toggles. `is_block_active` takes the same `Block` value you'd pass to `ToggleBlockType`, attributes included, so a Heading 2 button and a Heading 3 button can each show their own state. `active_marks` returns every mark that is active, for a toolbar that updates all its buttons at once.

There is one surprise worth knowing. Over text that is partly bold, bold is not active, even when the selection ends inside the bold part. Pressing Bold then makes all of it bold. The button and the command use the same rule, so what the button shows and what pressing it does never disagree.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, SurfaceConfig};
# use proseframe::model::{Document, Mark, builtin};
let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.execute(Command::InsertText("Pack the tent".into())).unwrap();
let bold = Mark::flag(builtin::BOLD);

// Select "Pack" and make it bold.
editor.execute(Command::MoveTo { pos: 1, extend: false }).unwrap();
editor.execute(Command::MoveTo { pos: 5, extend: true }).unwrap();
editor.execute(Command::ToggleFormat(bold.clone())).unwrap();

// Over the whole sentence, bold is off, and pressing Bold bolds all of it.
editor.execute(Command::SelectAll).unwrap();
assert!(!editor.is_mark_active(&bold));
editor.execute(Command::ToggleFormat(bold.clone())).unwrap();
assert!(editor.is_mark_active(&bold));
```

[Build a toolbar](../how-to/build-a-toolbar.md) puts these calls together with headings, lists and links.

## Selection kinds

Most of the time the selection is a caret or a range of text. Both are `Selection::Text`, with an **anchor** where the selection started and a **head** at the end that moves. When the two coincide, it's a caret. Positions are code point indices into the document with block markers counted, as [Documents and positions](documents.md) explains. Position 0 is the first block's marker, so the first place a caret can stand is 1.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Selection, SurfaceConfig};
# use proseframe::model::Document;
let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.execute(Command::InsertText("Pack the tent".into())).unwrap();
assert_eq!(editor.selection(), Selection::caret(14));

// Select "tent" from its end, as Shift-Left would.
editor.set_selection(Selection::new(14, 10)).unwrap();
assert!(editor.selection().is_backward());
assert_eq!(editor.document().text_range(editor.selection().range()), "tent");
```

Not everything you can select is text, so [`Selection`](https://docs.rs/proseframe/latest/proseframe/engine/enum.Selection.html) has four more kinds:

- `Node` is one selected thing that isn't text: an image, a horizontal rule, a mention.
- `Cells` is a rectangle of table cells, what a drag across a table makes. [Cell selection](tables.md#cell-selection) has the details.
- `All` is the whole document, what Select All gives you.
- `Gap` is a caret standing between two blocks where there is no text to stand in, such as between two images, or after a table that ends the document.

If you know ProseMirror, these are `TextSelection`, `NodeSelection`, `CellSelection`, `AllSelection` and `GapCursor`, and they behave the same way. Whatever the kind, `range()`, `anchor()` and `head()` answer, so code that only needs positions doesn't have to know which kind it holds. `is_collapsed()` is true only for a caret.

The view moves the selection from clicks and drags, and you can too, with `set_selection` or `Command::MoveTo`. The editor also records the selection in the document after each command, which is why undo puts the caret back where it was.

## Stored marks

Press Bold with nothing selected and no text changes. The editor remembers that bold is on, the next thing you type comes out bold, and `is_mark_active` already reports bold so the button lights up. Move the caret before typing, and the editor forgets it. That remembered formatting is the editor's **stored marks**.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Direction, Editor, MoveUnit, SurfaceConfig};
# use proseframe::model::{Document, Mark, builtin};
let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
let bold = Mark::flag(builtin::BOLD);

// Bold at a caret changes no text, but the next typed text carries it.
editor.execute(Command::ToggleFormat(bold.clone())).unwrap();
assert!(editor.is_mark_active(&bold));
editor.execute(Command::InsertText("Agenda".into())).unwrap();
assert!(editor.document().marks_at(1).contains(&bold));

// Turning bold off at the caret is stored the same way.
editor.execute(Command::ToggleFormat(bold.clone())).unwrap();
assert!(!editor.is_mark_active(&bold));

// Moving the caret forgets it. Back inside the bold word, bold is on again.
let back = Command::MoveBy { unit: MoveUnit::Grapheme, direction: Direction::Backward, extend: false };
editor.execute(back).unwrap();
assert!(editor.is_mark_active(&bold));
```

You rarely need to read the stored marks yourself, because `is_mark_active` and `active_marks` take them into account. `stored_marks()` is there if you do.

## Surface configuration

A **surface** is one editing area, and a [`SurfaceConfig`](https://docs.rs/proseframe/latest/proseframe/engine/struct.SurfaceConfig.html) says what it allows. The same editor drives a full document, a title field and a comment box. They differ only in configuration.

`SurfaceConfig::rich_text()` turns everything on: every block type in the built-in schema, formatting, the typing shortcuts, inline atoms and tables. The builder methods each narrow one switch.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
# use proseframe::model::{Document, Mark, builtin};
// A comment box: paragraphs only, plain text, no tables.
let config = SurfaceConfig::rich_text()
    .blocks([builtin::PARAGRAPH])
    .formatting(false)
    .tables(false);
let mut editor = Editor::with_document(Document::in_memory(), config);
editor.execute(Command::InsertText("Looks good to me.".into())).unwrap();
editor.execute(Command::SelectAll).unwrap();

let bold = Command::ToggleFormat(Mark::flag(builtin::BOLD));
assert!(!editor.can(&bold));
assert_eq!(editor.execute(bold).unwrap(), Outcome::Rejected(Rejection::FormattingDisabled));
```

Narrowing a surface is all a toolbar needs to gray out by itself: `can` answers `false` for anything the surface doesn't allow, and `execute` rejects it with `FormattingDisabled`, `TablesDisabled` or `BlockTypeNotAllowed`. Content the surface wouldn't create is still left alone when it's already there. A comment box over a document that holds a heading lets you type in the heading and press Enter at its end, but nothing in that box makes a new one.

Two things `rich_text()` doesn't do for you. Annotation kinds, such as comments or suggestions, are off until you name the ones a surface takes with `annotations`, because your schema declares them for purposes only your app knows ([Inline atoms, block atoms and annotations](atoms-and-annotations.md)). And a surface over a schema of your own lists its block types with `SurfaceConfig::every_block_of(&schema)`, since `rich_text()` only knows the built-in ones.

## Keystrokes and the keymap

The front-end adapters turn key events into [`Keystroke`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Keystroke.html)s and pass them to `handle_key`. You call it yourself in a test, or in a front-end adapter of your own. `handle_key` looks the keystroke up in the surface's keymap and runs the command it finds. An unbound printable key inserts its character, and any other unbound key is rejected with `Rejection::Unbound`.

A keystroke is written the way you'd say it: `"mod-b"`, `"shift-enter"`, `"alt-backspace"`. `mod` means Cmd on a Mac and Ctrl elsewhere, so `Keystroke::parse_for` takes the platform to resolve it. The [`Keymap`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Keymap.html) starts as `Keymap::defaults` for the current platform, and [Keyboard shortcuts and input rules](../reference/keymap-and-input-rules.md) lists every default binding. `bind_str` adds or replaces one.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Keystroke, Platform, SurfaceConfig};
# use proseframe::model::{Document, Mark, builtin};
let config = SurfaceConfig::rich_text_for(Platform::Mac);
let mut editor = Editor::with_document(Document::in_memory(), config);
editor.execute(Command::InsertText("Trip plan".into())).unwrap();
editor.execute(Command::SelectAll).unwrap();

// Cmd-B is bold by default.
let key = Keystroke::parse_for("mod-b", Platform::Mac).unwrap();
editor.handle_key(&key).unwrap();
assert!(editor.is_mark_active(&Mark::flag(builtin::BOLD)));

// Your own shortcut goes into the same keymap.
editor.config_mut().keymap.bind_str("mod-shift-x", Command::ClearFormatting);
let key = Keystroke::parse_for("mod-shift-x", Platform::Mac).unwrap();
editor.handle_key(&key).unwrap();
assert!(!editor.is_mark_active(&Mark::flag(builtin::BOLD)));
```

A keymap is a stack of layers, which matters when a mode or a plugin wants its own bindings for a while. `push_layer` starts a layer whose bindings override the ones beneath it, and `pop_layer` takes it off again, so everything underneath comes back exactly as it was.

Up, Down, Page Up, Page Down, Home and End aren't in the keymap. They depend on where lines wrap, so the view handles them and tells the editor the resulting position through `Command::MoveTo`. Inside a table, Tab and Shift-Tab move between cells instead of indenting.

## Input rules

An **input rule** rewrites text as you type it. `# ` at the start of a paragraph turns it into a heading, `- ` starts a bullet list, and `**bold**` comes out bold with the stars gone. These are the Markdown-style shortcuts people expect from a writing app, and `rich_text()` has them on. Pressing Backspace right after a rule fires takes the rewrite back and leaves what you typed.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, SurfaceConfig};
# use proseframe::model::{Document, builtin};
let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
for c in "# ".chars() {
    editor.execute(Command::InsertText(c.to_string())).unwrap();
}
let first = editor.document().blocks().next().unwrap();
assert_eq!(first.block.type_name, builtin::HEADING);
```

Rules only fire on single typed characters, so inserting `"# "` as one string wouldn't trigger one, and they never fire inside a code block or next to inline code. The default set is TipTap's StarterKit, listed in [Keyboard shortcuts and input rules](../reference/keymap-and-input-rules.md#input-rules). Curly quotes, dashes and the ellipsis are a separate set you turn on with `editor.input_rules_mut().add_typography()`. `input_rules(false)` on the surface turns them all off, which is what a field that takes text exactly as typed wants. Pasted text gets the same treatment from a smaller set of rules, so `**bold**` pasted as plain text also comes out bold.

To add a rule of your own, see [Add a mark, a shortcut, an input rule and a command](../how-to/formatting-and-shortcuts.md#add-an-input-rule).

## Engine plugins

An [`EnginePlugin`](https://docs.rs/proseframe/latest/proseframe/engine/plugin/trait.EnginePlugin.html) is your app's rules layered onto the editor. It sees every command before it runs and can let it pass, replace it with another command, or refuse it with a reason of its own. It sees the outcome afterward, and it can rewrite what copy produces and what paste receives. This one refuses any link that doesn't use https.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::plugin::{EnginePlugin, Interception};
# use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
# use proseframe::model::Document;
struct HttpsOnly;

impl EnginePlugin for HttpsOnly {
    fn name(&self) -> &str { "https-only" }

    fn before_command(&mut self, cmd: &Command, _editor: &Editor) -> Interception {
        match cmd {
            Command::SetLink { href } if !href.starts_with("https://") => {
                Interception::Reject(Rejection::Plugin("links must use https".into()))
            }
            _ => Interception::Pass,
        }
    }
}

let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.add_plugin(Box::new(HttpsOnly)).unwrap();
editor.execute(Command::InsertText("the venue".into())).unwrap();
editor.execute(Command::SelectAll).unwrap();
let link = Command::SetLink { href: "http://example.com".into() };
assert_eq!(editor.execute(link).unwrap(), Outcome::Rejected(Rejection::Plugin("links must use https".into())));
```

A few things to know before you write one.

- **Hooks read, handlers write.** A hook gets a shared `&Editor`, so it can read the document and the selection but not edit them. A plugin that wants to do something registers a handler with `register_command` and replaces the incoming command with a `Command::Custom` naming it.
- **Hooks see commands, not everything.** They see what goes through `execute`, which is every command and keystroke. They don't see a selection the view sets from a click, or a merge from another copy of the document. A plugin that must never be bypassed watches `after_command` and repairs, rather than vetoing.
- **Compositions have hooks of their own.** An input method's composition isn't a command (on macOS, typing an accented letter with a dead key is one, and so is every word from a Chinese or Japanese input method). `before_composition` can refuse one before anything is written. `on_composition_commit` gets the range the committed text holds and can answer a command, which runs in the composition's undo step, so one undo takes back the text and your plugin's work. If that command is refused, the whole composition is rolled back. `after_composition` tells you whether the text stayed.
- **`can` skips plugins.** A button whose command a plugin would refuse still looks enabled.

[Add a mark, a shortcut, an input rule and a command](../how-to/formatting-and-shortcuts.md#intercept-commands-with-a-plugin) builds a plugin that also registers a command and transforms pastes.

## Where to go next

[Undo, history and merging](undo-and-merging.md) explains what one command is in the undo history and what happens when two copies of a document meet. For the full lists, [Commands](../reference/commands.md) has every command with its rejections, and [Keyboard shortcuts and input rules](../reference/keymap-and-input-rules.md) has every default binding and rule.
