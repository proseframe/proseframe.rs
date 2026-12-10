# Number lists

Start a numbered list at 4, keep counting past a paragraph that interrupts a list, or set a nested outline as 1. / a. / i.

A numbered item's start number and continued numbering belong to the document, as a heading's level does, and so does a list's own marker style. They are saved with the document, merge like any other block setting, and come in and go out with Word and the web. The marker each depth shows when a list names none is style, in `Typography`. A document made before you used any of this reads and saves exactly as it did.

## Start a list at a number

Run `Command::SetListNumbering` with a `ListNumbering`. It sets the first numbered item the selection touches.

```rust
use proseframe::document::{Initial, Memory, Profile, Session};
use proseframe::engine::Command;
use proseframe::model::{Block, BlockType, Fragment, ListNumbering, Schema, builtin};
use proseframe::{Document, SurfaceConfig};

// Three steps of a numbered list.
let content = Fragment::build(|f| {
    for step in ["Measure the beds.", "Turn the compost.", "Order seed."] {
        f.block(Block::from(BlockType::ordered(0))).text(step);
    }
});
let profile = Profile::new("steps", Schema::builtin(), SurfaceConfig::rich_text());
let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new().content(content))?;

// Number them from 4, then read the first item's start back, as a toolbar would.
doc.execute(Command::SelectAll)?;
doc.execute(Command::SetListNumbering(ListNumbering::StartAt(4)))?;
let first = doc.read(|read| read.first_block().kind().clone())?;
assert_eq!(first.int_attr(builtin::START), Some(4));
# Ok::<(), proseframe::document::Error>(())
```

| Value | The item's number | HTML | Word |
|---|---|---|---|
| `Counted` | one more than the item before it at its depth, or 1 when it begins a list | none | none |
| `StartAt(n)` | `n`; the items after it count on from it | `<ol start>` on a list's first item, `<li value>` on another | Restart numbering, Set numbering value |
| `Continue` | where it begins a list, one more than the last numbered item at its depth before it | none (copy writes the number it shows as `start`) | Continue numbering |

A list begins after a block that is not a list item, and a nested list begins under each new parent item. `Continue` looks back past paragraphs, headings and bulleted lists to the last numbered item at the same depth, so numbered questions with notes between them keep counting. On an item that does not begin a list it changes nothing, since that item counts on anyway.

`Counted` takes the setting away from every numbered item the selection touches, so they count on as items with none do. An item split off by Enter counts on from the one before it and takes neither setting. When two people set the same item at once, one to a number and one to continue, the number wins.

## Choose a list's markers

Run `Command::SetListMarker` with a `ListMarker`, or `None` to go back to the page's marker. It sets every item of each list the selection touches: the touched item and the items of the same type at its depth before and after it, up to a block that is not a list item or an item further out.

```rust
use proseframe::document::{Initial, Memory, Profile, Session};
use proseframe::engine::Command;
use proseframe::model::{Block, BlockType, Fragment, ListMarker, Schema, builtin};
use proseframe::{Document, SurfaceConfig};

let content = Fragment::build(|f| {
    f.block(Block::from(BlockType::ordered(0))).text("Setting");
    f.block(Block::from(BlockType::ordered(0))).text("Findings");
});
let profile = Profile::new("outline", Schema::builtin(), SurfaceConfig::rich_text());
let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new().content(content))?;

// Number the list I., II., III.
doc.execute(Command::SetListMarker(Some(ListMarker::UpperRoman)))?;
let first = doc.read(|read| read.first_block().kind().clone())?;
let marker = first.attr(builtin::MARKER).and_then(|value| ListMarker::try_from(value).ok());
assert_eq!(marker, Some(ListMarker::UpperRoman));
# Ok::<(), proseframe::document::Error>(())
```

| Marker | Shows | CSS `list-style-type` | HTML `type` |
|---|---|---|---|
| `Decimal` | 1. 2. 3. | `decimal` | `1` |
| `LowerAlpha` | a. b. … z. aa. | `lower-alpha` | `a` |
| `UpperAlpha` | A. B. … Z. AA. | `upper-alpha` | `A` |
| `LowerRoman` | i. ii. iii. iv. | `lower-roman` | `i` |
| `UpperRoman` | I. II. III. IV. | `upper-roman` | `I` |
| `Disc` | • | `disc` | `disc` |
| `Circle` | ◦ | `circle` | `circle` |
| `Square` | ▪ | `square` | `square` |

Numbered items take the five number styles and bulleted items the three bullets, so a number style leaves bulleted items alone and a bullet leaves numbered ones alone. With no touched list that takes the marker, the command answers `NotThisHandler`. A Roman numeral past 3999, and a letter at 0, are shown in decimal, as browsers show them. Enter gives the new item the marker of the item it was split from.

## The page's markers per depth

A list that names no marker shows the page's marker for its depth. `Typography::number_markers` and `Typography::bullet_markers` hold the markers of depths 0, 1 and 2, and deeper lists repeat them from the start: 1. a. i. for numbers and disc, circle, square for bullets by default, as Word and Google Docs set them. The disc is the face's own bullet; the GPUI, egui and cosmic front ends draw the circle and the square as shapes sized to it, so a face without those characters does not borrow a larger one from another face.

```rust
use proseframe::model::ListMarker;
use proseframe::view::typography::Typography;

// Outlines in the legal style: I., A., 1.
let mut typography = Typography::default();
typography.number_markers = [ListMarker::UpperRoman, ListMarker::UpperAlpha, ListMarker::Decimal];
```

Markers sit outside the text, right-aligned against it, as CSS's outside markers do. The accessibility tree announces each list item's marker, with its number, as the description of its first text run.

## Your own list types

Your own list item type takes a marker, a start number and continued numbering when it declares the `marker`, `start` and `continue` attributes as the built-in numbered item does: `marker` an enum of the style names above, `start` an integer from 0, `continue` a boolean.

## Paste and copy

Paste reads `<ol start>`, `<li value>`, `<ol type>` and `list-style-type` (or the `list-style` shorthand) on a list or an item, an item's own winning over its list's. A pasted marker that is the default for its depth is not stored, so lists from Google Docs and Notion, which name every marker, keep following the page's markers.

Word writes a list as paragraphs with the marker as text, so paste reads the marker. A list that starts at 4 in Word starts at 4. Where Word continues a list past a paragraph between its items, the item continues. Letters and Roman numerals keep their style.

Copy writes the start, `type` and `list-style-type` on each list, `value` on an item that restarts the count, and on an item that continues, the number it shows as `start`, so Word and browsers show the same numbers. When a copy holds more than one block, its plain text starts each whole list item with the marker it shows: `1. `, `a. `, `• `.

## See also

- [Commands](../reference/commands.md#blocks-and-lists)
- [Style the editor](style.md)
- [Build a toolbar](build-a-toolbar.md)
