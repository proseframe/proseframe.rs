# Keyboard shortcuts and input rules

Find the default keyboard shortcuts and typing rules for Mac, Windows and Linux.

The engine's [`Keymap`](https://docs.rs/proseframe/latest/proseframe/engine/struct.Keymap.html) binds keystrokes to commands, and its input rules rewrite text as you type it; see [Keystrokes and the keymap](../concepts/editor-and-commands.md#keystrokes-and-the-keymap). The command each row names is described in [Commands](commands.md).

## Default keymap

The table was generated from `Keymap::defaults(Platform::Mac)` and `Keymap::defaults(Platform::Windows)` through `Keymap::bindings`, with one row per command and the keys that reach it. `Keymap::defaults(Platform::Linux)` is the same keymap as Windows. This doctest asserts the counts, so the page fails when a binding or a rule is added or removed.

```rust
// src/keymap_and_input_rules.rs
use proseframe::engine::{Keymap, Platform, input_rules::InputRules};
# let defaults = InputRules::defaults();
# assert_eq!(defaults.names(), ["strike", "ordered-list", "italic-star", "italic-underscore", "horizontal-rule", "heading", "code-block-backtick", "code-block-tilde", "code", "bullet-list", "blockquote", "bold-star", "bold-underscore"]);
# let typography: Vec<_> = InputRules::typography().iter().map(|r| r.name().to_owned()).collect();
# assert_eq!(typography, ["smart-double-quote", "smart-single-quote", "em-dash", "em-dash-after-en", "en-dash", "ellipsis"]);
let (mac, other) = (Keymap::defaults(Platform::Mac), Keymap::defaults(Platform::Windows));
assert_eq!((mac.bindings().len(), other.bindings().len()), (59, 58));
assert_eq!(other.bindings(), Keymap::defaults(Platform::Linux).bindings());
assert_eq!((InputRules::defaults().len(), InputRules::typography().len()), (13, 6));
```

| Action | Mac | Windows and Linux |
|---|---|---|
| Delete the previous character | Backspace, Shift-Backspace | Backspace, Shift-Backspace |
| Delete the previous word | Alt-Backspace | Ctrl-Backspace |
| Delete the next character | Delete | Delete |
| Delete the next word | Alt-Delete | Ctrl-Delete |
| Split the block | Enter | Enter |
| Insert a line break | Shift-Enter, Cmd-Enter | Shift-Enter, Ctrl-Enter |
| Leave a code block upward or downward | Up, Down | Up, Down |
| Indent a list item, or go to the next cell in a table | Tab | Tab |
| Lift out of a list or a quote, or go to the previous cell | Shift-Tab | Shift-Tab |
| Toggle bold | Cmd-B | Ctrl-B |
| Toggle italic | Cmd-I | Ctrl-I |
| Toggle underline | Cmd-U | Ctrl-U |
| Toggle strikethrough | Cmd-Shift-X | Ctrl-Shift-X |
| Toggle inline code | Cmd-E | Ctrl-E |
| Toggle superscript | Cmd-Shift-= | Ctrl-Shift-= |
| Toggle subscript | Cmd-= | Ctrl-= |
| Toggle small capitals | Cmd-Shift-K | Ctrl-Shift-K |
| Clear formatting | Cmd-\ | Ctrl-\ |
| Toggle a link | Cmd-K | Ctrl-K |
| Paragraph | Cmd-Alt-0 | Ctrl-Alt-0 |
| Heading 1 to 6 | Cmd-Alt-1 to Cmd-Alt-6 | Ctrl-Alt-1 to Ctrl-Alt-6 |
| Toggle a bullet list | Cmd-Shift-8 | Ctrl-Shift-8 |
| Toggle an ordered list | Cmd-Shift-7 | Ctrl-Shift-7 |
| Toggle a quote | Cmd-Shift-9, Cmd-Shift-B, Cmd-> | Ctrl-Shift-9, Ctrl-Shift-B, Ctrl-> |
| Toggle a code block | Cmd-Alt-C, Cmd-` | Ctrl-Alt-C, Ctrl-` |
| Undo | Cmd-Z | Ctrl-Z |
| Redo | Cmd-Shift-Z | Ctrl-Shift-Z, Ctrl-Y |
| Select all | Cmd-A | Ctrl-A |
| Copy | Cmd-C | Ctrl-C |
| Cut | Cmd-X | Ctrl-X |
| Move by a character | Left, Right | Left, Right |
| Extend by a character | Shift-Left, Shift-Right | Shift-Left, Shift-Right |
| Move by a word | Alt-Left, Alt-Right | Ctrl-Left, Ctrl-Right |
| Extend by a word | Alt-Shift-Left, Alt-Shift-Right | Ctrl-Shift-Left, Ctrl-Shift-Right |
| Move by a block | Alt-Up, Alt-Down | Ctrl-Up, Ctrl-Down |
| Extend by a block | Alt-Shift-Up, Alt-Shift-Down | Ctrl-Shift-Up, Ctrl-Shift-Down |
| Move to the start or end of the document | Cmd-Up, Cmd-Down | Ctrl-Home, Ctrl-End |
| Extend to the start or end of the document | Cmd-Shift-Up, Cmd-Shift-Down | Ctrl-Shift-Home, Ctrl-Shift-End |
| Caret to the start of the text block | Ctrl-A | none |
| Caret to the end of the text block | Ctrl-E | none |

