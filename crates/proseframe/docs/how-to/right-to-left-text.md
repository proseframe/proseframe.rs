# Write right to left

Edit Arabic, Hebrew, Persian or Urdu, quote a participant's words in one of them inside an English paragraph, or set an English phrase inside a Hebrew one. Proseframe orders every row by the Unicode Bidirectional Algorithm (UAX #9), as a browser does.

## A paragraph's direction

A text block's direction belongs to the block, as its alignment does. It is saved with the document, merges like any other block setting, and comes in and goes out with Word and the web.

| Value | The paragraph | HTML |
|---|---|---|
| `Auto` (no attribute) | runs the way its first strong letter does: right to left for a Hebrew or Arabic letter, left to right for any other letter, left to right with neither | `dir="auto"` |
| `Ltr` | left to right | `dir="ltr"` |
| `Rtl` | right to left | `dir="rtl"` |

A block without the setting is `Auto`, so a Hebrew paragraph reads right to left with nothing set, and a document made before you used it reads and saves exactly as it did. Set it when the first letter would choose wrong: a Hebrew paragraph that opens with an English name, or an empty paragraph where someone is about to write Arabic.

Run `Command::SetTextDirection`. It sets every text block the selection touches, and every selected cell's blocks over a selection of table cells. `Auto` takes the setting away.

```rust
use proseframe::document::{Initial, Memory, Profile, Session};
use proseframe::engine::Command;
use proseframe::model::{Fragment, Schema, TextDirection, builtin};
use proseframe::{Document, SurfaceConfig};

// A Hebrew paragraph that opens with an English word.
let content = Fragment::build(|f| {
    f.paragraph().text("Proseframe \u{5d4}\u{5d5}\u{5d0} \u{5db}\u{5dc}\u{5d9} \u{5dc}\u{5e0}\u{5d9}\u{5ea}\u{5d5}\u{5d7}");
});
let profile = Profile::new("notes", Schema::builtin(), SurfaceConfig::rich_text());
let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new().content(content))?;

// Its first strong letter is English, so it reads left to right until it is set.
doc.execute(Command::SelectAll)?;
doc.execute(Command::SetTextDirection(TextDirection::Rtl))?;
let block = doc.read(|read| read.first_block().kind().clone())?;
let direction = block
    .attr(builtin::DIR)
    .and_then(|value| TextDirection::try_from(value).ok())
    .unwrap_or_default();
assert_eq!(direction, TextDirection::Rtl);
# Ok::<(), proseframe::document::Error>(())
```

A toolbar reads a block's setting as above and asks `doc.can(&Command::SetTextDirection(…))` whether to be enabled. The direction is not formatting: a surface with formatting off still takes it, as it takes a pasted language.

## What follows the direction

In a right-to-left paragraph:

- The start is the right. `Alignment::Start` sets rows against the right edge, `End` against the left, and a justified paragraph's last row starts at the right. Nothing stored changes: alignment was always start and end.
- A first-line indent sets the first row in from the right, and a hanging indent hangs the other rows from the right.
- A list item's indent and its marker are on the right, and the marker reads as its paragraph does: a numbered Hebrew item shows `.1` to the right of its text.
- An empty paragraph's caret sits at the right.

A code block without a direction reads left to right whatever its first letter.

## Mixed text

Each row is ordered on its own after the paragraph is wrapped, as UAX #9 asks. An English paragraph that quotes a Hebrew phrase shows the phrase right to left in its place; numbers inside right-to-left text read left to right; a bracket in right-to-left text is drawn mirrored, so `(שלום)` keeps its parentheses around the word. Words wrap where they always did: direction never changes where a row breaks.

## The caret, clicks and selection

A click lands on the character under the pointer, at its nearer edge. Where a row changes direction, one position in the text has two places on screen: after the last English letter and before the first Hebrew one. The caret goes on the side of the character it belongs to, which is where the next letter you type would go, and a click on either side puts it there.

A selection is a stretch of the text, so across a change of direction it shows as several pieces on one row, as in a browser.

Left and Right move the caret on screen: Left always moves it left, a character at a time, and where a row changes direction it stops on both sides of the change. Off the end of a row it goes on to the next row in reading order. The other keys move through the text, with left and right read through the paragraph's direction, so a selection is always one stretch of the text:

| Keys | In a left-to-right paragraph | In a right-to-left paragraph |
|---|---|---|
| Shift-Left, Shift-Right | extend backward, forward | extend forward, backward |
| Alt-Left, Alt-Right (Ctrl off a Mac) | a word backward, forward | a word forward, backward |
| Cmd-Left, Cmd-Right | to the row's start, end | to the row's end, start |
| Home, End | to the row's start, end | to the row's start, end |

After you type a letter where the text changes direction, the caret stays beside it, so the next letter goes beside it too.

Accessibility reports each run of a row in one direction, split where the direction changes, with its text in reading order, so a screen reader reads a Hebrew phrase inside an English sentence as Hebrew.

## Paste and copy

Paste reads a block's `dir` (Word writes it as `dir=RTL`) and CSS `direction`, on the block or on an element around it. A `dir` on an inline element is not read. `rtl` is kept; `ltr` is kept only where the block's own text would read right to left, so the `dir="ltr"` Google Docs writes on every paragraph stores nothing. A pasted `text-align: right` in a right-to-left block is its start and `left` its end, so Word's right-aligned Hebrew paragraph pastes at the start.

Copy writes `dir="rtl"` or `dir="ltr"` for a block that has the setting, and `dir="rtl"` for an `Auto` block whose text reads right to left, which Word, Google Docs and browsers read. A right-to-left block set at its end is written `text-align: left`.

## Your own block types

A text block type takes a direction when it declares the `dir` attribute with the three values:

```rust
use proseframe::model::{AttrKind, AttrSpec, BlockSpec, Schema};

// A caption that can be set right to left.
let values = ["auto", "ltr", "rtl"];
let dir = AttrSpec::new("dir", AttrKind::Enum(values.map(str::to_owned).to_vec()))
    .with_default("auto");
let mut schema = Schema::builtin();
schema.add_block(BlockSpec::text("caption").attr(dir))?;
# Ok::<(), proseframe::model::SchemaError>(())
```

A block type without it reads `Auto`. A block keeps its direction when you press Enter in it, change its type or put it in a list, as long as its new type takes a direction too.

## Fonts

The reading face rarely has Hebrew or Arabic letters, so the shaper falls back to a face that does. On macOS GPUI's text system falls back to the system's faces; give the font fallbacks of your own with a font builder (`proseframe::gpui::fonts::set_font_builder`) to choose them.

## Front ends

GPUI on macOS and the cosmic-text renderer shape each run in its direction, with joining and mirroring. egui draws Hebrew and Arabic words right to left, Arabic joined, once you add a face that has them (its bundled faces do not). Two things it cannot do: a line set in one face that has both the letters and the spaces between them stays on one row, wider than the column, and a bracket from another face than the letters beside it is drawn unmirrored.

## See also

- [Align paragraphs](align-text.md)
- [Number lists](number-lists.md)
- [Commands](../reference/commands.md#blocks-and-lists)
