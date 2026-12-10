# Inline atoms, block atoms and annotations

Learn how a document stores inline objects, blocks without text and annotations, and preserves them through merges.

An inline atom represents an object such as a mention. A block atom represents a block without text, such as a rule. An annotation attaches metadata to a range, such as a comment.

## Instances

An instance is one mark named `family:id` plus a side object of the same name. The family is a mark type the schema declares instanced, through `MarkSpec::annotated` or `MarkSpec::atomic` ([Schema: blocks and marks](schema.md#instanced-families)). Two replicas that each add a comment at the same place make two marks with different names, so neither overwrites the other. The mark follows its text through splits, joins and concurrent typing. Its metadata lives outside the text, so deleting the text does not delete the metadata.

## Inline atoms

An inline atom covers exactly one character, the sentinel U+FFFC, so every position, range, selection and undo step sees one character. `insert_atom` writes the sentinel, mark and payload in one undo entry, and text typed at either edge lands outside the atom.

This sample adds a mention family, inserts a mention and deletes its character. Change the payload's keys to yours.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/atoms_and_annotations.rs
use proseframe::model::{Document, MarkSpec, Payload, Schema};

let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "Ask  about it.").unwrap();
let meta = Payload::new().with("text", "@kim").with("user", "u17");
let id = document.insert_atom(5, "mention", &meta).unwrap();
assert_eq!(document.atom(&id).unwrap().position(), Some(5));

// A new undo entry, so the undo below takes back only the deletion.
document.close_history();
document.delete(5..6).unwrap();
assert!(document.atom(&id).unwrap().is_dangling());
document.undo().unwrap();
assert_eq!(document.atom(&id).unwrap().position(), Some(5));
```

## Block atoms

A block atom is an ordinary block whose spec holds no text, made with `BlockSpec::atom`, and not an instance. The built-in schema has `horizontal-rule` and `image`. The view's image renderer is a placeholder that draws a box of the block's `width` and `height` with its `alt` text, and an application that decodes images registers its own under the same name.

## Annotations

An annotation is an instance over a range of text, of a family the schema declares `annotated`. The family names the kind; a comment's mark is `comment:<id>`. `annotate` writes mark and payload in one undo entry, `annotation` reads one back with the range its mark covers now, and `remove_annotation` takes both away.

This sample adds a comment family and annotates a phrase. Change the range to annotate another phrase, then adjust the queried position.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
use proseframe::model::{Annotation, Document, MarkSpec, Payload, Schema};

let mut schema = Schema::builtin();
schema.add_mark(MarkSpec::flag("comment").annotated()).unwrap();
let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "The ferry leaves at six.").unwrap();
let note = Annotation::new("comment", Payload::new().with("body", "which pier?"));
let id = document.annotate(5..10, &note).unwrap();
assert_eq!(document.annotation(&id).unwrap().kind(), "comment");
assert_eq!(document.annotations_at(6), vec![id.clone()]);

document.move_annotation(&id, 11..17).unwrap();
assert_eq!(document.annotations_at(12), vec![id.clone()]);
assert_eq!(document.annotation(&id).unwrap().payload().str("body"), Some("which pier?"));
```

`move_annotation` moves an annotation to other words, as when someone drags the edge of a comment. It moves only the mark and leaves the payload alone, so if a co-author edits the comment at the same time, both changes survive the merge. Removing the annotation and restoring it over the new range would write a fresh payload and lose their edit.

## Dangling instances

An instance is dangling when an edit deletes every character under its mark. `is_dangling` returns true, and its position or range is `None`. The payload stays until you call `remove_atom` or `remove_annotation`. That lets undo put an atom back whole, and lets your application restore or clean up a citation whose text a co-author deleted.

## Annotations after a merge

A local edit keeps an annotation's mark in one piece, but a merge can split it. If two people move one comment to different words at the same time, the merged mark covers both sets of words, with a gap between them. `annotation`, `annotations` and `annotation_ranges` give one range from the mark's first character to its last, so the range includes the gap. `annotations_at` reads the mark itself, so it finds nothing in the gap. If you need the drawing and the range to agree, call `move_annotation` with the range you want. The merge keeps the outer edges where the store put them.

A removal and a move made at the same time leave a mark with no payload, because `move_annotation` writes only the mark and the removal deletes the payload. Right after the merge, the replica takes that mark off, so the removal wins and the comment is gone on every replica ([Undo, history and merging](undo-and-merging.md#repair-after-a-merge)).

## Payloads and side objects

A [`Payload`](https://docs.rs/proseframe/latest/proseframe/model/struct.Payload.html) is the instance's metadata, a map of scalars, maps and lists in a side object beside the text. Instances have separate names rather than a shared per-family registry. If two replicas create the same named registry concurrently, its objects conflict. Separate names avoid that conflict. Tables do the same ([Tables](tables.md)).

This page left out how atoms and annotations are drawn ([Draw comments with a view extension](../how-to/annotations-extension.md), [Add custom blocks and inline atoms](../how-to/custom-blocks-and-atoms.md)). [Undo, history and merging](undo-and-merging.md) is the page to read next.
