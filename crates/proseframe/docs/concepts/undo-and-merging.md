# Undo, history and merging

Understand why undo survives a merge, how edits group, and what collaboration means in Proseframe.

By the time you press Undo in a shared document, another replica may have changed the text around your edit. Proseframe reverses your own edit and leaves everyone else's in place.

## Selective undo

Every change to a [document](documents.md) records inverse edits by element identity in an undo journal. One edit's journal is one undo entry. Undo applies the inverse edits in reverse order and records them as the redo entry.

Undo is selective because the inverse is applied as a fresh change on top of whatever the document holds now, so merged edits survive. A deletion checks each element's identity first, so an element a peer deleted concurrently is skipped. An element an undo re-inserts gets a new identity, and an alias map keeps older entries pointing at it. Re-inserted text gets exactly the marks it had. Deleted text, field text and list items go back where they were, before a peer's text typed right after them, so a table's rows keep their order. A value your edit wrote, such as an annotation's payload key or a heading's level, goes back only if no one has written it since: if a peer has, even with the same value, Undo leaves it and takes back the rest of your edit, saying nothing. A list or field text you replaced counts as written once a peer writes inside it.

A change of case and a respelling write new letters in place of old ones, and each new letter stands for the one it replaced. Undo reads what is there now and changes back, in place, only the new letters still there. Letters a peer typed among them or beside them stay where they are, and a letter a peer deleted stays deleted. Each letter written back takes the marks its new letter holds when you undo, formatting and annotations alike: a comment a peer moved off the word stays off, and bold a peer added to the word stays. Redo does the same the other way.

A block move writes a copy of the blocks and deletes the originals. Undo moves back what the copy holds when you undo: what a peer typed at its start, inside it or at its end, a block they split off inside it, their comments and formatting, and the block settings they wrote on it, such as a heading's level. The move's own change of the blocks' container goes back, and what a peer deleted from the copy stays deleted. Redo is the same move again.

No store records a change of case or a move as one: each writes letters again, and so does the undo of a move. Your own cursors follow the letters written again. A peer's typing, annotations and cursors made on another replica at the same moment as the change of case, the move or its undo do not follow them, and a peer's Undo of letters that were written again does nothing.

The same limit shows in this case. You delete words, a peer moves that paragraph, and you press Undo. Your words come back at the paragraph's old place, at the end of the paragraph before it, not in the moved paragraph. The move wrote a copy and deleted the original, so the place the words left is in the old paragraph.

## Grouping

Undo groups follow prosemirror-history's rule. A change joins the newest undo entry when nothing has been undone since, when it began within the group window of the last change, and when its first step touches the range the last change left. Otherwise it starts an entry of its own.

The window is 500 ms by default (`set_group_window_ms`), and the history keeps 100 entries (`set_history_depth`). `begin_undo_group` and `end_undo_group` fold everything between them into one entry. `close_history` makes whatever comes next start its own entry; `Editor::with_document` calls it on a document that already has a history.

## Changes the reader never made

Some text changes are your application's, not the reader's: a presentation you derive from the text, such as a capital that moves when the words before it are hidden. `unrecorded` runs such a change without an undo entry and keeps the history as it was. The reader's undo and redo apply over it as over a merged change, and the next edit starts an entry of its own. Turning the history off with `set_history_enabled(false)` is different: it forgets the history there was. On the document handle, a document that keeps no undo history at all is created or opened in a session made with `Session::without_undo`.

`respell` replaces characters one for one, for a case change. Each new character keeps every mark of the one it replaced, its formatting and the annotations over it, in the same change. Each new character also stands for the one it replaced, through the same alias map undo uses, so an edit undone or redone next to a respelled letter still lands next to it, and a [cursor](documents.md#cursors-a-place-that-survives-edits) on the old letter moves to the new one. Undo and redo of the respelling keep both letters' cursors on whichever letter is there. `replace`, and typing or pasting over a selection, make the first new character stand for the first one replaced in the same way.

## History and the clock

The model reads no clock. A change is stamped with the time the application last gave to `set_time_ms`. The front-end adapters read a `Clock` from the `view::clock` module for each event and pass the time to the engine before the event. Without updated timestamps, one Undo can take back many separate edits. The history lives in memory only: `save` does not include it, and a fork or a copy starts with none.

## Merging

`fork` makes a new replica with its own actor id, an empty undo history and the same document id. `merge` pulls every change the other replica has that this one lacks. Both need the store's `merge` capability; see [Capabilities](stores.md#capabilities). Merging a different document returns `DocumentMismatch`. Merging a `copy_to` copy returns the store's `Mismatch`.

In an app, call `merge` on the GPUI `EditorView` or the egui `EditorWidget`, so the layout follows. Each undo restores what its owner deleted, so if two people delete the same text concurrently and both undo, it comes back twice.

This sample, on the Automerge store (the `automerge` feature), forks a replica, edits both sides, merges, and undoes across the merge. Change the texts to see which edits survive.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/undo_and_merging.rs
# #[cfg(feature = "automerge")] {
use proseframe::model::Document;

let mut ours = Document::new();
ours.insert(1, "Pack the tent and the stove.").unwrap();
let mut theirs = ours.fork().unwrap();
theirs.insert(theirs.len(), " Check the forecast.").unwrap();
// More than 500 ms after the typing, so the delete is an entry of its own.
ours.set_time_ms(2_000);
ours.delete(1..6).unwrap();
ours.merge(&mut theirs).unwrap();
assert_eq!(ours.block_text(0).unwrap(), "the tent and the stove. Check the forecast.");
ours.undo().unwrap();
assert_eq!(ours.block_text(0).unwrap(), "Pack the tent and the stove. Check the forecast.");
# }
```

The undo brings back only the word this replica deleted; the peer's sentence stays.

## Repair after a merge

A merge puts two replicas' edits together without asking whether a single editor could have made the result. Seven shapes come out that no local edit makes: text before the first block marker, text inside a rule or an image, a block naming a table that is gone, a block naming a row or column that is gone, a table cut in two by a block, an orphaned parent chain, and an annotation's mark with no payload left. That last one comes from a removal and a move made at the same time (see [Annotations after a merge](atoms-and-annotations.md#annotations-after-a-merge)): the repair takes the mark off, so the removal wins. Right after a merge, and when a document is opened, the replica repairs them outside the undo history, so Undo still undoes this replica's last edit. No repair deletes or moves text. Undo of an entry that a merge came between runs the same repairs.

A repair is a change of this replica's own, written after the merge the way an edit is. Other replicas need it as they need an edit, because every later edit here builds on it. So an app that sends only the changes since a version keeps `Document::merged_version` after a merge, not `Document::version`, which already holds the repair. [Save, load and merge](../how-to/save-load-and-merge.md#send-only-what-changed) shows how.

A store can refuse the repair's write. If it refuses the block for text before the first block marker, the merge still takes the peer's changes and returns the refusal. The document reads as it did before the merge until its next merge, edit or undo writes that block. An edit or undo that cannot write it returns the same refusal and writes nothing.

## What collaboration means here

Stores merge documents, but Proseframe does not transport them. Proseframe has no network layer, no presence and no remote carets. Your application moves bytes between replicas, with `save` and `load` or the store's own sync, and calls `merge` when they arrive.

This page left out how a store represents changes and versions. Read [Stores](stores.md) next.
