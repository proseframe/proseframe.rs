# The Yrs store (experimental)

Learn how to open documents on Yrs, what the experimental store costs and which Yjs documents it can read.

[Yrs](https://docs.rs/proseframe/latest/proseframe/store/yrs/index.html) is the Rust port of Yjs, and `YrsStore` puts a document on it behind the [store](../concepts/stores.md) trait.

## Experimental

The Yrs store is experimental. We built it to test the store trait with another CRDT. The core team does not actively develop it. Contributors are welcome to take it on.

## Turn it on

The `yrs` feature is off by default and needs Rust 1.95. Open a new document with `with_store`, and a saved one with the store's `load` and `Document::open`.

```toml
[dependencies]
proseframe = { version = "0.2", features = ["yrs"] }
```

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/yrs_store.rs
# #[cfg(feature = "yrs")] {
use proseframe::model::{Document, Schema};
use proseframe::store::yrs::YrsStore;
let mut document = Document::with_store(Box::new(YrsStore::new()), Schema::builtin()).unwrap();
document.insert(1, "Tuesday: the ferry leaves at eight.").unwrap();
let bytes = document.save().unwrap();
let again = Document::open(Box::new(YrsStore::load(&bytes).unwrap()), Schema::builtin()).unwrap();
assert_eq!(again.text(), document.text());
# }
```

## What passes

The store passes every case in `store::testing`, with one test per case in the crate's suite. It also passes the random scripts that compare it with the in-memory store. It has merge, persistence and history capabilities. The model, engine and view suites run on it with `PROSEFRAME_STORE=yrs`, locally only.

## What it costs

A save is several times larger than Automerge's, because deleted content is kept for the history reads and each mark is a format item holding a map. A merge that meets concurrent edits walks the whole text once. Typing costs a position lookup from the start of the text, since Yrs counts in UTF-16 units. An abandoned transaction cannot be rolled back, so what it deleted comes back as copies under new ids. Yrs 0.28 drops a block marker's marks when text before it is deleted with a format in force; the store works around it.

## What it does not do

The store uses Proseframe's layout, a root map with one text at `content` and each block marker embedded as a map. It does not read or write the `XmlFragment` documents y-prosemirror makes. Scalars Yjs cannot carry, such as counters, are tagged, and another Yjs client sees the tag. Concurrent writes to one map key keep the last writer's value, so a conflict is never reported.

Text typed where characters were deleted goes after them here, where the other stores put it before them (see [cursors](../concepts/documents.md#cursors-a-place-that-survives-edits)). After you type over a selection, a cursor on a later character of it lands past the new text while the document is open, as on the other stores. In a copy made from the document, or once it is loaded again, that cursor lands at the start of the new text.

## Contributing

The store lives in `store/yrs` in the crate. Its module documentation describes the implementation. Run its cases with `--features yrs --test store yrs::conformance::`, and set `YRS_CHECK_CACHE=1` to check its incremental cache against a full read after every write.

## See also

- [Stores](../concepts/stores.md)
- [Write a store adapter](write-a-store.md)
- [The Automerge store](automerge.md)
