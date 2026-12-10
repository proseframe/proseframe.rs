# Reference

Find the API on docs.rs and the tables that are easier to read than rustdoc.

The crate's rustdoc is the reference for every public item. These pages group commands, bindings, input rules and behavior differences for comparison.

## The API on docs.rs

Find the API at [docs.rs/proseframe](https://docs.rs/proseframe). docs.rs builds it with the `automerge`, `gpui-crates`, `egui`, `yrs` and `reflow` features, and not `gpui`, which needs GPUI from Zed's repository through a patch docs.rs cannot add. Build the same locally:

```sh
cargo doc -p proseframe --open --features automerge,gpui-crates,egui,yrs,reflow
```

| Module | What it holds |
|---|---|
| `proseframe::model` | `Document`, `Schema`, blocks, marks, atoms, annotations, tables, undo |
| `proseframe::engine` | `Editor`, `Command`, `Selection`, `SurfaceConfig`, `Keymap`, input rules, plugins, HTML |
| `proseframe::store` | `Store`, `Capabilities`, `MemoryStore`, the Automerge and Yrs stores, `store::testing` |
| `proseframe::view` | `DocumentLayout`, `Shaper`, `FrontEnd`, extensions, theme, typography, `test_host` |
| `proseframe::gpui` | `EditorView` and its events, with `gpui` or `gpui-crates` |
| `proseframe::egui` | `EditorWidget`, with `egui` |

## Tables in these docs

[Commands](commands.md) lists every command, what it needs and when it is rejected. [Keyboard shortcuts and input rules](keymap-and-input-rules.md) lists the default keymap for each platform and every typing shortcut.

## Feature flags

| Feature | Default | Turns on |
|---|---|---|
| `automerge` | no | the Automerge store, `Document::new`, `Document::load` and `Editor::new` |
| `yrs` | no | the Yrs store (experimental) |
| `gpui` | no | the GPUI adapter for GPUI from Zed's repository, with the accessibility tree |
| `gpui-crates` | no | the GPUI adapter, for GPUI 0.2 from crates.io |
| `egui` | no | the egui adapter (experimental) |
| `reflow` | no | animated reflow when hidden text changes |
| `gpui-fork-runs` | no | with `gpui`, for a GPUI whose text runs take their own size, baseline shift and letter spacing (`TextRun::font_size`, `baseline_shift` and `letter_spacing`, not yet in Zed's): superscript, subscript and made-up small capitals set smaller and off the baseline, and letter and word spacing |
| `testing` | no | `store::testing`, `model::testing`'s store choice, `Document::press` and `Document::compose`, and the headless frame, for tests |
| `internals` | no | `testing`, and `model::Document`, `Editor`, `view::test_host` and `model::testing`'s builders, for Proseframe's own suites |

If the module names are new, start with [How Proseframe fits together](../concepts/README.md).
