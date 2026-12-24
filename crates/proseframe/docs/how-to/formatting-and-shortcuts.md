# Add a mark, a shortcut, an input rule and a command

Add a highlight mark, key binding, typing shortcut and custom command through the APIs the built-ins use.

Bold is four things: a [mark spec](../concepts/schema.md#mark-specs), a keymap binding, an input rule that reads `**text**` as it is typed, and a command. Declare your highlight mark in the schema and register its binding, rule and command on the editor. The steps below add each to one headless editor, then a [plugin](../concepts/editor-and-commands.md#plugins) refuses a command and rewrites pastes.

## Declare the mark

Add the mark to the built-in schema and toggle it over a selection. A flag mark stores `true`; `MarkSpec::with_attr` makes one that carries a value, as the link does.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/highlight.rs
use proseframe::engine::{Command, Editor, SurfaceConfig};
use proseframe::model::{Document, Mark, MarkSpec, Schema};

let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("highlight")).unwrap();
let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "Pack the tent.").unwrap();
let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
editor.execute(Command::MoveTo { pos: 15, extend: true }).unwrap();
editor.execute(Command::ToggleFormat(Mark::flag("highlight"))).unwrap();
assert!(editor.is_mark_active(&Mark::flag("highlight")));
```

The editor now toggles the mark, and a toolbar can query it with `is_mark_active`. The view has no built-in appearance for this mark. It draws the six built-in marks only. Instead, color the marked ranges from outside with the [text color hook](annotations-extension.md#color-text-from-outside), fed by an extension that reads the document's spans each frame.

## Bind a key

The keymap is a stack of layers, and bindings go into the top one. Push a layer for your feature so that popping it restores every default it covered. `mod` is Command on a Mac and Control elsewhere, so a keystroke with it is parsed for a platform. Imports omitted from here on.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, Editor, Keystroke, SurfaceConfig};
# use proseframe::model::{Document, Mark, MarkSpec, Schema};
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("highlight")).unwrap();
# let mut document = Document::in_memory_with_schema(schema);
# document.insert(1, "Pack the tent.").unwrap();
# let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
# editor.execute(Command::MoveTo { pos: 15, extend: true }).unwrap();
let keymap = &mut editor.config_mut().keymap;
keymap.push_layer("highlight");
keymap.bind_str("mod-shift-h", Command::ToggleFormat(Mark::flag("highlight")));
let key = Keystroke::parse_for("mod-shift-h", editor.config().keymap.platform()).unwrap();
editor.handle_key(&key).unwrap();
assert!(editor.is_mark_active(&Mark::flag("highlight")));
editor.config_mut().keymap.pop_layer();
```

The key now toggles the mark until the layer is popped. `unbind` in a layer shadows a default without touching it, and `handle_key` types any printable key no layer binds.

## Add an input rule

A mark rule fires on the closing delimiter, removes both delimiters, marks what was between them, and leaves the next character plain. Rules run from `InsertText` for one typed character, so the sample types one character at a time.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::input_rules::InputRule;
# use proseframe::engine::{Command, Editor, SurfaceConfig};
# use proseframe::model::{Document, Mark, MarkSpec, Schema};
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("highlight")).unwrap();
# let mut document = Document::in_memory_with_schema(schema);
# document.insert(1, "Pack the tent.").unwrap();
# let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
# editor.execute(Command::MoveTo { pos: 15, extend: false }).unwrap();
let rule = InputRule::mark("highlight", "==", Mark::flag("highlight"));
editor.input_rules_mut().add(rule);
for c in " ==Now==".chars() {
    editor.execute(Command::InsertText(c.to_string())).unwrap();
}
assert_eq!(editor.document().block_text(0).unwrap(), "Pack the tent. Now");
assert!(editor.document().spans().len() > 2, "the word carries the mark");
```

Typing `==Now==` after a space now leaves `Now` highlighted, and one Backspace right after the rule fires takes the rewrite back. Curly quotes and dashes are not in the defaults; `add_typography` on the same registry turns them on.

## Register a custom command

A handler registered under a name runs in the engine's own undo group with a mutable editor, and a `Command::Custom` naming it is plain data a keymap can bind. This one marks the selection with the mark the arguments name.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# use proseframe::engine::{Command, CommandArgs, CommandStep, Editor, Rejection, SurfaceConfig};
# use proseframe::model::{Document, Mark, MarkSpec, Schema};
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("highlight")).unwrap();
# let mut document = Document::in_memory_with_schema(schema);
# document.insert(1, "Pack the tent.").unwrap();
# let mut editor = Editor::with_document(document, SurfaceConfig::rich_text());
# editor.execute(Command::MoveTo { pos: 15, extend: true }).unwrap();
editor.register_command("mark-selection", |editor, args| {
    let mark = Mark::flag(args.str("mark").unwrap_or("highlight"));
    let range = editor.range();
    if range.is_empty() {
        return Ok(CommandStep::rejected(Rejection::NothingSelected));
    }
    editor.document_mut().set_mark(range, &mark, true)?;
    Ok(CommandStep::scroll())
}).unwrap();
let run = Command::Custom { name: "mark-selection".into(), args: CommandArgs::new().with("mark", "highlight") };
assert!(editor.execute(run).unwrap().is_applied());
```

