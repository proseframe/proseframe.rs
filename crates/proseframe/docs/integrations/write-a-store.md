# Write a store adapter

Implement the document store trait and check it with Proseframe's conformance cases.

The model uses the [`Store`](https://docs.rs/proseframe/latest/proseframe/store/trait.Store.html) trait for every document operation. Your [store](../concepts/stores.md#the-socket) implements that contract and runs the shared conformance cases.

## What a store must present

Use code point indices into one sequence. Every block marker takes one position, and index 0 is the root block's marker. A marker is one position and one object, its attributes in a map that sits in the sequence; a store whose text holds only characters embeds a map per marker, as the Yrs store does. Beside the sequence a store keeps marks, named maps and lists, a change feed, stable cursors and a version.

## The trait by group

The sequence group reads and writes positions: the element at one, text inserted and deleted, a marker inserted with its map, and the whole sequence as spans. The marks group sets or clears one named mark over a range, with an expansion that says whether text typed later at its edges joins it. The objects group is the maps and lists. The cursors group makes a cursor for a position and resolves one back, now or at an earlier version. Versions and actors, transactions and the change feed, and capabilities are the last three groups. A required method never changes outside a breaking release; one added later has a default body behind a capability flag.

## Capabilities you may lack

A store reports its merge, persistence and history capabilities. The trait's default methods return `StoreError::Unsupported`. The model reads the capabilities before calling a gated method, so a store that leaves the defaults works as one without that capability; the in-memory store claims none. A store that cannot roll back a transaction still implements `abandon`. It restores deleted content as copies and returns their new ids.

`list_position` resolves a cursor on a list item, as `position` does in the sequence. Its default finds live items only, and Undo then puts a deleted item back before the item that followed it. A store that keeps deleted list items overrides it, so Undo puts the item back in its place among a peer's new items.

Two optional methods of `ReplicatedStore` are about marks after a merge. `settle_marks` puts back what a merge cut short, for a store whose overlapping marks of one name end at the first end marker, as Yrs's do. `marks_cleared` names the marks the merged changes cleared, so Undo keeps an annotation a peer has moved. A store that wraps another passes both calls through.

## The change feed

Patches describe text splices, sequence deletes, inserts, marks, map puts, map deletes and conflicts. A reset tells the cache to read everything again. Every patch names its object and the path from the root to it, and indices are running coordinates per object. A store may merge ops into one patch and drop ops that cancel, as long as the patches applied in order reproduce what it reads; a reset is allowed only after a merge.

## Run the conformance cases

`store::testing`, behind the `testing` feature, holds the cases as functions over a trait object: each takes a fresh, empty store and panics on the first thing it finds wrong. Put your constructor where `MemoryStore::new` is.

```rust
// src/write_a_store.rs
# #[cfg(feature = "testing")] {
use std::panic::{AssertUnwindSafe, catch_unwind};
use proseframe::adapter::store::Store;
use proseframe::store::{MemoryStore, testing};
let mut failed = Vec::new();
for (name, case) in testing::all() {
    let mut store = MemoryStore::new();
    let store: &mut dyn Store = &mut store;
    if catch_unwind(AssertUnwindSafe(|| case(store))).is_err() {
        failed.push(name);
    }
}
assert!(failed.is_empty(), "{failed:?}");
// Seeded random edits, read beside the in-memory store.
testing::random_scripts(&mut MemoryStore::new(), 1..4, 40);
# }
```

A passing run prints nothing. The random scripts run the same seeded edits on your store and the in-memory store and compare every read.

## Run the editor suites on your store

The crate's model, engine and view suites build their documents through the `PROSEFRAME_STORE` switch, which names a store this build has: `memory`, `automerge` or `yrs`. It does not know a store written outside the crate. Instead, open documents on yours with `Document::with_store` in your own tests, and move an existing one onto it with `copy_to`.

## What stays above the socket

The model implements schemas, tables, atoms, inline containers, annotations, undo and merge repair over the store trait. It derives a table's grid from cell attributes, represents an atom as a sentinel with a map beside it, and records inverse edits for undo. Your store does not reimplement these features. Run the conformance cases and confirm that no case fails.

## See also

- [Stores](../concepts/stores.md#the-socket)
- [The Yrs store (experimental)](yrs.md)
- [`Store` on docs.rs](https://docs.rs/proseframe/latest/proseframe/store/trait.Store.html)
