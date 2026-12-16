# Hanging punctuation

Item 17 of the [CSS text audit](css-text-audit.md): CSS's `hanging-punctuation: first last
allow-end` (and `force-end`). Meaning's case: an opening quotation mark at the start of a quoted
passage or a participant's quoted words hangs into the margin, so the text's edge looks straight.
The user guide is the "Hanging punctuation" section of
[`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

## What it is

Style, not document content, set per block kind as [spacing](spacing.md) is. Nothing is stored,
so paste and copy carry nothing.

| Item | What |
| --- | --- |
| `view::typography::HangingPunctuation { first, last, end }` | which punctuation hangs; all off by default |
| `view::typography::HangEnd` | `Never` (default), `Allow`, `Force`: when a stop or comma at a row's end hangs |
| `Typography::body_hanging_punctuation` | paragraphs, list items and any other block that is not a heading or code |
| `Typography::heading_hanging_punctuation: [HangingPunctuation; 6]` | heading levels 1 to 6 |
| `BlockStyle::hanging_punctuation` | the block's resolved value; none in a code block |

No new method on the document, the editor, the view, the layout or an adapter trait, and no
layout internal made public.

| Part | Hangs | Characters |
| --- | --- | --- |
| `first` | an opening bracket or quote that is the block's first character, before the start edge of its first row | Unicode `Ps`, `Pi`, `Pf`, `'` and `"` |
| `last` | a closing bracket or quote that is the block's last character but whitespace, past the end edge of its row | Unicode `Pe`, `Pi`, `Pf`, `'` and `"` |
| `end: Allow` | a stop or comma that ends a row, only when its word would not fit otherwise | `.` `,` U+060C U+06D4 U+3001 U+3002 U+FE50–U+FE52 U+FF0C U+FF0E U+FF61 U+FF64, as CSS lists them |
| `end: Force` | every stop or comma that ends a row | the same |

At most one character hangs at each end of a row, as CSS says. A hung character does not count
toward its row's width for wrapping, for an aligned row's slack or for justification, and it
overhangs the column. The caret, hit testing, selections, decorations, `row_glyphs` and
accessibility bounds follow it where it is drawn.

## How the layout does it

**`first`** is the [first-line indent](first-line-indent.md)'s seam. `shape_parts` shapes the
block's opening character alone once to measure it, and the first row's offset becomes the
indent less that width (`Indent::opening`, `view/layout.rs`, row 0 only; a part's first row keeps
the plain indent). So the row wraps in that much more room, its `xs` start that far left, and
`BlockLayout::line_left` paints it there. It hangs from wherever the row starts: past a first-line
indent, or at the edge when the block has a [hanging indent](hanging-indent.md). Alignment needs
nothing more: the row's room and its width both count the quote, so its slack is the text's.

**End hangs** (`last`, `allow-end`, `force-end`) are in `view/layout/hung.rs`:

1. Wrapping. A block with an end hang wraps through `greedy_line` (`view/layout/hyphenated.rs`),
   the loop hyphenation already used, which now also asks at each row break whether the next
   word fits on the row without its final character when that character may hang. If it does,
   the word is pulled back onto the row, as a hyphenated piece would be, and the rest is wrapped
   again. Balance and hyphenation go through the same loop, so they see it too.
2. Alignment. `settle` (`view/layout/aligned.rs`) leaves a row's hung last character out of its
   width: `last` and `force-end` always, `allow-end` only when the row is wider than its room
   with it.
3. Direction. In a block that reorders, an end hangs only where its bidi level is the
   paragraph's (`Ends::at_levels`, from the levels `bidi::Paragraph` already resolves): a stop
   inside a run of the other direction is not at the row's end on screen. A right-to-left
   paragraph mirrors its rows ([bidi.md](bidi.md)), so its opening quote hangs on the right and
   its closing quote and stops on the left with no code of their own.

A block without hanging punctuation takes the path it always took. Shots of 16 Proseframe stories,
light and dark, are byte for byte the same before and after, and differ when hanging is turned on
by default.

### What it costs

Counted in calls to `Shaper::shape`: `first` adds one, for the opening character, and only when a
block starts with one. A block with an end hang whose text needs none wraps as before, a
paragraph line shaped once. Each word pulled back costs up to three shapes (the rows before it,
the row, the rest), the same as a hyphenated break.

### Found on the way

On macOS, CoreText shaping a right-to-left row on its own that ends in a space gives the space's
width to one of the row's letters. The first-line indent's seam shapes the first row alone, so
that row came back a space wider than the wrap measured it: with a hung quote it overflowed and
was not justified. The layout now shapes the first row without its trailing spaces and takes
their widths from the wrap (`first_row_alone`, `view/layout.rs`). With a first-line indent alone,
only the caret after that trailing space moved.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: style, not document data |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: they shape what they shaped before, and the opening character alone |
| GPUI fork | none |
| GPUI front end | none: `paint_block_text` paints at `line_left` (`gpui/glyphs.rs:350`) |
| egui front end | none: the toolkit seam adds `line_left` (`view/seam/toolkit.rs:240`) |
| Cosmic renderer | none: `SkiaSurface` paints each line where `BlockText::lines` places it, `line_left` included (`proseframe-cosmic/src/surface.rs`) |
| `row_glyphs`, reflow motion, accessibility | none: `row_glyphs` adds `line_left` (`view/glyphs.rs:127`); the rest read `xs` |
| A third-party front end | none beyond painting at `line_left`, which the first-line indent already asks |

## Tests

- `tests/view/hanging_punctuation.rs`, properties over random quoted text (Latin and Hebrew words,
  stops and commas, opening and closing quotes and brackets), widths, first-line indents, both
  directions and every alignment: with `first` an opening quote is drawn wholly before the start
  edge and the rest of its row starts at it, with `last` a closing quote under end alignment is
  drawn wholly past the end edge and the rest of its row ends at it; every row fits its column
  but for its hung punctuation, and start, center, end, justify and justify-all set the rest
  against the edges as before. Two examples: a word whose comma alone would overflow stays on its
  row with `allow-end` and `force-end` and wraps without, and a last word whose closing quote
  alone would overflow stays on the last row with `last`.
- `crates/proseframe-examples/tests/right_to_left_real_text_system.rs`: on the real text system,
  a justified right-to-left paragraph with a hung opening quote and a first-line indent spreads
  every row but its last from edge to edge.

Each was seen to fail on a mutation of the code it guards.

## Chosen, not decided

- Body and heading levels each have their own value, as spacing does; quotations, list items and
  table cells take body's.
- Nothing hangs by default, in Proseframe and in Meaning.
- `first` hangs only the block's first character, not the first row of each part of a block
  drawn as parts, nor the row after a line break, as CSS hangs only an element's first line.
- An opening quote followed by whitespace, or alone in its block, does not hang, and a closing
  one that is its row's only ink does not either: there is no text edge for it to line up with.
- `last` reads the block's last character that is not whitespace.
- The character sets are CSS's, from Unicode 15's general categories; a straight `'` that
  starts a word (`'tis`) hangs as an opening quote, as CSS says.
- An opening quote hangs even when bidi would draw it away from the start edge; at a block's
  start it always takes the paragraph's direction unless explicit bidi controls say otherwise.
- `TextWrap::Pretty`'s rebreak of a paragraph's last rows does not pull words back for an end
  hang; the rows it makes still fit without one.
- The empty-editor hint never hangs.
- `GlyphRect::first_line_left` stays the text's edge, not the hung quote's.