The command now runs from a toolbar, a key or a plugin, and one Undo takes it back. Registering the same name twice returns an error. Use `replace_command` to replace a handler.

## Intercept commands with a plugin

A [`Plugin`](https://docs.rs/proseframe/latest/proseframe/document/trait.Plugin.html) is asked about every command before it runs: `allows` can refuse it, and `rewrite` can answer another command, such as the custom one above, to run instead. Both only read the document; a plugin writes its follow-ups in `after_edit`, inside the command's undo entry. This one refuses highlighting inside a code block and strips the mark from pasted text.

```rust
use proseframe::document::{Initial, Memory, Plugin, PluginKey, Profile, Read, Request, Session};
use proseframe::engine::{ClipboardPayload, Command, Rejection};
use proseframe::model::{MarkSpec, Schema, builtin};
use proseframe::{Document, SurfaceConfig};

struct Highlighter;

static HIGHLIGHTER: PluginKey<Highlighter> = PluginKey::new("highlighter");

impl Plugin for Highlighter {
    fn allows(&self, request: &Request<'_>, doc: &Read<'_>) -> Result<(), Rejection> {
        let at = doc.block_at(doc.selection().head());
        match request.command() {
            Some(Command::ToggleFormat(mark)) if mark.name == "highlight" && at.block.type_name == builtin::CODE_BLOCK => {
                Err(Rejection::Plugin("no highlights in code".into()))
            }
            _ => Ok(()),
        }
    }

    fn on_paste(&mut self, payload: &mut ClipboardPayload, _doc: &Read<'_>) {
        let Some(fragment) = payload.fragment.as_mut() else { return };
        for run in fragment.blocks.iter_mut().flat_map(|block| block.runs.iter_mut()) {
            run.formatting.retain(|mark| mark.name != "highlight");
        }
    }
}
# let mut schema = Schema::builtin();
# schema.add_mark(MarkSpec::flag("highlight")).unwrap();
# let profile = Profile::new("notes", schema, SurfaceConfig::rich_text());
# let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new())?;
doc.add_plugin(&HIGHLIGHTER, Highlighter)?;
# Ok::<(), proseframe::document::Error>(())
```

The plugin now refuses the command in code blocks, and `doc.can` answers `false` there, so a Highlight button looks disabled. Plugins are asked about what goes through `execute`: every command and keystroke. An input method's composition is asked as typing (`Request::Composition`), so a plugin that refuses typing refuses composed text too. Plugins are not asked about a selection the view sets, or a teammate's change; a plugin that must not be bypassed there watches `finished` and the document's changes, and repairs instead of refusing.

A plugin, the commands it runs, its keys and its input rules travel together as one [`Feature`](https://docs.rs/proseframe/latest/proseframe/document/struct.Feature.html), which a document puts on and takes off as a whole.

## Add a paste transformer

The `on_paste` hook above runs before the paste chooses between its fragment, its HTML and its plain text, so a plugin that decodes the HTML itself and sets the fragment overrides that order. `on_copy` rewrites the payload returned by `Copy` or `Cut`. Every plugin sees both, in the order they were added; the raw `copy_selection` call runs neither.

## What the built-ins do

Bold is `MarkSpec::flag("bold")` in the built-in schema, `mod-b` in `Keymap::defaults`, a `**text**` rule in `InputRules::defaults` and `Command::ToggleFormat`. Your highlight uses the same registries. The surface's `formatting` switch controls it, and Backspace reverses its input rule. The repository's `tests/engine/plugins.rs` tests a plugin using each of these APIs.

## See also

- [Schema: blocks and marks](../concepts/schema.md#mark-specs)
- [The editor, selection and commands](../concepts/editor-and-commands.md#plugins)
- [Keyboard shortcuts and input rules](../reference/keymap-and-input-rules.md)
- [Commands](../reference/commands.md)
- [Add custom blocks and inline atoms](custom-blocks-and-atoms.md)
