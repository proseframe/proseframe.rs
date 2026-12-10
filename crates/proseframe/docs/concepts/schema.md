# Schema: blocks and marks

Learn what a document may hold and how each block type and mark behaves.

A [`Schema`](https://docs.rs/proseframe/latest/proseframe/model/struct.Schema.html) lists the block types and mark types a document may hold, with a spec for each. Each spec tells the engine how its type behaves, so custom types use the same editing code as built-in types.

## Why a schema

A store accepts any block type and any mark name, so nothing stops a writer from storing a block of type `callout`. The engine needs to know what Enter does there. It reads one [`BlockSpec`](https://docs.rs/proseframe/latest/proseframe/model/struct.BlockSpec.html) per block type and one [`MarkSpec`](https://docs.rs/proseframe/latest/proseframe/model/struct.MarkSpec.html) per mark type. It uses these specs rather than hard-coded type names. Every write is checked, and an undeclared attribute or unknown type is refused with a `SchemaError`.

## The built-in schema

`Schema::builtin` is the default. Its block types are `paragraph`, the default; `heading`, with a `level` attribute from 1 to 6; `blockquote` and `table`, both containers; `code-block`, with a `language` attribute; `unordered-list-item` and `ordered-list-item`; and the block atoms `horizontal-rule` and `image`. Its marks are `bold`, `italic`, `underline`, `strikethrough`, `superscript`, `subscript`, `small-caps`, `code` and `link`, the last with an `href` attribute. Superscript and subscript exclude each other: setting one on text takes the other off. The `builtin` module holds these names as constants; it declares no instanced families.

This sample adds a text block with one attribute and a plain mark, then uses both. Change the attribute on the last line to `tone` and the call succeeds.

This sample shows an earlier API and will be rewritten for 0.3.

```rust,ignore
// src/schema.rs
use proseframe::model::{AttrKind, AttrSpec, Block, BlockSpec, Document, Mark, MarkSpec, Schema};

let mut schema = Schema::builtin();
// A callout keeps its type on Enter, like a paragraph, and carries a tone.
let tone = AttrSpec::new("tone", AttrKind::Str).with_default("note");
schema.add_block(BlockSpec::text("callout").attr(tone)).unwrap();
schema.add_mark(MarkSpec::flag("highlight")).unwrap();

let mut document = Document::in_memory_with_schema(schema);
document.insert(1, "Bring a map.").unwrap();
document.set_block_type(0, Block::new("callout").with_attr("tone", "warning")).unwrap();
document.set_mark(7..10, &Mark::flag("highlight"), true).unwrap();

assert_eq!(document.block_at(1).block.str_attr("tone"), Some("warning"));
assert!(document.marks_at(7).contains(&Mark::flag("highlight")));
// An attribute the spec does not declare is refused, not stored.
assert!(document.set_block_type(0, Block::new("callout").with_attr("color", "red")).is_err());
```

On an Automerge document the constructor is `Document::with_schema`.

## Block specs

Use `BlockSpec::text` for a block that holds text, `BlockSpec::atom` for one without text, and `BlockSpec::container` for one that contains other blocks.

`enter` says what Enter creates: the same type, the default block, or a line break. `enter_on_empty` says whether Enter in an empty block splits it or lifts it out of its innermost parent. `backspace_at_start` is `Join` by default and `Lift` for list items. `list` gives a bullet or number role, `block_rules` lets prefix rules such as `# ` retype the type, `rules_inside` lets them fire in a container's blocks, `code_like` turns off mark and typography rules, `can_be_parent` admits the type to parent chains, and `attr` declares an attribute with kind and default.

## Nesting and parent chains

A block's parents are the containers it is inside, outermost first ([Documents and positions](documents.md#blocks-and-markers)). List items may also be parents, so a nested item's parents name the items above it; the schema checks that each name in a chain may be a parent. A merge can leave a chain naming a parent that no longer encloses the block; the model repairs that on open and after every merge, outside undo.

## Mark specs

`MarkSpec::flag` makes an on-off mark. `MarkSpec::with_attr` makes one whose value is an attribute, such as a link's `href`. `inclusive` says whether typing at the mark's edge carries the mark; every built-in mark is inclusive, `code` and `link` included. `exitable`, on `code` and `link`, lets ArrowRight at the end of a block leave the mark. `keep_on_split`, off for `link`, carries the mark into the block Enter makes. `excludes` names marks removed when this one is applied, and `toggle_extends_empty_range`, on for `link` alone, makes toggling off at a caret clear the whole run.

## Mark expansion

Inclusivity controls the marks on your next typed character. Expansion controls whether text another replica inserts at a mark's edge joins that mark. The store fixes expansion when the mark is written. [`Expansion::After`](https://docs.rs/proseframe/latest/proseframe/model/enum.Expansion.html) is the default for formatting; `None`, `Before` and `Both` are the alternatives. `Document::configure_expansion` overrides the schema for one document; set it before you mark anything.

## Instanced families

An instanced family is a mark type whose every occurrence is its own mark named `family:id`, with its metadata in a side object of the same name. `MarkSpec::annotated` makes a family of range annotations and `MarkSpec::atomic` a family of inline atoms; both force `Expansion::None`, so call them last. A family name cannot contain a colon.

## Unknown types

A document can hold a block type its schema has no spec for, written by another replica or opened under a smaller schema. Such a block remains readable and editable. Enter continues its type, Backspace joins it, and no input rule retypes it. An unknown mark retains its value as a string under the attribute named by `UNKNOWN_MARK_ATTR`.

## Link protocols

Every schema accepts web, mail and phone links. `Schema::add_link_protocol` adds a scheme such as `obsidian`, which the clipboard, the link commands and the autolink rules then accept. A scheme that is not a letter followed by letters, digits, `+`, `.` or `-` is refused.

This page left out how a custom block is drawn and how a mark gets a shortcut; [Add custom blocks and inline atoms](../how-to/custom-blocks-and-atoms.md) and [Add a mark, a shortcut, an input rule and a command](../how-to/formatting-and-shortcuts.md) cover those. [Inline atoms, block atoms and annotations](atoms-and-annotations.md) is the page to read next.
