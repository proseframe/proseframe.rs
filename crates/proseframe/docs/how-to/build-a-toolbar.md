# Build a toolbar

Drive formatting buttons that show the right state and gray out when a command cannot run.

A toolbar button queries whether its mark is active and whether its command can run. It then runs that command when pressed. The program below drives a headless editor through a Bold button, a heading button and a Link button; the [GPUI](../getting-started/gpui.md#add-a-toolbar) and [egui](../getting-started/egui.md#add-a-toolbar) guides show the same calls in a window.

## What a button needs to know

A button needs its active and enabled states. Both come from the [`Editor`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Editor.html), which you reach through `editor()` on the GPUI view and the `editor` field on the egui widget. Query them on every redraw. They depend on the selection, whose movements have no event you can subscribe to.

## Read the state

`is_mark_active` reports whether a mark covers the selection, or, for a caret, whether typed text would carry it. `is_block_active` reports whether the selection's blocks are of a type, attributes included, so a level 2 heading button and a level 3 heading button differ. This program is also a test; the assertions are the states the buttons would show.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/build_a_toolbar.rs
use proseframe::engine::{Command, Editor, Outcome, Rejection, SurfaceConfig};
use proseframe::model::{Block, BlockType, Document, Mark, builtin};

let mut editor = Editor::with_document(Document::in_memory(), SurfaceConfig::rich_text());
editor.execute(Command::InsertText("Down by the river".into()))?;

// Bold, with the caret at the end of the text: off, and allowed.
let bold = Mark::flag(builtin::BOLD);
assert!(!editor.is_mark_active(&bold));
assert!(editor.can(&Command::ToggleFormat(bold.clone())));

// Link: grayed out until something is selected.
let link = Command::SetLink { href: "https://example.com".into() };
assert!(!editor.can(&link));
editor.execute(Command::SelectAll)?;
assert!(editor.can(&link));

// Pressing Bold, then Heading 2.
editor.execute(Command::ToggleFormat(bold.clone()))?;
let heading: Block = BlockType::Heading { level: 2 }.into();
editor.execute(Command::SetBlockType(heading.clone()))?;
assert!(editor.is_mark_active(&bold) && editor.is_block_active(&heading));

// Pressing Link with no address: the editor asks the app to prompt for one.
let pressed = editor.execute(Command::ToggleLink { href: String::new() })?;
assert_eq!(pressed, Outcome::Rejected(Rejection::NoLinkTarget));
# Ok::<(), proseframe::model::ModelError>(())
```

## Check what is possible

`can` shares its decision code with `execute`. When it returns false, the command would be rejected, so use it for the button's enabled state. The Link button queries `SetLink` with an address because `ToggleLink` without an address may need a prompt.

## Run the command

Run the command through the GPUI view or egui widget to update the layout. On GPUI, call `cx.notify()` afterward to redraw. A rejected command returns an `Outcome` and changes nothing.

## Headings, lists and links

A heading button runs `SetBlockType` with a `Block` carrying the level, or `ToggleBlockType` to go back to a paragraph on a second press. A list button runs `ToggleList` with the item type's name, such as `builtin::BULLET_ITEM`. The Link button runs `ToggleLink` with an empty address: a linked selection is unlinked, a selection that reads like a URL is linked to itself, and anything else returns `Rejection::NoLinkTarget`, which is your cue to prompt and run `SetLink`. The whole list is in [Commands](../reference/commands.md).

## Restrict what a surface allows

A comment box or note may allow fewer commands than a full document editor. Narrow the `SurfaceConfig` and the buttons gray out by themselves, because `can` returns false for a block type, a table or a mark the surface does not allow, and `execute` returns `BlockTypeNotAllowed`, `TablesDisabled` or `FormattingDisabled`. The note boxes example, `crates/proseframe-examples/examples/note_boxes.rs`, allows paragraphs and lists only:

```rust,ignore
fn note_surface() -> SurfaceConfig {
    SurfaceConfig::rich_text()
        .blocks([
            builtin::PARAGRAPH,
            builtin::BULLET_ITEM,
            builtin::ORDERED_ITEM,
        ])
        .tables(false)
}
```

## Test it without a window

The program under "Read the state" checks the button states without a front-end adapter. Put these assertions in a unit test and run it with `cargo test`. The test checks that the buttons enable, activate and request a link prompt at the expected selections.

## See also

- [Can and active](../concepts/editor-and-commands.md#can-and-active)
- [Commands](../reference/commands.md)
- [Keyboard shortcuts and input rules](../reference/keymap-and-input-rules.md)
