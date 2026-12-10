# Tabs and tab stops

Item 13 of the [CSS text audit](css-text-audit.md): CSS's `tab-size`, and real tab stops as Word
has them. Meaning's case: transcripts pasted or imported from Word separate a time, a speaker
and their words with tabs. The user guide is the "Tabs and tab stops" section of
[`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

## What it is

| Item | What |
| --- | --- |
| `view::typography::Typography::tab_size` | where a block without stops of its own has them, a `TabSize`: every so many spaces of the block's font (`Spaces`, CSS's `tab-size` number) or pixels (`Length`, CSS's `tab-size` length); default 8 spaces; zero, negative and NaN make a tab as wide as nothing |
| `model::builtin::TAB_STOPS` | the block attribute `"tab-stops"`, on paragraphs, headings and list items (not code blocks) |
| `model::TabStops` | a block's stops: `stops()`, `From<Vec<TabStop>>` (sorts, drops a position that is not positive and finite, keeps the later of two at one place), `From<&TabStops> for AttrValue`, `TryFrom<&AttrValue>` |
| `model::TabStop { position, kind }` | a position in CSS pixels from the block's start edge, and a kind |
| `model::TabKind` | `Start`, `Center`, `End`, `Decimal`: Word's left, center, right and decimal stops, named logically as `Alignment` is |

No new method on the document, the editor, the view, the layout or an adapter trait, and no
layout internal made public. The attribute is stored as a string, `kind position` pairs
separated by commas (`center 288,end 624`), and an absent attribute is no stops, so a document
that never used them loads and saves byte for byte as before (tested).

### Where a tab goes

A tab advances the text after it to the first stop past where the tab starts:

1. the block's own stops, then a hanging indent (Word treats one as a stop), whichever is nearer;
2. past the last of those, the next multiple of `tab_size`: so many spaces, or a length.

Positions are measured from the block's start edge: the edge its rows keep to without a
first-line or hanging indent, inside any list or quotation indent. That is where CSS measures
`tab-size` from (the block's content edge) and where Word measures stops from (the margin), so
a first-line indent does not shift a paragraph's stops off the next paragraph's. A
right-to-left paragraph measures from its right edge.

At a `Start` stop the text after the tab starts at the stop; at `Center` the text up to the next
tab or the row's end is centered on it; at `End` that text ends there; at `Decimal` its first
`.` is there, or, with none, it ends there. If that text is too wide to sit there, it starts
where the tab starts. A tab never takes the row past its end: one whose stop is past the end
stops at the end, and the next word wraps.

## How the layout does it

`view/layout/tabbed.rs`, called from `shape_parts` for a block whose shaping text holds a tab.
A block without one takes the path it always took (shots of 16 Proseframe stories, light and
dark, are byte for byte the same before and after).

**The probe.** Before building, a headless probe on GPUI's macOS text system (the real
CoreText, through `ui-tests`'s text system, kept out of the tree) measured a tab in a GPUI line
in Meaning's UI face at 16 px:

| Text | Where the glyph after the tab starts |
| --- | --- |
| `a\tb` | 28 |
| `abcdefgh\tb` | 84 (the tab starts at 72.7) |
| `\tb` | 28 |
| `a\t\tb` | 28, 56 |
| a tab alone | 28 wide |
| `a\tb` with 30 px of letter spacing on the tab | 28: the spacing is ignored |
| `abcdefgh\tijkl…` wrapped at 60 px | the tab still ends at 84, a multiple of 28 from the start of the whole unwrapped line, not of its row |

So CoreText sets a tab to the next multiple of 28 px (its default tab interval, whatever the
font size) from the start of the whole line before wrapping, and ignores letter spacing on it.
GPUI's wrapper measures it differently: the line wrapper counts every tab as one glyph 28 px
wide, and the fork wraps by glyph positions, which come from the unwrapped line. Neither knows
the row a tab lands on. So no tab reaches a shaper.

**The rounds.** The layout shapes the block with each tab replaced by a space (one byte for
one, so every offset holds) in a run of its own. It reads where each tab starts in its row,
works out its stop, and sets that run's letter spacing so the space ends there; then it shapes
again. Wrapping sees the widened tabs, so a row with tabs still fits its column, and balance and
pretty wrapping treat a tab as the wide space it now is. It stops when every tab ends within
0.05 px of its stop, after at most four rounds; most blocks take two (one to measure, one to
check). Each round walks a row's tabs in order and carries the change of the ones before, so a
row of several tabs settles in one round.

**Placing.** After the last round the layout moves the characters after each tab so the tab
ends exactly at its stop, in `LineFragment::xs`. Every geometry query reads `xs`, so the caret,
hit testing, selections, decorations, `row_glyphs` and accessibility bounds follow with no
change. A tab is one character with a wide cell.

**Paint.** Every row of a block with tabs is painted a piece at a time, cut after each tab, each
piece shaped alone and painted at `BlockLayout::line_left`, as aligned rows are
([alignment.md](alignment.md)). A shaper that ignores letter spacing (crates.io GPUI, the
fork's Linux text system) then still draws the text after a tab at its stop and at its caret;
only its wrapping may be off by the tab widths it did not apply.

**Justify.** Only the spaces after a row's last tab widen, as Word spreads only the text after a
paragraph's last tab, so text after a tab keeps to its stop. A tab itself never stretches
(CSS). Center and end alignment move the whole row, tabs included.

**Direction.** The bidi pass reads the text with its tabs, not the shaping text, so a tab is a
segment separator (UAX #9 rule L1, back to the paragraph's level), and the stops are measured
in the row's logical order from its start edge, which a right-to-left paragraph puts on the
right.

## Paste, copy and Word

`engine/html.rs`:

- Word writes a tab as `<span style='mso-tab-count:N'>` around a few `&nbsp;`s. Paste reads it
  as N tabs, whatever it holds.
- A tab inside an element set `white-space: pre`, `pre-wrap` or `break-spaces`, or in a
  browser's `Apple-tab-span`, is kept. Any other tab in HTML text collapses with the whitespace
  around it, as before. Plain-text paste kept tabs already.
- A block's `tab-stops:` style, or its class rule's in a `<style>` block (Word's named
  paragraph styles), becomes its `TAB_STOPS`: `left`, `center`, `right` and `decimal`
  stops at lengths in `in`, `pt`, `pc`, `cm`, `mm` or `px`; Word's `bar` and `list` stops and
  its leader words are skipped.
- Copy writes each tab as `<span style="white-space:pre;mso-tab-count:1">\t</span>`, which a
  browser draws as a tab and Word reads as one, and a block's stops as `tab-stops:` in points,
  as Word writes them (`start` as no keyword, `end` as `right`), in place of a `data-attr`.
  Plain-text copy keeps the tab character.
- A block keeps its stops through Enter and a change of type, as it keeps its alignment.
- A block's negative `text-indent` is its hanging indent, a stop for the first row's tabs and
  the edge its other rows keep to, so a transcript's wrapped words sit under its words
  ([hanging-indent.md](hanging-indent.md), "A block's own hang").

Meaning's `.docx` reader builds no Proseframe blocks (see [alignment.md](alignment.md)), so it
does not map `w:tabs`. The Word round trip is the clipboard's.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: a block attribute written key by key, so a peer's stops and another's alignment both survive a merge (tested on Automerge and Yrs) |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: they never see a tab, only a space in a run with letter spacing, which each already sets for word spacing ([spacing.md](spacing.md)) |
| GPUI fork | none |
| GPUI, egui and cosmic front ends | none: they paint every paint line at `line_left`, as for aligned rows |
| `row_glyphs`, reflow motion, accessibility | none |
| A third-party shaper | none to place tabs; without letter spacing its rows wrap as if each tab were a space |

## What each front end does

| Front end | Tabs at their stops | Wrapping with tab widths |
| --- | --- | --- |
| `MonoShaper`, egui, cosmic | yes | yes |
| GPUI fork, macOS and Windows | yes | yes, with the host's `RunFields` |
| GPUI fork Linux, crates.io GPUI | yes | no: a row wraps as if each tab were a space |

## Tests

- `tests/view/tabs.rs`, properties over random text with tabs, spaces, Latin and Hebrew words and
  line breaks, widths, tab sizes and first-line indents, in both directions: every tab ends a
  multiple of the tab size from the start edge, or at its row's end, and every row fits; glyphs
  paint at their carets under start, center, end and justify; each kind of stop puts the text
  after its tab (its start, middle, end or decimal point) at the stop within a pixel.
- `tests/view/right_to_left.rs`: the caret and hit-test property runs with tabs in the text, in
  every direction.
- `tests/gpui_front_end/spacing.rs`: through the GPUI shaper, each tab ends at its stop and the
  text after it paints at its caret.
- `tests/engine/html.rs`: Word's counted tab span in, a bare tab between words collapsed to a
  space, a tab kept in a code block; copy writes each tab as the span Word reads. Not tested here
  any more: `tab-stops` in and out, a browser's kept tab (`white-space: pre`, `Apple-tab-span`),
  and the copied span read back.
- `tests/engine/alignment.rs`, `tests/engine/concurrent_edits.rs`, `tests/model/blocks.rs`: stops
  through Enter and a change of type, a two-store merge, and load and save.

## In Meaning

Dawson decided that in a paragraph with no stops of its own, tabs fall every half inch, as in
Word. `editor-look` sets `tab_size` to `TabSize::Length(48.0)`: half an inch at CSS's 96 pixels to
the inch, the same conversion paste uses for Word's own stops, so a pasted half-inch stop and the
default grid line up. It does not scale with the reading size, as Word's does not scale with the
font. Proseframe's default stays CSS's 8 spaces: Proseframe is a library whose defaults follow
CSS, and the half inch is Meaning's choice. `TabSize` costs the adapters nothing: only the layout's
tab grid reads it.

## Chosen, not decided

- Proseframe's default `tab_size` is CSS's 8 spaces of the block's font, so a code block's stops are 8
  of its own spaces. A host that wants a word processor's grid sets `TabSize::Length`.
- One `tab_size` for every block kind, measured in each block's own space.
- The space a tab size counts is the first tab's own space, letter spacing included (CSS counts
  letter and word spacing in).
- Stops are measured from the block's start edge, not from each row's start after a first-line
  indent, as CSS and Word measure them.
- A hanging indent is a stop, as in Word.
- A tab whose stop is past its row's end stops at the end; the next word wraps. A tab that starts
  past the end (after hanging spaces) is as wide as nothing, so its two carets meet.
- Under justify only the text after a row's last tab is spread.
- Decimal stops align `.` only, not a locale's decimal comma.
- Stop positions are stored in CSS pixels; copy writes points, rounded to a thousandth.
- Word's leaders (dots or a line filling the tab) are not read, stored or drawn.
- A pasted `left`/`right` stop in a right-to-left paragraph is read as start/end, not mirrored.
- No command sets stops and no ruler shows them: they come from paste and from code.