Alignment and text direction have no default key: bind `Command::SetAlignment` and `Command::SetTextDirection` to the keys your app uses.

In [right-to-left text](../how-to/right-to-left-text.md#the-caret-clicks-and-selection) Left and Right move the caret on screen. The other keys above move through the text, with left and right read through the paragraph's direction: in a right-to-left paragraph Shift-Left extends forward and Alt-Left moves a word forward.

Paste is not in the keymap: the payload comes from the system clipboard, so the view handles Mod-V, and Mod-Shift-V pastes plain text.

## Keys the view handles

The view handles keys that need visual rows because the engine has no line geometry. The view handles Up, Down, Page Up, Page Down, Home and End, and on a Mac Cmd-Left and Cmd-Right for the row's edges (in a right-to-left paragraph Cmd-Right goes to the row's start), Cmd-Backspace, Cmd-Delete and Ctrl-K for deleting to the row's edge. Before it moves by a row, the view asks the engine's arrow handlers, which is how Up leaves a code block and the arrows step over a rule. A keystroke that types a character never goes through the keymap either; it arrives as text, so dead keys and input methods keep working.

## Input rules

The rules run when you type one character, in this order, and the first that changes anything wins. A mark rule fires on the closing delimiter, and its opening delimiter must follow a space or start the block; the inline code rule accepts anything but another backtick before its opening one. No rule fires inside a code block, beside inline code, or across an inline atom. A heading, list or quote rule does not fire inside a list item's own text, and no rule creates a block the surface does not allow. Backspace right after a rule fires takes the rule back and leaves what you typed.

| Rule | You type | Result |
|---|---|---|
| `strike` | `~~text~~` | strikethrough |
| `ordered-list` | `1. ` at the start of a block | an ordered list item |
| `italic-star` | `*text*` | italic |
| `italic-underscore` | `_text_` | italic |
| `horizontal-rule` | `---`, `___ ` or `*** ` alone in a block | a horizontal rule before the block |
| `heading` | `# ` to `###### ` | a heading of that level |
| `code-block-backtick` | ```` ``` ```` and a space, or ```` ```rust ```` and a space | a code block, with the lowercase word as its language |
| `code-block-tilde` | `~~~ ` | a code block |
| `code` | `` `text` `` | inline code |
| `bullet-list` | `- `, `+ ` or `* ` | a bullet list item |
| `blockquote` | `> ` | a quote |
| `bold-star` | `**text**` | bold |
| `bold-underscore` | `__text__` | bold |

The typography rules are not in the defaults, as TipTap's StarterKit does not include them. `InputRules::add_typography` adds them after the table above, so `---` is a rule before it is a dash.

| Rule | You type | Result |
|---|---|---|
| `smart-double-quote` | `"` | an opening quote after a space, a bracket or the block start, else a closing one |
| `smart-single-quote` | `'` | the same for single quotes |
| `em-dash` | `---` | an em dash |
| `em-dash-after-en` | an en dash then `-` | an em dash |
| `en-dash` | `--` | an en dash |
| `ellipsis` | `...` | an ellipsis |

## Paste rules

A paste rule rewrites pasted text the way an input rule rewrites typed text. Outside code blocks, paste rules rewrite every match in the pasted text: `~~text~~` becomes strikethrough, a plain URL becomes a link, `*text*` and `_text_` italic, `` `text` `` inline code, and `**text**` and `__text__` bold. The surface's `input_rules` switch gates them, and so does `formatting`, since a mark rule makes formatting.

## Changing the defaults

Replace the keymap with `SurfaceConfig::with_keymap`, starting from `Keymap::defaults` or `Keymap::empty`. `bind_str` adds a binding and `unbind_str` removes one, and a layer pushed with `push_layer` can be popped again to restore what it covered. For Tab that types a tab at a caret outside lists, as in a word processor, bind `tab` to `Command::IndentListItemOrInsertTab`: it still indents a list item, goes to the next cell in a table, and leaves a selected range alone. Edit the rules through `Editor::input_rules_mut`: `remove` takes a rule by its name from the table, `add` appends one, and `add_first` puts one ahead of the built-ins. [Add a mark, a shortcut, an input rule and a command](../how-to/formatting-and-shortcuts.md) walks through each.
