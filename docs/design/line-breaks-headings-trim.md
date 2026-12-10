# Line breaks in a selection, heading levels 4 to 6, text-box trim

Items 14 (selection painting) and 15 (line height, heading levels, text-box trim) of the
[CSS text audit](css-text-audit.md). The user guide is the "Trim the space above and below the
text" section of [`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md),
and the contract of `rects_for_range` in `crates/proseframe/src/extension/layout.rs`.

## What it is

All three are style or geometry. Nothing is stored in the document, so paste, copy and a Word
round trip are unchanged.

| Item | What |
| --- | --- |
| `DocumentLayout::rects_for_range` (and `laid_out_rects_for_range`, `rects_for_ends`, the frame's selection) | a line break the range holds (a `\n`, or the end of a block when the range goes on into the next) adds a box a quarter of the font size wide at the end of its row, on the paragraph's end side, joined to the row's rectangle when they touch; on an empty row the box starts at the caret, on the start side (the right in a right-to-left paragraph). A block in a table cell or one an application draws adds none |
| `Typography::heading_sizes`, `heading_line_heights`, `heading_spacing`, `heading_features`, `heading_wrap`, `heading_hyphenation` | each `[_; 3]` becomes `[_; 6]`; a heading's level is clamped into 1..=6 instead of 1..=3 |
| `Typography::default()` | levels 4 to 6 at the browser's 1, 0.83 and 0.67 em (16, 13.28, 10.72 px) on 24, 20 and 16 px lines |
| `view::typography::TextBoxTrim` | `None` (default), `Start`, `End`, `Both`: CSS's `text-box-trim` with `text-box-edge: cap alphabetic` |
| `Typography::text_box_trim` | the page's trim: the first block's first row loses the space above its capitals, the last block's last row the space below its baseline. Only a block of text: not a code block's panel, a block in a table cell or a block an application draws |
| `view::shaper::LineMetrics::cap_height: Option<f32>` | the face's cap height (OS/2 `sCapHeight`), or `None` when the text stack cannot say; then the trim stops at the top of the glyph box (CSS's `text` edge) |
| `MonoShaper::CAP_HEIGHT_RATIO` | 0.7, the test shaper's cap height |

No new method on the document, the editor, the view or the layout, and no layout internal made
public. `range_rows`, `glyph_rects_for_range` and `rows_for_range` still cover characters only,
so decorations, annotations and outlines measured from them do not change.

Heading arrays: kept as six parallel arrays rather than one per-level heading struct. Each array
mirrors a `body_*` field one for one (`body_spacing` beside `heading_spacing`), callers set one
property for every level at once (Meaning sets `heading_wrap = [TextWrap::Balance; 6]` and its
sizes from one table), and the change for a caller is the array's length only.

## How it works

- **Break boxes.** `for_each_end_span` (`view/layout.rs`) takes whether boxes are drawn. For a row
  whose `\n` the range holds, or the last row of a block the range runs past, `break_box` widens the
  span touching the row's end edge (`xs` last entry, or `xs[0]` in a right-to-left paragraph) or
  adds one. An empty block inside a range is no longer skipped when its end is held. The frame
  cuts a selection that crosses into a node with its own fill at the node's first text position
  rather than its marker, so the box after the block before the node keeps the page's color
  (`SelectionTints::range_rects`, `view/frame.rs`).
- **Heading levels.** `Typography::block_style` indexes the arrays by the clamped level.
- **Trim.** `DocumentLayout::text_box_trim` (`view/layout.rs`), when the block is the first or last
  and the style asks: the top trim is the baseline's offset in the row less the cap height
  (`shaper.line_metrics(..).cap_height`, else the ascent), the bottom the row's height below the
  baseline. The block's `text_y` is its `gap_before` less the top trim, and its height loses both,
  so carets, hits, selections, decorations and accessibility bounds, which all read `text_y`, move
  with the rows. A fitted view (`Sizing::FitContent`) is the padding, the content and the padding,
  so the cap height of its first row and the baseline of its last sit on the padding's edges.
  A structural change at either end already lays out the block next to it again, so nothing
  extra keeps the trim current; `tests/view/trim.rs` holds that over local edits and merges.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: style and geometry, not document data |
