# Save, load and merge documents

Save a document to bytes, open it again, autosave on change, and merge another replica's edits into a live view.

A document on the Automerge store, which the `automerge` feature turns on, saves to bytes and merges with replicas of itself. Your app saves, sends and receives bytes; the store merges the documents. The program below saves, loads and merges in one process. The later fragments show autosave in a window.

## Save and load

[`Document::save`](https://docs.rs/proseframe/latest/proseframe/model/struct.Document.html#method.save) returns the whole document as bytes. `Document::load` opens them. The first insert goes at position 1, because position 0 holds the first block's marker.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/save_load_and_merge.rs
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;

let mut document = Document::new();
document.insert(1, "Meeting on Tuesday.")?;
let bytes = document.save()?;

// Later, or on another machine: the same document, with an empty undo history.
let mut opened = Document::load(&bytes)?;
assert_eq!(opened.block_text(0).as_deref(), Some("Meeting on Tuesday."));
assert!(Document::load(b"not a saved document").is_err());

// A replica for another editor; it shares the document's identity.
let mut replica = opened.fork()?;
replica.insert(replica.len(), " Bring the slides.")?;
opened.insert(1, "Agenda: ")?;

// Both edits survive, whichever side merges.
opened.merge(&mut replica)?;
assert_eq!(opened.block_text(0).as_deref(), Some("Agenda: Meeting on Tuesday. Bring the slides."));

// Undo takes back this replica's edit and leaves the other's alone.
opened.undo()?;
assert_eq!(opened.block_text(0).as_deref(), Some("Meeting on Tuesday. Bring the slides."));
# }
# Ok::<(), proseframe::model::ModelError>(())
```

`load` returns an error for corrupt bytes. Report it to the user rather than crashing.

## Autosave on change

On GPUI, subscribe to the view: `EditorEvent::Changed` arrives once per change to the document and never for a selection that only moved. Imports omitted; this subscription is from the [GPUI guide](../getting-started/gpui.md#save-the-document):

```rust,ignore
cx.subscribe(&editor_view, |this, _, event: &EditorEvent, cx| {
    if *event == EditorEvent::Changed {
        this.save(cx);
    }
})
.detach();
```

On egui, the response from drawing the widget says the same thing, as in the [egui guide](../getting-started/egui.md#save-the-document):

```rust,ignore
if self.widget.ui(ui).changed() {
    let bytes = self.widget.editor_mut().document_mut().save().expect("the Automerge store saves");
    std::fs::write("trip-notes.automerge", bytes).ok();
}
```

Each save writes the whole document. Saving on every keystroke becomes expensive for long documents. Instead, wait until editing stops for a second or two before saving.

## Fork a replica

`fork` makes a new replica with its own actor id and an empty undo history. It shares the document's identity, which is what later lets the two merge. Only a store with the merge capability can fork. The in-memory store returns an error.

## Merge into a live view

Merge through the front-end adapter rather than through the document, so the layout follows: `view.merge(&mut peer)` on GPUI, then `cx.notify()`, or `widget.merge(&mut peer)` on egui. The selection stays on the text it was on, nothing scrolls, and only the blocks that changed are laid out again. A peer that is not a replica of this document is refused with a document mismatch. On open and after every merge the model repairs the few shapes that only concurrent edits can make, outside the undo history, so the view never shows them.

A store can refuse to write a repair, for example when a peer deleted the first paragraph's start while you typed in it. Your text then has no paragraph of its own in the store yet. The merge returns the store's error, but the changes stay taken in, and the document shows your text in a plain paragraph at the top. The next edit or merge writes that paragraph. Every position and cursor you read in the meantime, and the selection, already point where they will once it is written. So the next thing you type lands where you aimed it.

## Send only what changed

An app that keeps the document's changes somewhere else too, such as a database or a sync service, can send only what each edit added. `save_since(&version)` returns the changes made since a version that `version()` returned, and the other side takes them in with `merge_saved`. Keep the version you have sent up to.

After you take a peer's changes in, keep `merged_version()`, not `version()`. The repair a merge writes is a change of this replica's own, and every edit after it builds on it. If you keep `version()`, the repair is never sent, and no other replica can take in what this one types next.

```rust,ignore
let mut sent = document.version();

// After an edit:
send(document.save_since(&sent)?);
sent = document.version();

// When a peer's changes arrive:
document.merge_saved(&arrived)?;
sent = document.merged_version().expect("the merge took changes in");
```

The merged version also holds this replica's own edits from before the merge, so keep it only when you had sent all of them. The same goes for `attach_merged`, which puts back a copy merged on another thread with `detach_for_merge`. A change whose earlier changes have not arrived yet waits in the store until they do. It keeps waiting when you put a copy back, whether the store or the copy took it in. That holds even when you merged into two copies and put both back.

## Undo after a merge

Undo takes back this replica's own edits and leaves the peer's in place, as the program above shows. [Undo, history and merging](../concepts/undo-and-merging.md) says how the two histories stay apart.

## Move a document to another store

`copy_to` writes the document into an empty store of another kind. The copy has new store identities, so it cannot merge with its source. This sample copies a document into the in-memory store.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;
use proseframe::store::MemoryStore;

let mut document = Document::new();
document.insert(1, "Meeting on Tuesday.")?;
let copy = document.copy_to(Box::new(MemoryStore::new()))?;
assert!(!copy.capabilities().persist);
# }
# Ok::<(), proseframe::model::ModelError>(())
```

## What is not saved

The undo history, selection and mark expansion settings are not saved. A loaded document starts without them. Hidden text belongs to the application. The sample confirms that the loaded text matches the saved text, that both replicas' edits survive a merge, and that undo preserves the peer's edit.

## See also

- [Undo, history and merging](../concepts/undo-and-merging.md)
- [Moving between stores](../concepts/stores.md#moving-between-stores)
- [The Automerge store](../integrations/automerge.md)
