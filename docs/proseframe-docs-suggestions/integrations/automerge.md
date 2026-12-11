# Automerge

Learn how the default Automerge store saves documents, handles merges and resolves cursors in debug builds.

[Automerge](https://docs.rs/proseframe/latest/proseframe/store/automerge/index.html) is the [store](../concepts/stores.md) Proseframe builds by default. `Document::new`, `with_schema`, `load` and `Editor::new` exist only with it.

## What it is

`AutomergeStore` implements the store trait over an Automerge document whose text is counted in code points, so a position on the document's ruler is a position in Automerge's text. A block marker is the map Automerge's `split_block` embeds in the text. Identities are Automerge's own `counter@actor` strings and a version is the document's heads. It has the merge, persistence and history capabilities.

## Turn it on

The feature is on by default. This manifest also enables GPUI; the program saves and reopens a document.

```toml
[dependencies]
proseframe = { version = "0.2", features = ["automerge", "gpui"] }
```

```rust
// src/save.rs
use proseframe::model::Document;
let mut document = Document::new();
document.insert(1, "Monday: pack, then drive north.").unwrap();
let bytes = document.save().unwrap();
let again = Document::load(&bytes).unwrap();
assert_eq!(again.text(), document.text());
```

## Guarantees

Every conformance case in `store::testing` passes. A save is Automerge's binary format; `load` returns `StoreError::InvalidData` for anything else, catching the panic Automerge can raise on a crafted file unless the application is built with `panic = "abort"`. A merge takes a replica of the same document only; another store kind or a `copy_to` copy is refused with `StoreError::Mismatch`. Undo history is not saved.

## Layout of a saved document

The root map holds `id`, the document's id; `content`, the one text with the block markers in it; `meta`, free-form metadata; and `objects`, the side objects. A marker's map follows the Automerge ProseMirror bridge's convention: `type`, `parents` and `attrs`.

## Known behaviors

The patch log groups operations by object. An insert and a delete that cancel each other produce no patch. A copy made with `clone_with_new_actor` commits the open transaction first, as Automerge does when it changes actor.

## Debug builds

Automerge's debug assertion compares its fast and slow element lookups. They disagree for an element deleted at the document's end, causing a panic. Proseframe avoids this in debug builds by using the slow lookup, which walks the text for each cursor resolved during undo or merge. Release builds are unaffected.

To use the fast lookup in a debug build, disable Automerge's debug assertions in the workspace root manifest and call `set_built_without_debug_assertions(true)` once at startup. Calling it while Automerge still has debug assertions enables the lookup that panics.

```toml
[profile.dev.package.automerge]
debug-assertions = false
```

```rust
proseframe::store::automerge::set_built_without_debug_assertions(true);
```

## See also

- [Stores](../concepts/stores.md)
- [Undo, history and merging](../concepts/undo-and-merging.md#merging)
- [Save, load and merge documents](../how-to/save-load-and-merge.md)