| `MonoShaper` (`view/shaper.rs`) | answers `cap_height` at 0.7 em |
| GPUI shaper (`gpui/shaper.rs:641`) | one line: `TextSystem::cap_height`, in the fork, Zed's GPUI and crates.io GPUI 0.2.2 (`text_system.rs:244`) |
| egui shaper (`egui/shaper.rs`) | `cap_height: None`: epaint reads the face's OS/2 table and keeps it private (`StyledMetrics`, `epaint-0.36.2/src/text/font.rs:780` has the ascent and the row height only). With egui, a trimmed top stops at the glyph box |
| cosmic shaper (`proseframe-cosmic/src/shaper.rs:237`) | the face's `skrifa` metrics (`Font::metrics().cap_height`), over its units per em |
| The `Shaper` trait's default `line_metrics` | `cap_height: None` |
| GPUI, egui and cosmic painters | none: a selection is the rectangles the layout gives |
| IME | marked-text bounds come from `rects_for_range`; a composition holding a line break would get the box too |
| A third-party shaper | builds `LineMetrics` with the new field (or `..Default::default()`); without a cap height its trim stops at the glyph box |

## Tests

- `tests/view/layout.rs`: a selection across a block's end covers the break; the line boxes
  `range_rows` gives are the selection's rectangles without the break's box; every heading level
  1 to 6 is set and shaped at its own size and line height, and a pasted `<h5>` at level 5's.
- `tests/view/reference_prosemirror_view_drawing.rs`: the ProseMirror decoration cases measure
  decorations with `range_rows`, the geometry decorations are drawn from.
- `tests/view/node_views.rs` (unchanged, passing): a range through a tinted node takes its fill
  over the node's blocks only.
- `tests/view/trim.rs`: with each trim, the first cap height and the last baseline are on the
  content's edges within a pixel, rows wrap as untrimmed and every row moves by the top trim
  only; a block made or unmade at either end, by a local edit or a merge, leaves the trim of a
  fresh layout.
- `tests/view/features.rs`, `spacing.rs`: a level 5 heading takes level 5's features; heading
  spacing and size per level 1 to 6.
- `proseframe-cosmic/tests/it/contracts.rs`: the reading face answers its own cap height, below
  its ascent and in scale with its size.
- `editor-look/tests/it/reading_style.rs`: Meaning's six heading sizes scale with the reading
  size, none is smaller than body text at any reading size, and every level balances.

## Decided

- No heading in Meaning is smaller than body text (Dawson, 2026-11-25). Meaning's sizes were
  18, 15 and 12 px for levels 4 to 6 at the 18 px reading size, so h5 and h6 were below it. They
  are now 19.5, 18 and 18 px, and scale with the reading size as the other levels do.
  `editor-look/tests/it/reading_style.rs` holds it at every reading size.
- Headings 5 and 6 are italic in Meaning; levels 1 to 4 stay upright (Dawson). Proseframe's
  `Typography::heading_italic` sets it per level, upright by default (the user guide's "Italic
  headings"); `editor-look` sets levels 5 and 6. Every run of such a heading but its inline code
  is shaped italic, and nothing is stored. It costs the adapters nothing: the shapers already take
  `StyledRun::italic` for the italic mark, and no store, front end or the GPUI fork changes.

## Chosen, not decided

- The break box is a quarter of the block's font size wide (CSS draws about a space). It is drawn
  for every selected line break, at the end of a non-empty row too, as Chrome draws it; not on a
  row the selection ends at the start of, and not past the document's end.
- Proseframe's default sizes for levels 4 to 6 are the browser's 1, 0.83 and 0.67 em, on lines of
  1.5 times the size.
- Meaning's levels 4 to 6 are 19.5, 18 and 18 px on 22.5, 21 and 21 px lines at the 18 px
  reading size (see Decided): h4 halfway between h3 and body text, h5 and h6 at body size, on
  Meaning's heading line ratio (about 1.15). Meaning's headings are not bold; h5 and h6 stand
  apart from body text by their italics (see Decided).
- Trim edges are fixed at cap height and alphabetic baseline; no `text` or `ex` edge.
- Trim is per page, the document's first and last rows; not per block kind. A hidden first or last
  block is not trimmed, and the block next to it is not trimmed in its place.
- Trim is off in Meaning. Turning it on for excerpt cards, the inspector or fit-to-content boxes is
  Dawson's call; see the next point first.
- **Gambetta's cap height is wrong.** Meaning's reading face declares `sCapHeight` 450 on a
  1000-unit em, the same as its x-height (`crates/editor-look/assets/fonts/Gambetta-Variable.ttf`,
  OS/2 version 4); its capitals are about 0.68 em. GPUI reports what the face says, as browsers
  do, so in Gambetta the trim takes about 4 px too much at 18 px and the capitals rise into the
  padding (the story's middle box). Noto Serif's is right (the story's last box). Either the face's
  metric is fixed, or Meaning's font builder overrides it, before Meaning turns trim on.
