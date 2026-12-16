# First-line indent

Dawson asked for it on 2026-11-23. The Settings window already had a First-line indent row
(0 to 6 characters) that saved a value nothing drew. Proseframe was parked and was reopened for
this feature only.

## What it does

`Typography::first_line_indent` (logical pixels) sets the first row of a paragraph in from the
paragraph's left edge, as CSS `text-indent` does. The rows after it keep to the edge, and the
first row wraps that much sooner. `BlockStyle::first_line_indent` carries it per block.

| Block | Takes it |
| --- | --- |
| A paragraph set as body text (any type the schema sets as body) | yes |
| The first paragraph of the document, and a paragraph right after a heading | no, unless `Typography::indent_openings` is set |
| A paragraph in a quotation | yes, measured from the quotation's inset |
| Each part of a block drawn as parts (`BlockParts`: transcript turns) | yes, each part's first row |
| The row after a line break inside a paragraph | no |
| A heading, a code block | no |
| A list item, and any block inside one | no: the marker marks its first line |
| A paragraph in a table cell | no: a cell is too narrow for it |

Chosen, not decided (his words were silent):

- An indent wider than half the paragraph's text width is set at half of it, so the first row
  always keeps room for words. CSS would let the first word run out of the column instead.
- Zero, a negative length and NaN set nothing in. A hanging indent is its own setting, on a
  node view's insets ([hanging-indent.md](hanging-indent.md)).
- Atom blocks (an image, a rule, a transcript's speaker label) do not count when looking
  back for a heading: the paragraph after them still opens. So the first paragraph of a
  transcript, after its first speaker label, starts flush, and a paragraph after a later label
  keeps the indent.
- A block drawn as parts that opens starts all its parts flush, not only the first. Transcript
  turns are one part per block, so they never show the difference.
- `Typography::indent_openings` (default false) indents opening paragraphs too, as CSS
  `text-indent` on each `<p>` does. Meaning leaves it off.
- The empty hint (placeholder text in an empty editor) is indented like the paragraph it
  stands in, so the caret and the hint start at the same place.
- Right to left: a right-to-left paragraph's first line is set in from the right
  ([bidi.md](bidi.md)).

## How

The layout shapes each paragraph's first paragraph line at `wrap_width - indent` to find where
the first row ends, shapes that row on its own with no wrap limit, and shapes the rest of the
paragraph at the full width (`shape_paragraph` in `view/layout.rs`, inside `shape_parts`, which
already shaped parts one at a time). A paragraph whose first line fits in one row is shaped once.
One that wraps is shaped about twice: the probe, then the row and the rest.

The first row's `LineFragment::xs` count the indent. Every geometry query already reads
`text_x + xs`, so hit testing, the caret, selections, glyph rects, decorations, atoms, line clamp
and accessibility follow it with no change. Painting is the one place that reads the shaper's own
glyph positions, so `BlockLayout::line_left(line)` says how far right to paint each paint line.

## Opening paragraphs

Dawson decided on 2026-11-23 that the first paragraph of a document or transcript, and any
paragraph directly after a heading, start flush. Every other paragraph keeps the indent.

The layout keeps an `opens` flag on each block slot, set in the same walk that numbers list
items (`refresh`): a block opens when it is the first block, or the nearest block before it
that is not an atom is a heading. An edit visits the blocks it changed and walks on while a
block's flag changes, so making or unmaking a heading relays out only the paragraph it
opens, past any atoms between. `layout_block_as` sets an opening paragraph's
`first_line_indent` to zero.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: nothing is stored |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: they never see the indent |
| GPUI front end | one term: `paint_block_text` adds `line_left` (`gpui/glyphs.rs`) |
| egui front end | none of its own: it paints through the toolkit seam, which adds `line_left` (`view/seam/toolkit.rs`) |
| Cosmic renderer | none: `BlockText::lines` adds `line_left` and `SkiaSurface` paints there (`proseframe-cosmic/src/surface.rs`) |
| `row_glyphs` (reflow motion, extensions) | one term (`view/glyphs.rs`) |
| A third-party front end | add `line_left` where it paints a paint line (`docs/integrations/write-a-front-end.md`) |

Opening paragraphs cost no adapter anything: the flag and the rule live in the layout core
(`view/layout.rs`), and a front end paints them through the same `line_left`, which is zero.

## In Meaning

`editor_look::ReadingStyle::first_line_indent_chars` (the Settings thread) carries the Sources
text set's indent in characters. `source_coding::restyle_reading` turns it into pixels with the
width of "0" in the reading face at the reading size (CSS's `ch`, which the canvas uses) and sets
`Typography::first_line_indent`. Source pages and transcripts both restyle through it, so both
follow the setting as it changes.
