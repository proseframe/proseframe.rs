# The Automerge store

Learn how the Automerge store saves documents, stamps changes with a time and a message, handles merges and resolves cursors in debug builds.

[Automerge](https://docs.rs/proseframe/latest/proseframe/store/automerge/index.html) is a [store](../concepts/stores.md) you turn on with the `automerge` feature. `Document::new`, `with_schema`, `load` and `Editor::new` exist only with it.

## What it is

`AutomergeStore` implements the store trait over an Automerge document whose text is counted in code points, so a position on the document's ruler is a position in Automerge's text. A block marker is the map Automerge's `split_block` embeds in the text. Identities are Automerge's own `counter@actor` strings and a version is the document's heads. It has the merge, persistence and history capabilities.

## Turn it on

Add the `automerge` feature. This manifest also enables GPUI; the program saves and reopens a document.

```toml
[dependencies]
proseframe = { version = "0.2", features = ["automerge", "gpui"] }
```

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/save.rs
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;
let mut document = Document::new();
document.insert(1, "Monday: pack, then drive north.").unwrap();
let bytes = document.save().unwrap();
let again = Document::load(&bytes).unwrap();
assert_eq!(again.text(), document.text());
# }
```

## Times and messages on changes

Automerge keeps a time and an optional message in every change. Version history and "who changed this, and when" read them. Unless you give Proseframe a time, every change says it was made at time 0.

A `CommitStamp` holds what each change gets: a clock, and a message. Make one, give a clone to the store, and keep the other to change the message between edits.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
use proseframe::model::{Document, Schema};
use proseframe::store::automerge::{AutomergeStore, CommitStamp};

// Your app's clock, in seconds since 1970. A test can return a fixed number.
let stamp = CommitStamp::new().with_clock_secs(|| 1_762_732_800);
let store = AutomergeStore::new().with_commit_stamp(stamp.clone());
let mut document = Document::with_store(Box::new(store), Schema::builtin()).unwrap();

stamp.set_message("Add the plan");
document.insert(1, "Monday: pack, then drive north.").unwrap();
stamp.clear_message();

// Read the changes back from the saved document.
let mut saved = AutomergeStore::load(&document.save().unwrap()).unwrap();
let changes = saved.as_autocommit_mut().get_changes(&[]);
let last = changes.last().unwrap();
assert_eq!(last.timestamp(), 1_762_732_800);
assert_eq!(last.message(), Some("Add the plan"));
# }
```

Some things to know:

- **The time is in seconds** since the Unix epoch, the unit Automerge keeps. The store asks your clock once for each change, so pass your app's clock rather than a fixed time. If your clock counts milliseconds, divide by 1000.
- **A message stays until you clear it.** Every change made while it is set carries it. Set it just before an edit and clear it right after, so it names that edit only. Leave it unset and changes have no message.
- **Copies share the stamp.** A fork or a copy of the store uses the same clock and message as the store it came from.
- **A loaded document starts with no stamp.** To stamp a document you load, load the store yourself and open the document over it: `Document::open(Box::new(AutomergeStore::load(&bytes)?.with_commit_stamp(stamp)), schema)`.
- **With nothing set, nothing changes.** A store without a stamp, or with an empty one, saves exactly the same bytes.
- **Changes you make through `as_autocommit_mut` are yours to stamp.** Commit them with Automerge's `commit_with`, using `stamp.options()` if you like.
- **Undo grouping has its own time.** `Document::set_time_ms` tells undo which edits belong together. If you use both, feed them from the same clock.

## Hand on only the new changes

An app that keeps a document's changes somewhere else too, such as a local database or a sync service, needs what each edit added, not the whole document. `Document::save_since` returns the changes committed since a version the document gave you, as Automerge change chunks. `Document::merge_saved` takes such bytes from another replica in, the way `Document::merge` takes a whole replica.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;

let mut here = Document::new();
here.insert(1, "Meeting on Tuesday.").unwrap();
let mut there = here.fork().unwrap();

// Remember where the two last agreed, edit, and hand on only what is new.
let agreed = here.version();
here.insert(here.len(), " Bring the slides.").unwrap();
let new = here.save_since(&agreed).unwrap();
there.merge_saved(&new).unwrap();
assert_eq!(there.block_text(0).as_deref(), Some("Meeting on Tuesday. Bring the slides."));

// Nothing new since: nothing to hand on.
let now = here.version();
assert!(here.save_since(&now).unwrap().is_empty());
# }
```

Some things to know:

- **A version means something only to the document that gave it,** and to its forks. Keep the version from right after your last hand-off, and ask for the changes since it. On this store a version is the document's heads: `proseframe::store::automerge::heads_of_version` turns one into Automerge's `ChangeHash`es, to ask another copy what this one lacks.
- **Merging saved changes does what a merge does.** The caches follow the changes, the change records name what they touched, and the shapes only concurrent edits make are repaired. Undo still undoes this replica's own last edit.
- **After a merge, keep `Document::merged_version`.** A repair is a change of this replica's own, and later edits build on it, so it must be handed on too. `Document::version` already holds it; `merged_version` does not.
- **Changes already held change nothing,** and a change whose earlier changes have not arrived waits until they do.
- **Automerge keeps what it can read.** It reads the chunks before the first one it cannot read and drops the rest, so bytes that are not changes at all change nothing. Send only bytes another replica of the same document saved.
- **A view merges through its document.** On GPUI, call `merge_saved` inside `EditorView::with_document_mut` so the layout follows. The selection and any composition in progress follow their text as they do through `EditorView::merge`.
- **The in-memory store cannot do this,** and the Yrs store does not yet: both answer `ModelError::Unsupported`.

## Merge on another thread

Automerge takes a while to take changes into a long document, and the time grows with the document, not with the changes: a few milliseconds for one small edit to a long text. An editor whose thread must never wait can do that part somewhere else. `Document::detach_for_merge` hands you a copy of the document's store, which is quick to take. Merge saved changes into the copy on any thread with its `merge_saved`. Then put it back with `Document::attach_merged`. The document is left as `merge_saved` would have left it: the same caches, change records and repairs.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;

let mut here = Document::new();
here.insert(1, "Meeting on Tuesday.").unwrap();
let mut there = here.fork().unwrap();
let agreed = here.version();
here.insert(here.len(), " Bring the slides.").unwrap();
let new = here.save_since(&agreed).unwrap();

// The slow part runs on another thread.
let mut copy = there.detach_for_merge().unwrap();
let copy = std::thread::spawn(move || {
    copy.merge_saved(&new).unwrap();
    copy
})
.join()
.unwrap();
assert!(there.attach_merged(copy).unwrap());
assert_eq!(there.block_text(0).as_deref(), Some("Meeting on Tuesday. Bring the slides."));
# }
```

Some things to know:

- **An edit made in between wins.** If the document changed after you took the copy, `attach_merged` takes nothing and returns `false`. Take a new copy and merge again.
- **A copy goes back only where it came from.** A copy of another document, or of another replica of this one, is refused with `StoreError::Mismatch`.
- **The replica stays itself.** Its actor, and so its undo, are its own, as after `merge_saved`.
- **A waiting change keeps waiting.** A change the document took in while the copy was out, and that waits for earlier changes, is moved into the copy when it goes back.
- **A view still merges through its document.** On GPUI, call `attach_merged` inside `EditorView::with_document_mut` so the layout follows.
- **Only this store can do this.** The in-memory store and the Yrs store answer `ModelError::Unsupported`; merge in place with `merge_saved` there.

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
# #[cfg(feature = "automerge")]
proseframe::store::automerge::set_built_without_debug_assertions(true);
```

## See also

- [Stores](../concepts/stores.md)
- [Undo, history and merging](../concepts/undo-and-merging.md#merging)
- [Save, load and merge documents](../how-to/save-load-and-merge.md)
