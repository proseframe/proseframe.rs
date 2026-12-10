# Align paragraphs

Center a title, set a date line against the right edge, or justify a paragraph so both its edges are straight.

Alignment belongs to a block, the way a heading's level does. It is saved with the document, merges like any other block setting, and comes in and goes out with Word and the web. A block without it is set at the start, so documents made before you used it read and save exactly as they did.

## Set it

Run `Command::SetAlignment` with one of the five values. It sets every block the selection touches, and every selected cell's blocks over a selection of table cells.

```rust
use proseframe::document::{Initial, Memory, Profile, Session};
use proseframe::engine::Command;
use proseframe::model::{Alignment, Fragment, Schema, builtin};
use proseframe::{Document, SurfaceConfig};

// A title and a paragraph.
let content = Fragment::build(|f| {
    f.heading(1, "Field notes");
    f.paragraph().text("The hedge on the lane was cut and laid this spring.");
});
let profile = Profile::new("notes", Schema::builtin(), SurfaceConfig::rich_text());
let doc = Document::create(Memory, profile, Session::new("p-17"), Initial::new().content(content))?;

// Select both and center them, then read the title's alignment back, as a toolbar would.
doc.execute(Command::SelectAll)?;
doc.execute(Command::SetAlignment(Alignment::Center))?;
let title = doc.read(|read| read.first_block().kind().clone())?;
let alignment = title
    .attr(builtin::ALIGN)
    .and_then(|value| Alignment::try_from(value).ok())
    .unwrap_or_default();
assert_eq!(alignment, Alignment::Center);
# Ok::<(), proseframe::document::Error>(())
```

| Value | Rows | CSS | Word |
|---|---|---|---|
| `Start` | from the start edge | `text-align: start` (left) | Left |
| `Center` | centered | `center` | Center |
| `End` | against the end edge | `end` (right) | Right |
| `Justify` | spread to both edges, the last row at the start | `justify` | Justify |
| `JustifyAll` | every row spread, the last one too | `justify-all` | Distributed |

`Start` takes the setting away rather than storing it, so a block set back to the start is stored as it was before. A toolbar button reads its state from the blocks under the selection, as above, and asks `doc.can(&Command::SetAlignment(…))` whether to be enabled.

The values are logical: start and end, not left and right. The start of a left-to-right paragraph is its left, and of a [right-to-left](right-to-left-text.md) paragraph its right, so an Arabic paragraph set at its start sits against the right edge with nothing different stored.

## Which blocks take it

Paragraphs, headings and list items take an alignment, including those in a quotation and in a table cell. A code block keeps to the start, and `SetAlignment` leaves it alone among the blocks it changes. With only code blocks under the selection, the command answers `NotThisHandler`, and on a surface with formatting off, `FormattingDisabled`.

Your own text block type takes an alignment when it declares the `align` attribute with the same five values:

```rust
use proseframe::model::{AttrKind, AttrSpec, BlockSpec, Schema};

// A caption block that can be centered.
let values = ["start", "center", "end", "justify", "justify-all"];
let align = AttrSpec::new("align", AttrKind::Enum(values.map(str::to_owned).to_vec()))
    .with_default("start");
let mut schema = Schema::builtin();
schema.add_block(BlockSpec::text("caption").attr(align))?;
# Ok::<(), proseframe::model::SchemaError>(())
```

A block keeps its alignment when you press Enter in it, change its type (a centered paragraph made a heading stays centered) or put it in a list, as long as its new type takes an alignment too.

## Justified rows

A justified row is spread by widening the spaces between its words, never the gaps between letters. Three kinds of row stay at the start: the last row of a paragraph, a row that ends at a line break (Shift-Enter), and a row with no space in it. `JustifyAll` spreads the last row and a row before a line break too.

In a narrow column a row may hold only two or three words, and spreading it opens wide gaps. `Typography::justify_stretch_limit` caps how much wider than usual a space may grow, as a multiple of the font size (default 0.5). A row that would need more is left at its start instead. `JustifyAll` asks for every row spread, so the cap does not apply to it.

```rust
use proseframe::view::typography::Typography;

// Never leave a row ragged, however wide its spaces grow.
let mut typography = Typography::default();
typography.justify_stretch_limit = f32::INFINITY;
```

Clicks, the caret, selections, underlines and the accessibility tree follow aligned and justified rows. A front end paints them through `BlockLayout::line_left`, the same term it adds for an indent.

## Paste and copy

Paste reads alignment from Word, Google Docs and web pages: `text-align` in a block's style, the older `align` attribute Word writes as well (`<p class=MsoNormal align=center style='text-align:center'>`), and an alignment set on a `<div>` or a table cell around the block. `left` and `right` are physical: in a right-to-left block `right` is its start and `left` its end, and copy writes a right-to-left block's end as `text-align: left`. `text-align-last: justify`, and Word's `text-justify: distribute-all-lines`, make `JustifyAll`. Copy writes `style="text-align:…"` on each aligned block, which those apps read back. A surface with formatting off drops pasted alignment, as it drops bold.

## Keys

Proseframe binds no key to alignment. Bind `SetAlignment` to the keys your app uses, with a feature's `key` or in your keymap.

## See also

- [Commands](../reference/commands.md#blocks-and-lists)
- [Style the editor](style.md)
- [Build a toolbar](build-a-toolbar.md)
