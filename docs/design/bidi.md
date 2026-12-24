# Right-to-left and mixed-direction text

Item 10 of the [CSS text audit](css-text-audit.md): `direction`, `unicode-bidi` and the Unicode
Bidirectional Algorithm (UAX #9). Meaning's case: interviews in Arabic, Hebrew, Persian or Urdu,
an English report quoting a participant in one of them, and researchers who write in those
languages. The user guide is
[`crates/proseframe/docs/how-to/right-to-left-text.md`](../../crates/proseframe/docs/how-to/right-to-left-text.md).

This page covers the attribute, the resolution, the reordering, the geometry, the paint, hit
testing, selection painting, the keys that move the caret, accessibility, egui, paste and copy.

## What it is

A text block's paragraph direction is document content, a block attribute as
[alignment](alignment.md) and [language](hyphenation.md) are.

| Item | What |
| --- | --- |
| `model::TextDirection` | `Auto` (the default), `Ltr`, `Rtl`; `From<TextDirection> for AttrValue`, `TryFrom<&AttrValue>` |
| `model::builtin::DIR` | the block attribute `"dir"`, `auto`, `ltr` or `rtl`, on paragraphs, headings and list items |
| `engine::Command::SetTextDirection(TextDirection)` | sets every touched text block that declares it; every selected cell's blocks over a cell selection; `Auto` removes it; `Writes::Structure`, not formatting |
| `view::shaper::ShapeRequest::direction` | `Auto` for every request but one directional run of a row, which the layout asks for as `Ltr` or `Rtl` |
| `view::a11y::TextRunNode::right_to_left` | whether an accessibility run reads right to left; a row is split into runs where its direction changes |
| dependency `unicode-bidi` 0.3.18 | Servo's UAX #9, MIT OR Apache-2.0, no dependencies of its own, already in the lockfile through cosmic-text and GPUI's wgpu text system |

No new method on the document, the editor, the view, the layout or an adapter trait, and no
layout internal made public; the one new field is the accessibility run's direction. A toolbar reads a block's direction from its attribute
(`TextDirection::try_from`), as it reads alignment.

`Auto`, the absence, means the first strong character of the block's text decides, as HTML's
`dir="auto"` does (UAX #9 P2 and P3 over the whole text, `unicode_bidi::get_base_direction_full`);
a block with no strong character is left to right. A code block without the attribute is left to
right whatever its text. `SetTextDirection(Auto)` removes the attribute, so a document that never
used it loads and saves byte for byte as before (tested).

## How the layout does it

The paragraph is wrapped exactly as before: direction never changes where a row breaks. Then, in
`view/layout/aligned.rs` after each row is settled (aligned or justified in logical terms), a block
that reorders goes through `view/layout/bidi.rs`. A block reorders when its paragraph is right to
left or its text holds a character of bidi class R, AL, AN, RLE, RLO, RLI or FSI
(`bidi::has_rtl_text`, a scan that skips everything below U+0590). Every other block takes the path
it always took.

1. **Levels.** `unicode_bidi::BidiInfo` over the block's shaping text with the paragraph level
   given (`bidi::Paragraph`). A line break (`\n`) is a paragraph separator to the algorithm; every
   line takes the block's level.
2. **Runs per row.** For each row, `BidiInfo::visual_runs` over the row's bytes: rule L1 (trailing
   whitespace back to the paragraph level) and L2, giving the level runs in visual order.
3. **Mirroring a right-to-left paragraph.** The row was settled as if left to right: `xs[0]` past
   its start indent and alignment shift, the hyphen (if the row ends with one) after its end. In a
   right-to-left paragraph the row's box is mirrored in the column, so start alignment, the
   first-line and hanging indents and an empty row's caret go to the right, and end alignment,
   the trailing whitespace a row hangs and the hyphen to the left. `xs` are shifted so `xs[0]` is
   the row's left edge as drawn.
4. **Placing the runs.** Each run is laid left to right from `xs[0]`, as wide as its characters'
   advances (`xs[end] - xs[start]`, justification included); the run holding the row's last
   character takes the hyphen's width too, on its logical end. What is kept per row is a list of
   `(characters, right to left, offset from xs[0])`, crate-private in `BlockLayout`
   (`bidi::Visual`), empty for a row whose runs are all left to right and in order.
5. **Paint.** Every row of a reordering block is painted a piece at a time, as an aligned row is:
   each run, or on a justified row each word of a run, is shaped alone with `wrap_width: f32::MAX`
   and its direction, and painted at `BlockLayout::line_left`. A piece is placed by the glyph of its
   first character, or of the cluster that character starts: the glyph's origin goes where the
   geometry puts that character (its left edge, or for a right-to-left run the left edge of the
   cluster). Paint lines stay in logical order, so `line_left` still finds them by their first byte.
6. **Substitution.** A block shaped through substitution (inline atoms, hidden text, soft hyphens)
   is resolved on the substituted text, where an atom is its run of no-break spaces (class CS, a
   neutral run as U+FFFC would be); the runs are mapped back to the block's characters as the
   fragments are, hidden characters joining the run of the visible character after them.

Geometry queries read the runs: a character's cell (`bidi::char_edges`), a range's segments
(`bidi::spans`, one per touching stretch), the caret (`bidi::caret_x`) and hit testing
(`bidi::hit`). Fragment `xs` keep their contract for widths: never decreasing, `xs[b] - xs[a]` the
width of characters `a..b`, and `xs[0]` to the last entry the row's extent. A reader that took
`xs[i]` as where character `i` is drawn is right only for a row whose runs are all left to right;
`LineFragment::xs` says so.

### The caret and hit testing

`Affinity` already said which row a position at a soft wrap belongs to. It now says which
character a caret belongs to wherever a position has two places: downstream, the character after
it (its leading edge), upstream, the character before it (its trailing edge). At a soft wrap that
is the same rule as before; at a change of direction inside a row it puts the caret where the next
letter of that character's direction would be typed. `BlockLayout::caret_at`, `hit_row` and every
query built on them follow it; a click lands on the character under the point and answers its
nearer edge with that character's affinity, normalized to downstream wherever both affinities draw
in the same place. A click past the end of a soft-wrapped row's trailing space keeps the caret on
the row, as before.

### Moving the caret

Left and Right move on screen: Left always moves the caret left (`BlockLayout::visual_step`,
`view/layout.rs:1493`, over `bidi::visual_step`, `view/layout/bidi.rs:504`). A row's stops are the
edges of its grapheme clusters in the order they are drawn. An arrow goes to the next stop in its
direction, and crossing a cluster lands on its far edge with that cluster's affinity, so where a row
changes direction the caret stops at both places the one position has. Off the row's end it goes to
the next row in reading order, entering at the edge it comes from, and off the block's end to the
next block, as before. A soft wrap's shared position is one stop where it is drawn at the end of
one row and the start of the next, as in left-to-right text; where the direction changes at the
wrap it is a stop on each row.

The other keys move through the text, with left and right read through the paragraph's direction:

| Keys | Moves |
| --- | --- |
| Shift-Left, Shift-Right | extend the selection by a character through the text; the arrow pointing to the paragraph's end side extends it forward (Shift-Left in a right-to-left paragraph) |
| Alt-Left, Alt-Right (Ctrl elsewhere), with or without Shift | by a word through the text, forward for the arrow pointing to the paragraph's end side |
| Cmd-Left, Cmd-Right | to the row's start or its end in the text; the arrow pointing to the paragraph's start side goes to its start (Cmd-Right in a right-to-left paragraph) |
| Home, End | to the row's start or end in the text, whichever way it reads |
| Left, Right over a selection | collapse it to its end the arrow points to in the text's order, read through the paragraph's direction |

A selection stays one stretch of the text, so across a change of direction its moving end can jump
on screen, as in a browser. A block holding a text run an extension draws keeps the arrows in the
text's order. After typing, the caret stays beside the letter just typed: at a change of direction
inside a row it takes that letter's side (`EditState::caret_affinity`, `view/editing.rs:189`), so
the next letter goes beside it. The keys reach this through the keymap's own bindings
(`view/control.rs:1618`); nothing new is bound.

### Accessibility

`view::a11y::text_runs` cuts a row into runs where its direction changes as well as where its style
does, and each run says which way it reads (`TextRunNode::right_to_left`). Its value stays in the
text's order. A right-to-left run's character positions count from its right edge, as AccessKit
asks, and `accesskit_runs.rs:18` sets the node's `text_direction`. A block that is not laid out
reports its runs' directions from its text's levels. The `\n` ending a block reads as its last
character does.

### Selection, decorations and inline nodes

`DocumentLayout::rects_for_range`, `rects_for_ends`, `glyph_rects_for_range`, `range_rows` (merged
only where pieces touch), the decorations (inline code backgrounds, underlines, strikethroughs),
look rows, inline node pieces and reflow ranges are one rectangle per visual segment, so a range
across a change of direction shows as several pieces on one row, as in a browser.

### Lists

A right-to-left list item takes its list indent on the right (the text column keeps its width;
`BlockLayout::text_x` is what moves) and its marker a gap past the column's right edge
(`view/paint.rs`, `paint::marker_gap` scaled by the right inset). The marker is shaped in its
paragraph's order (`1.` draws as `.1`); `Marker::text` keeps the number as it reads. A quotation's
bar and a node view's insets stay where their views put them.

## What it costs

Only a reordering block pays. Counted in calls to `Shaper::shape`: the block is shaped as before
(once for a block wrapped greedily with no indent), then once more per directional run of each
row, or per word of a run on a justified row. No test counts these calls at present. Resolution is linear in the block's bytes; each
row's L1 and L2 copy the block's levels once (`unicode-bidi`'s `reordered_levels`), so a block of
`n` bytes and `r` rows costs `O(n·r)` byte copies, which for a paragraph is microseconds.
Incremental relayout is unchanged: a keystroke lays out only its own block (`sync_props` types
Hebrew and compares with a fresh layout). An arrow key in a reordering block measures one row's
clusters and their drawn edges, linear in the row's characters, and nothing else; accessibility
runs read the runs the layout already keeps, and a block that is not laid out resolves its text's
levels once.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: `dir` is a block attribute written key by key (`model/blocks.rs`), so a peer's direction survives a merge beside another's heading level and language (tested on Automerge and Yrs) and reloads with the document |
| `ShapeRequest` (every shaper) | one field, `direction`; every request but a run's is `Auto`, which is what a shaper did before |
| `MonoShaper` (`view/shaper.rs`) | lays an `Rtl` request out from the right, a row at a time (`view/shaper.rs:1080`) |
| GPUI shaper (`gpui/shaper.rs`) | a run with a strong right-to-left character is shaped as before: CoreText's natural direction is right to left. A `Rtl` run with none (the `).` ending a Hebrew sentence) gets a RIGHT-TO-LEFT MARK before it and has its glyph taken back out (`needs_rtl_mark`, `:450`; `shape_marked`, `:637`). A line whose glyphs come back out of character order is broken into rows logically by the shaper itself, after spaces, from CoreText's advances (`logical_row_starts`, `:907`), because GPUI wraps by walking glyphs in visual order |
| GPUI fork | none |
| GPUI front end | none: `paint_block_text` paints each paint line at `line_left` (`gpui/glyphs.rs:303`) |
| cosmic shaper (`proseframe-cosmic/src/shaper.rs`) | the same mark for a `Rtl` run with no strong right-to-left character (`:321`, `:676`); every line set left-aligned (`:197`), since cosmic-text right-aligns a right-to-left line in its buffer and a run shaped with `wrap_width: f32::MAX` came back at x ≈ `f32::MAX`; cosmic-text does its own bidi and logical wrapping |
| cosmic renderer | none: `SkiaSurface` paints each line where `BlockText::lines` places it, `line_left` included (`proseframe-cosmic/src/surface.rs`) |
| egui shaper | names a line's glyphs a word at a time (`name_by_runs`, `egui/shaper.rs:811`). epaint shapes each run of one face in the direction harfrust guesses from its script (`epaint-0.36.2/src/text/text_layout.rs:1370`, `:1431`), so a Hebrew or Arabic word comes back in drawn order, joined, then zero-width echoes of its letters (`:383`, continuation glyphs that assume clusters ascend), and a letter's points or dots as glyphs of their own. Each word is matched from its last letter back, so rows break in reading order and each letter has its glyph's width. A line with right-to-left text is laid out in pieces (`pieces`): cut at each change of level, around the spaces inside right-to-left text and around each mirrored character, so a face that has both the letters and the spaces still wraps a word at a time, and a bracket is drawn as the one that faces the other way, whichever face it comes from. What it cannot do: the bundled faces have no Hebrew or Arabic, so the host adds one |
| egui front end | none: the toolkit seam adds `line_left` (`view/seam/toolkit.rs:228`) |
| Accessibility (GPUI and egui) | runs cut at each change of direction and report it (`view/a11y.rs:1021`, `accesskit_runs.rs:18`) |
| A third-party front end's accessibility | sets `TextRunNode::right_to_left` as the run's direction; its positions already count from a right-to-left run's right edge |
| A third-party shaper | lays out an `Rtl` request from the right; one that ignores the field draws a right-to-left run's letters left to right in the run's place, and the geometry still matches what it shaped |
| A third-party front end | none, if it paints every paint line at `line_left` and does not assume one paint line per row or paint lines in visual order |
| A reader of `LineFragment::xs` (Meaning's `annotate`, `notebook-page`) | right for a row's extent and widths; for where a character is drawn in a row with right-to-left text it reads the layout's geometry instead |

## Paste, copy and Word

`engine/html.rs`:

- Paste reads a block's `dir` (any case; Word writes `dir=RTL`) or CSS `direction`, on its element
  or inherited from one around it, as language is; a `dir` on an inline element, `<bdi>` and
  `<bdo>` are not read. `rtl` is stored; `ltr` only where the block's own text would otherwise read
  right to left, so Google Docs' `dir="ltr"` on every paragraph stores nothing; `auto` is the
  absence.
- A physical `text-align: left` or `right` (or the legacy `align`) in a block that reads right to
  left is its end or its start (`OpenBlock::settle_direction`, once the block's text is known), so
  Word's right-aligned Hebrew paragraph pastes at the start. `start`, `end`, `center` and
  `justify` stay as they are.
- Copy writes `dir="rtl"` or `dir="ltr"` for a stored direction, and `dir="rtl"
  data-attr-dir="auto"` for a block without one whose text reads right to left (other
  applications set it right to left; paste reads `data-attr-dir` back as the absence). A
  right-to-left block's end is written `text-align:left`.

Meaning writes no `.docx`; the Word round trip is the clipboard's.

## Tests

`crates/proseframe/tests/view/right_to_left.rs`, through the test host's real keys, clicks and
typed text on the 10 px monospace shaper, with invented Hebrew, Arabic and mixed lines:

- letters are drawn in their own reading order, runs in the paragraph's, from the side the
  paragraph starts on (first strong character, or the set direction), and an empty right-to-left
  paragraph's caret is on the right;
- Left and Right move the drawn caret one letter across the screen through every stop of a mixed
  row, stopping on both sides of a change of direction, and back again; in a wrapped
  right-to-left paragraph Left walks each row leftward and then down, Up and Down keep the
  column, and Home, End and the Cmd-arrows stay on the caret's row;
- Shift-arrows and word moves go toward the paragraph's end side, Cmd-arrows to the row's edge on
  their side, Home and End stay in the text's order, and an arrow over a selection collapses it to
  the end the arrow names in the text;
- a click puts the caret on the nearer edge of the letter under the pointer;
- a drag across a change of direction selects one stretch of text, drawn as a piece per run, and a
  Shift-click extends it;
- a letter typed where the text changes direction goes in at the caret and the caret stays beside
  it;
- every accessibility run of a mixed row reads one way, its value in the text's order;
- a property over random mixed strings (Latin, Hebrew, Arabic, digits, punctuation, spaces, tabs,
  line breaks), widths, paragraph directions and random keys and typing: the selection stays in
  the document, the rows tile, every caret hit back where it is drawn returns it, and a
  one-character selection on a row is the span between its carets.

Not tested here any more: the `unicode-bidi` oracle for row order, glyphs painting inside their
cells, the mirror of a right-to-left paragraph, the substitution path, the shaping counts, the
`.1` marker, accessibility positions and `GlyphRect::first_line_left`. `tests/view/paint.rs` still
puts a right-to-left list item's indent and marker on the right.

`tests/egui/right_to_left.rs`: AccessKit's text direction on each run; a long Hebrew line wraps in
reading order with a space narrower than every letter; the same with a face that
has the spaces too; a word measures the same after pointed Hebrew, dotted Arabic or a bracket as
alone, and a bracket between right-to-left words faces them, with the fixture faces installed.
`tests/egui/contracts.rs`: an `Rtl` run's glyphs name their own characters.

`tests/engine/html.rs`: `dir` (any case) and `direction` read on the block and around it, not on
an inline element, `<bdo>` or `<bdi>`, `ltr` kept only where it changes the reading; left and right
alignment read through the block's direction; `dir`, `dir="rtl" data-attr-dir="auto"` for
unmarked right-to-left text, and the end alignment written by the next copy. Not tested here any
more: `data-attr-dir="auto"` read back as the absence, and direction on the first block pasted
into an empty paragraph. `tests/engine/alignment.rs`: `SetTextDirection` sets what takes it, `Auto` stores
nothing, a surface without formatting takes it, a block keeps it through Enter, a change of type
and a list. `tests/model/blocks.rs` (load and save) and `tests/engine/concurrent_edits.rs` (a
merge), on Automerge and Yrs. `crates/proseframe-examples/tests/right_to_left_real_text_system.rs`
on the real macOS text system: rows break between words and every glyph paints inside the cells of
the characters it draws. Each was seen to fail once on a mutation of its code.

Shots of the alignment, hyphenation, list numbering, spacing and wrap stories, light and dark, are
byte-identical before and after both changes.

## Chosen, not decided

- `dir` absent is `Auto`, as the brief chose; `auto` is never stored.
- A code block without the attribute is left to right, not auto: its text is code.
- `SetTextDirection` is not formatting: a surface with formatting off takes it, as a pasted
  language is kept. It is refused (`NotThisHandler`) only where no touched block takes it.
- A line break inside a block is a paragraph separator to the algorithm, every line at the block's
  level; the block's first strong character decides `Auto` for all of them.
- A pasted `ltr` is stored only where the block's text would otherwise read right to left.
- Copy writes `dir="rtl" data-attr-dir="auto"` for an `Auto` block that reads right to left, so
  Word and browsers set it right to left and paste keeps it `Auto`.
- A right-to-left list item moves its list indent to the right; a quotation's bar and node views'
  insets stay where their views put them.
- A justified right-to-left row is painted a word at a time, each word placed by its first
  letter, as a left-to-right one is.
- The GPUI shaper breaks a right-to-left line after runs of spaces (and cuts a word too wide for a
  row), not by UAX #14's full rules, which GPUI keeps crate-private.
- Left and Right move on screen; Shift-arrows, word moves, Cmd-arrows and Home and End move through
  the text, left and right read through the paragraph's direction, so a selection stays one
  stretch of text.
- Left or Right over a selection collapses it to the end the arrow names in the text's order, not
  the end drawn on that side.
- A block holding a text run an extension draws keeps the arrows in the text's order.
- After typing, the caret stays on the side of the letter just typed at a change of direction.
- A soft wrap's shared position is one stop only where it is drawn at the end of one row and the
  start of the next.
- The `\n` ending a block in the accessibility runs reads as its last character does.

## Open

- The line clamp's ellipsis (`view/fit.rs:551`) cuts a row at an x and keeps what is left of it:
  `ClampCut::cut_x` (`view/paint.rs:271`) says "what is left of it shows". A right-to-left row is
  cut on its left and keeps its right, and a mixed row's kept text is not one stretch on screen, so
  this needs `ClampCut` to say more than one x.
- The margin rail's word measurements (`annotate/src/layout_rows.rs:119`) read `xs` as positions,
  and the selection seed that uses them (`contours/src/selection_boundary.rs:689`) grows a first
  row's piece from the left; in a right-to-left row both sides change, which is the selection
  motion's design.
