# Stores

Choose where your documents live and know what each store can and cannot do.

A [document](documents.md) keeps its text in a document store, and the store decides whether the document can be saved, merged with another replica, or read as it stood at an earlier version. Proseframe ships three stores behind one trait.

## The socket

[`Store`](https://docs.rs/proseframe/latest/proseframe/store/trait.Store.html) is a trait over one sequence of characters and block markers, the marks over it, named maps and lists beside it, a feed of what changed, stable cursors and a version to compare. Every store uses code point positions into the sequence. Each block marker takes one position, and index 0 is the root block's marker. A document holds its store as a `Box<dyn Store>`.

## Capabilities

[`Capabilities`](https://docs.rs/proseframe/latest/proseframe/store/struct.Capabilities.html) says what a store can do beyond editing. `merge` means `merge` and `fork` work. `persist` means `save` works and the store has a matching load. `history` means the store can read the sequence as it stood at an earlier version. `Document::capabilities` reports these flags. Calling an unsupported method returns `Unsupported`. For example, `fork` needs `merge`, and `save` needs `persist`.

This sample asks the in-memory store what it can do.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/stores.rs
use proseframe::model::Document;

let mut document = Document::in_memory();
let can = document.capabilities();
assert!(!can.merge && !can.persist && !can.history);
assert!(document.fork().is_err());
```

## The three stores

| Store | Built when | Open with | Merge | Save | History |
|---|---|---|---|---|---|
| Automerge | feature `automerge` | `Document::new`, `with_schema`, `load`, `load_with_schema` | yes | yes | yes |
| In-memory | always | `Document::in_memory`, `in_memory_with_schema` | no | no | only with `MemoryStore::with_history` |
| Yrs | feature `yrs` | `Document::with_store(Box::new(YrsStore::new()), schema)` | yes | yes | yes |

No store is on by default. The in-memory store is plain Rust collections behind the trait, with no replicas and no persistent form. The Yrs store is experimental. We built it to test the store trait. The core team does not actively develop it, and contributors are welcome to take it on. It keeps Proseframe's own layout in Yrs and does not read the documents y-prosemirror makes.

Documents on any store open under any schema with `Document::with_store`, and block and mark types the schema does not know are kept and read as plain ones.

## Choosing a store

We recommend Automerge for any document you save or merge, because it has every capability and the test suites run on it first. Use the in-memory store for a scratch buffer, a test, or a host that persists some other way. Use the Yrs store only if your application is already a Yjs application, and read [The Yrs store (experimental)](../integrations/yrs.md) first.

## Moving between stores

`copy_to` transfers a document into an empty store of any kind. The copy reads as the original does, with the same document id, every block with its attributes, the text with its marks, the metadata and every side object. The copy has no undo history or recorded selection. It also leaves behind store-specific versions and actor identity. The copy is a new document in the store's sense, so a merge between the copy and its source is refused even when both stores could merge.

This sample, with the `automerge` feature, copies a document from the Automerge store onto the in-memory one. Change the target store to move the other way.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;
use proseframe::store::MemoryStore;

let mut original = Document::new();
original.insert(1, "Meeting on Tuesday at ten.").unwrap();
let copy = original.copy_to(Box::new(MemoryStore::new())).unwrap();
assert_eq!(copy.block_text(0), original.block_text(0));
assert_eq!(copy.id(), original.id());
assert!(!copy.capabilities().persist);
# }
```

## Reading the store directly

`Document::store` lends you the store a document is kept in, to read from it. Use it when your application needs something only that store can answer, such as which changes an Automerge replica had seen when a change was made. The store is `Any`, so you can downcast it to the store type you chose: `AutomergeStore::as_autocommit` then gives the Automerge document. Make every edit through the document. A write behind its back would leave the document's caches out of step.

## Writing your own

A store adapter of your own implements `Store` and turns on the capabilities it has. New trait methods have default implementations. Optional methods use capability flags that are off by default. The `testing` feature holds the conformance cases every store must pass; [Write a store adapter](../integrations/write-a-store.md) walks through them.

This page leaves method details to `Store` on docs.rs. [The Automerge store](../integrations/automerge.md) describes the Automerge store's layout. Read [The view and front-end adapters](view-and-front-ends.md) next.
