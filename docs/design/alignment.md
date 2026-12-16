# Paragraph alignment

Dawson asked on 2026-11-23 for every remaining feature of the [CSS text audit](css-text-audit.md)
in Proseframe. This is the first: items 4 (left, center, right) and 16 (justify, and the last
line of a justified paragraph). The user guide is
[`crates/proseframe/docs/how-to/align-text.md`](../../crates/proseframe/docs/how-to/align-text.md).

## What it is

A text block's `align` attribute (`model::builtin::ALIGN`) holds a `model::Alignment`, stored as a
string:

| Value | Rows | CSS | Word `w:jc` |
| --- | --- | --- | --- |
| `start` (absent) | from the start edge | `start`, `left` | `start`, `left` |
| `center` | centered | `center` | `center` |
| `end` | against the end edge | `end`, `right` | `end`, `right` |
| `justify` | spread, the last row and a row before a line break at the start | `justify` | `both` |
| `justify-all` | every row spread | `justify-all`, or `justify` with `text-align-last: justify` | `distribute` |

The values are logical so the right-to-left work (audit item 10) can flip them without a
document change. An absent attribute is the start, and `SetAlignment(Start)` removes it, so a
document that never used alignment loads and saves byte for byte as before (tested).

The built-in schema gives it to paragraphs, headings and both list items, in quotations and
table cells too. A code block does not take it. Meaning's schemas start from `Schema::builtin`,
so Meaning's paragraphs and headings have it; its own text blocks (a figure caption, a reference
entry, a math block) do not until their schema declares the attribute.

## The API

| Item | What |
| --- | --- |
| `model::Alignment` | the enum, `Default` (start), `From<Alignment> for AttrValue`, `TryFrom<&AttrValue>` |
| `model::builtin::ALIGN` | the attribute key, `"align"` |
| `engine::Command::SetAlignment(Alignment)` | sets every touched text block that declares it; every selected cell's blocks over a cell selection; `Writes::Formatting` |
| `view::typography::Typography::justify_stretch_limit` | how much wider than its natural width a justified space may grow, in ems (default 0.5) |

No new method on the document, the view or the layout. A toolbar reads a block's alignment from
the blocks under the selection (`Alignment::try_from` on the attribute) and asks `can` for the
enabled state. `Editor::is_block_active` (internals) given a block with no type name matches any
type with those attributes, TipTap's `isActive(attributes)`.

## How the layout does it

`view/layout/aligned.rs`, called at the end of `shape_parts`, after the paragraph is wrapped as
it always was (alignment never changes where rows break):

1. Each row's slack is the room it was wrapped in (`text_width` less its first-line or hanging
   indent) less its ink, the width up to its last character that is not whitespace. A trailing
   space hangs past the edge, as CSS hangs it.
2. Center moves the row's `xs` by half the slack, end by all of it. Justify widens each space
   between the row's first and last ink by slack ÷ spaces. The last row of a paragraph line, a
   row before a hard break, the row before a part's cut, a row with no space and a row whose
   spaces would grow past `justify_stretch_limit` are left at the start. Justify-all spreads every
   row with a space, whatever the limit.
3. Every geometry query reads `text_x + xs`, so the caret, hit testing, selections, decorations,
   glyph rects and accessibility follow with no change.
4. For paint, each row is shaped again on its own with no wrap limit, one paint line per row, and
   a justified row word by word, one paint line per word on the same row, each piece ending with
   its space. `BlockLayout::line_left(line)` returns the row's indent plus the line's place along
   the row, kept in a crate-private list beside `paint`. A front end paints every paint line at
   `line_left`, as it already did for the indents.
5. `row_glyphs` walks every paint line on a row, and reflow motion takes each glyph from the line
   it came from.

Only an aligned block pays: a centered or end-aligned block is shaped once more, a row at a time;
a justified one a word at a time. A start block is shaped as before.

GPUI's `TextAlign` has no justify, and its `WrappedLine::paint` would align rows by its own
measure, not the layout's. Paint lines per row and per word use neither, need no fork patch, and
work the same in egui and cosmic.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: a block attribute written key by key (`model/blocks.rs`, `write_block`), so a peer's alignment and another's heading level both survive a merge (tested on Automerge and Yrs) |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: the layout asks `Shaper::shape` for each row or word with no wrap limit (`view/layout/aligned.rs`) |
| GPUI front end | none: `paint_block_text` already adds `line_left` (`gpui/glyphs.rs`) |
| egui front end | none: the toolkit seam already adds `line_left` (`view/seam/toolkit.rs`) |
| Cosmic renderer | none: `SkiaSurface` paints each line where `BlockText::lines` places it, `line_left` included (`proseframe-cosmic/src/surface.rs`) |
| `row_glyphs` (extensions) | core: walks each paint line of a row (`view/glyphs.rs`) |
| Reflow motion | one term: a glyph's line is the line it came from (`view/reflow/motion.rs`) |
| A third-party front end | none, if it paints every paint line at `line_left`; it must not assume one paint line per row (`docs/integrations/write-a-front-end.md`) |

## Paste, copy and Word

`engine/html.rs` reads `text-align` from a block's style, the legacy `align` attribute (Word
writes both: `<p class=MsoNormal align=center style='text-align:center'>`), and inherits it from
an aligned `<div>`, `<td>` or `<center>`. `align` on a table, image, rule or caption places that
element and is not read as text alignment. `text-align-last: justify` and Word's `text-justify:
distribute-all-lines` make justify-all. Copy writes `style="text-align:center|right|justify"`, and
justify-all as `text-align:justify;text-align-last:justify;text-justify:distribute-all-lines`. A
surface with formatting off drops pasted alignment. A paste into an empty block takes the pasted
block's alignment, as ProseMirror's `replaceRange` replaces an empty block whole.

Meaning's `.docx` reader (`crates/import-parser/src/read/docx.rs`) only pulls paragraph text and
hints for transcript detection; it builds no Proseframe blocks and keeps no formatting, so it does
not map `w:jc`. Meaning writes no `.docx`. The Word round trip is the clipboard's.

## Keys

None bound. The common set (Cmd/Ctrl-Shift-L, E, R, J) is free.

## Chosen, not decided

- One attribute holds all five values, `justify-all` among them, rather than a sibling
  `text-align-last` attribute: Word has only both and distribute, and one value merges as one.
- `start` is stored as no attribute.
- Paragraphs, headings and list items take it; code blocks do not.
- A block keeps its alignment through Enter, a change of type and a list toggle, as TipTap's
  `keepOnSplit` text-align does and Word keeps paragraph formatting.
- `SetAlignment` is a formatting write (refused with `FormattingDisabled` where formatting is
  off); with no block that takes an alignment it answers the existing `NotThisHandler` rather
  than a new rejection.
- Justify widens only U+0020 spaces between a row's first and last ink. A no-break space is not
  widened (an inline atom's placeholder is one).
- `justify_stretch_limit` 0.5 em; justify-all ignores it.
- An empty centered or end-aligned paragraph puts its caret at the center or the end, and the
  empty-editor hint is aligned like the paragraph it stands in.
- `text-justify: inter-ideograph` is read as plain justify. Word writes it for some justified
  paragraphs; it says how a row is spread, not which rows. What Word writes for distribute was
  not checked against Word itself.
- No keys.
