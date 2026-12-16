# Balanced and pretty wrapping

Item 8 of the [CSS text audit](css-text-audit.md): `text-wrap: balance` for headings, titles and
short blocks, and `text-wrap: pretty` so a paragraph does not end on one short word. The user
guide is the "Balanced and pretty rows" section of
[`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

## What it is

Style, not document content, set per block kind as [spacing](spacing.md) is. Nothing is stored,
so paste, copy and a Word round trip have nothing to carry.

| Item | What |
| --- | --- |
| `view::typography::TextWrap` | `Auto` (the default), `Balance`, `Pretty` |
| `Typography::body_wrap` | paragraphs, list items and any other block that is not a heading or code |
| `Typography::heading_wrap: [TextWrap; 6]` | heading levels 1 to 6 |
| `Typography::balance_row_limit` | the most rows, as `Auto` wraps it, a block may have and still balance (default 6, as Chrome) |
| `Typography::pretty_last_row` | how short a last row may be before pretty moves words to it, as a fraction of its room (default 0.25) |
| `BlockStyle::wrap` | the block's resolved wrap; `Auto` in a code block |

Every block is `Auto` by default, so nothing in Meaning changes until it sets one. No new method
on the document, the view or the layout, and no layout internal made public.

## How the layout does it

`view/layout/wrapped.rs`, called from `shape_paragraph` for each part of a block (each piece
between `BlockParts` cuts). An `Auto` block takes the path it always took.

1. The piece is split at its line breaks, and each line is wrapped greedily on its own, with
   the first-line or hanging indent on its first row as before (rows after a line break take the
   hang). A line break is a forced break: each line is balanced or made pretty alone.
2. **Balance.** When the piece's greedy rows number at most `balance_row_limit`, each line of
   two or more rows is wrapped again by bisection on the wrap width, between a lower bound (the
   rows' ink over the row count, less two ems) and the column, keeping the narrowest width that
   gives greedy's row count without breaking a row inside a word more often than greedy did: at
   most 12 steps, stopping when the bracket is 0.5 px wide. A row may end after a space, at a
   hyphen or a soft hyphen, beside an ideograph, or with a drawn hyphen; any other end is inside a
   word. Without that check a narrow column let balance cut a word that fits the column whole
   (`Interdisciplinar` / `y`) or push the space after a word to the start of the next row.
3. **Pretty.** When a line's last row is shorter than `pretty_last_row` of its room, the layout
   reads the break opportunities (after each run of spaces, never inside an inline atom's
   no-break run) and their positions from the greedy rows, and chooses new breaks for the last
   two, then three, then four rows by dynamic programming: every row fits, no row but the last
   is emptier than the widest word on those rows and two spaces (the most a greedy row can be
   left empty), the last row reaches the length, and the rows are as even as they can be (least
   sum of squared gaps). The fewest rows that reach it win. When no choice reaches it, the
   choice that makes the last row longest is taken, if that is longer than greedy's. The rows
   above the tail are shaped again as greedy made them, and each tail row is shaped once on its
   own; a row that comes back wider than its room keeps greedy's rows.
4. `aligned::set_rows` then aligns and justifies the rows against the full column, not the
   width a balanced line was wrapped at. A centered balanced heading stays centered; a justified
   row is spread to both edges.
5. Every geometry query reads the fragments, so the caret, hit testing, selection, decorations,
   `row_glyphs` and accessibility bounds follow the rows with no change. A balanced line's paint
   line carries the shaper's own wrap at the narrower width; a pretty tail row is a paint line of
   its own. Both paint at `BlockLayout::line_left`, as every paint line already does.

Incremental relayout is unchanged: a keystroke lays out its own block again, and only that
block wraps again (tested).

## What it costs

Only a block whose kind is set to `Balance` or `Pretty` pays. Counted in calls to
`Shaper::shape`, per line of such a block, beyond its greedy wrap (one call, or up to three when
the line's first row has a first-line or hanging indent):

| Mode | Extra calls per line, at most | When |
| --- | --- | --- |
| Balance | 12 passes, each one call or up to three | the piece has at most `balance_row_limit` rows and the line two or more |
| Pretty | one pass for the rows above the tail (one call or up to three), and four single-row shapes | the line's last row is short and a move exists |

So a balanced block of the default limit costs at most 3 × 12 × 3 = 108 extra calls, all on lines
of a few rows, and a pretty line at most 7. A block with line breaks is shaped a line at a time
rather than at once. `tests/view/wrap.rs` counts the calls with a counting shaper and asserts the
bound per line, for random text, widths and indents.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: style, not document data |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: the layout calls `Shaper::shape` with a narrower `wrap_width`, and shapes a pretty row alone with `wrap_width: f32::MAX`, as alignment already does (`view/layout/wrapped.rs`) |
| GPUI fork | none |
| GPUI front end | none: `paint_block_text` paints each paint line with its own wrap at `line_left`, `TextAlign::Left` and no width (`gpui/glyphs.rs:302`) |
| egui front end | none: the toolkit seam adds `line_left` (`view/seam/toolkit.rs:228`) |
| Cosmic renderer | none: `SkiaSurface` paints each line where `BlockText::lines` places it, `line_left` included (`proseframe-cosmic/src/surface.rs`) |
| `row_glyphs`, reflow motion, accessibility | none: they read the fragments and paint lines |
| A third-party front end | none, if it paints each paint line with the wrap it was shaped with; it must not wrap a paint line again at the column width |

## Tests

`crates/proseframe/tests/view/wrap.rs`, properties over random text with line breaks, block
kinds, widths, first-line and hanging indents and all five alignments:

- balance keeps greedy's row count on every line, every row fits its column, and no more rows end
  inside a word than greedy's do;
- no column 1 px narrower than a balanced line's widest row keeps its row count without ending
  more rows inside words;
- pretty keeps every line's row count, changes only its last four rows, leaves no row emptier
  than a word and two spaces, never ends a line shorter than greedy, reaches the length
  whenever moving words down from the row before can, and lengthens the last row whenever one
  word can move;
- carets are monotonic, hit tests round-trip and glyphs paint at their carets under each mode:
  that is `tests/view/typography.rs`, one property over every typography setting mixed
  together;
- the shaper calls per line stay within the bounds above;
- a typed key lays out and wraps only its own block.

Examples pin a centered heading balancing and staying centered, the row limit, a line break
balancing each line on its own, and two pretty cases (no row added, no last row past the
column). Each requirement was seen to fail once on a mutation of its code.

## Chosen, not decided

- Wrap is per block kind on `Typography`, like spacing; not a document attribute, so a pasted
  `text-wrap` is not read and copy does not write it.
- List items take the body setting; there is no per-kind value for lists, quotations or table
  cells. Code blocks are always `Auto`.
- The balance row limit counts the whole piece (a block, or a part of one) as greedy wraps it,
  not each line.
- Balance's search stops at 0.5 px.
- Balance never ends more rows inside a word than greedy does. In a script that breaks between
  letters without spaces and is not one of the ideographic ranges (Thai, Khmer), that keeps
  greedy's rows.
- Pretty's length: 0.25 of the row's room; it looks at the last four rows, as Chrome does.
- Pretty's raggedness rule: no row left emptier than the widest word on the tail rows and two
  spaces. When the length cannot be reached, the last row takes what the rule allows rather than
  nothing.
- Pretty's breaks are after runs of spaces only. A line whose only breaks are elsewhere (a
  hyphen, between ideographs) keeps greedy's rows.

## Decided

Dawson, 2026-11-25:

- In Meaning, headings balance: `heading_wrap = [TextWrap::Balance; 6]` in Meaning's typography
  (`editor-look`). Proseframe's own default stays `Auto`.
- In Meaning, paragraphs do not end on a lone word: `body_wrap = TextWrap::Pretty`. List items take
  the body setting, as built.
