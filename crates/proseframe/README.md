# Proseframe

## Overview

Proseframe is a framework-agnostic, collaboration-ready, extensible rich text
editor for fully native Rust applications.

> **Pre-release.** Proseframe is still in 0.x, so its API will change
> between releases.

## Why pick Proseframe?

- **Store your documents your way.** You’re not locked in to one document
  store. Whatever you already use, you can plug it into Proseframe. Automerge
  and the in-memory store are maintained by the core team, Yrs is available as
  an experimental store, and if you want to
  write your own, you can plug it right in and check it against our shared
  test suite.
- **Render the UI your way, too.** Rust is home to many front-end frameworks.
  Everything except drawing, text measurement, the clipboard, and system input
  is shared in Proseframe. Use our ready-made GPUI adapter, or contribute one
  for your framework.
- **Designed for collaboration.** Proseframe’s document model is built from
  the ground up to make collaboration with CRDT document stores a first-class
  feature.

## All the core functionality comes included

- Headings, ordered and unordered lists, quotes, and code blocks
- Tables with resizable columns and mergeable cells
- Standard formatting marks: bold, italic, underline, strikethrough, inline
  code, and links
- Undo, copy, and paste with rich formatting
- Markdown-style formatting shortcuts
- Input methods for Chinese, Japanese, Korean, and accented characters
- Hooks for toolbars
- Screen reader support, with GPUI from Zed’s repository or egui (currently
  only tested on macOS)
- Stays fast on long documents: only what’s on screen gets laid out
- Everything is ready to be styled your way

## Familiar, battle-tested behavior

We built Proseframe to behave like ProseMirror and TipTap, and we check our
behavior against their own test suites. Our goal was to bring the refined
experience of the best web editors to native Rust apps.

## Putting Proseframe in your app is easy

```rust,ignore
use proseframe::gpui::EditorView;
use proseframe::{Editor, SurfaceConfig};

// Create an editor with all the standard features...
let editor = Editor::new(SurfaceConfig::rich_text());
let editor_view = cx.new(|_| EditorView::from_editor(editor));

// ...and put it in your layout like any other GPUI view.
div().size_full().child(editor_view.clone())
```

## Pick your features

Proseframe is one crate. No feature is on by default. Turn on the store and the front-end adapter you want:

```toml
[dependencies]
proseframe = { version = "0.2", features = ["automerge", "gpui-crates"] }
```

| Feature | What it adds |
|---|---|
| `automerge` | Automerge as the document store: save, load, and merge documents, and the `Document::new` and `Editor::new` constructors |
| `yrs` | Yrs as the document store (experimental) |
| `gpui` | The GPUI adapter, for GPUI from Zed’s repository, with screen reader support |
| `gpui-crates` | The GPUI adapter, for GPUI 0.2 from crates.io (no screen reader support) |
| `egui` | The egui adapter (experimental) |
| `testing` | The store conformance cases (`store::testing`), for testing a store adapter, and the doors an application's tests drive a document through with no window: a key and an input method's composition on the handle, and a frame prepared headless |
| `internals` | `testing`, and the layers under the handle for Proseframe's own suites: the model document and its writes, the editor, and a front-end adapter with no window (`view::test_host`), for testing a front-end adapter |

The editor, the in-memory store, and the shared layout are always included.

The Yrs store and the egui adapter are experimental. We built them to prove
Proseframe really works with any store and any framework, but the core team
doesn’t actively develop them. Contributors are welcome to take them on.

Head to [Getting Started](https://proseframe.rs/getting-started).

## Credits and license

Proseframe is free and open-source under either an [MIT](LICENSE-MIT) or
[Apache 2.0](LICENSE-APACHE) license at your option. We owe massive thanks to
the maintainers and community contributors to ProseMirror and TipTap.
Proseframe was made with the help of coding agents.

Want to contribute to Proseframe? Start [here](https://github.com/proseframe/proseframe.rs/blob/main/CONTRIBUTING.md).
