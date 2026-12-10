# List numbering and markers

Item 7 of the [CSS text audit](css-text-audit.md): a start number, numbering that continues past
a block that is not a list item, and marker styles per depth. Meaning's cases: an interview guide
whose numbered questions have notes between them (each note restarted the count at 1), nested
outlines that read 1. / a. / i., and a Word list that starts at 4 (it pasted starting at 1). The
user guide is [`crates/proseframe/docs/how-to/number-lists.md`](../../crates/proseframe/docs/how-to/number-lists.md).

## What it is

Three item attributes, and one style value per kind of list:

| Item | What |
| --- | --- |
| `model::builtin::START` (`"start"`) | on a numbered item, an integer from 0: this item's number; the items after it count on from it (HTML's `<li value>`, `<ol start>` on a first item) |
| `model::builtin::CONTINUE` (`"continue"`) | on a numbered item, a boolean: where the item begins a list, it counts on from the last numbered item at its depth before it, past paragraphs and other lists |
| `model::builtin::MARKER` (`"marker"`) | on any list item: a `model::ListMarker`; numbered items take decimal, lower and upper alpha, lower and upper roman, bulleted items disc, circle and square |
| `model::ListNumbering` | `Counted` (neither attribute), `StartAt(n)`, `Continue`; the command value |
| `model::ListMarker` | the eight styles, `From<ListMarker> for AttrValue`, `TryFrom<&AttrValue>` |
| `engine::Command::SetListNumbering(ListNumbering)` | sets the first numbered item the selection touches; `Counted` clears every touched one |
| `engine::Command::SetListMarker(Option<ListMarker>)` | sets every item of each touched list at its depth, where the value fits the item's type; `None` clears |
| `view::typography::Typography::number_markers`, `bullet_markers` | `[ListMarker; 3]`: what an item that names no marker shows at depths 0, 1, 2, repeating; default 1. a. i. and disc, circle, square |
| `view::typography::BlockStyle::marker` | `Option<ListMarker>`, the item's resolved marker; replaces `MarkerKind` |
| `view::a11y::TextRunNode::marker` | `Option<String>`, the marker a list item shows, on its first run |

No new method on the document, the editor, the view or the layout, and no layout internal made
public. A toolbar reads an item's numbering and marker from its attributes, as it reads alignment.

### Why item attributes

The model is flat: list items are blocks with a depth, and "a list" is a run of them. Which item
is first in a run changes as people edit. Delete the note between two runs and they join; the
second run's first item is now in the middle. An attribute on an item keeps meaning something
there. A start number on a middle item is HTML's `<li value>` and Word's "Set numbering value",
and continue on a middle item changes nothing, since it counts on anyway. So the rule needs no
notion of a list object, merges key by key like every block attribute, and survives any split or
join. Enter drops `start` and `continue` from the item it splits off, so the new item counts on,
and keeps `marker`, so the list keeps its look.

The marker is per item too, which is how Word and CSS hold it (`<li style="list-style-type">`
beside `<ol type>`). `SetListMarker` makes it per list by setting every item of the list.

When a merge leaves an item with both a start and continue (two people set it at once), the start
wins: it is the explicit number.

### Counting

`model::list::ListCounters` holds the open count at each depth and is the one rule, used by the
layout and by copy:

1. A block that is not a list item closes every count.
2. An item at depth d closes the counts deeper than d. A deeper item never changes its parent's
   count.
3. Its number is its start, if it is numbered and has one; else one more than the open count at
   depth d of the same kind; else, if it continues, one more than the last numbered item at depth
   d anywhere before it; else 1.

Bulleted items count too, among bulleted items, as CSS counts every `li`, so a number style in
`bullet_markers` numbers them. A bulleted item whose marker shows no number is not laid out again
when its count moves.

### Outline numbering

`1.1`, `1.2` (CSS `counters()`) is not built. It does not fall out: the marker would need every
open count above the item, which the layout has at hand, but it needs a style that says to join
them, and Word's multilevel "1.1" is a per-level format string. It is a style value and a
`ListMarker` variant away, not a model change.

## How the layout does it

`DocumentLayout::refresh` (`view/layout.rs`) walks the blocks a change touched with a
`ListCounters`, as it walked a vector of counts before. `counters_before` rebuilds the open counts
from the items above where a walk starts. A continued item that begins a list looks back for the
last numbered item at its depth (`last_numbered_before`), only when it is reached.

Continue makes a block that is not a list item not close everything: the last number at each
depth carries past it. So where the document holds any continued item (`continues`, kept as slots
are made and changed, cleared on a rebuild), a renumbering walk does not stop at the next quiet
paragraph while a depth it changed is unsettled (`counted::Unsettled`): until it reaches a numbered
item at that depth whose number did not move. A document with no continued item stops where it
always did. A removed numbered item that no later item at its depth settles makes the walk run to
the end of the document; that costs a visit per block, no layout.

The marker text comes from the block's resolved `BlockStyle::marker` and its number
(`ListMarker::text`): Roman numerals for 1 to 3999 and decimal outside them, letters in bijective
base 26 (z, aa) and decimal at 0, as CSS does. It is shaped with `Shaper::shape_label`, as `•` and
`1.` were, and painted right-aligned before the text as before.

### Circle and square bullets

The disc is the face's own glyph. The circle (`◦`) and the square (`▪`) are drawn as shapes, so a
face without those characters does not fall back to a larger glyph from another face:

1. When a shaper is asked to shape the label `◦` or `▪`, it shapes the face's disc (U+2022) instead,
   at the same family and size, and measures the disc's ink box from its own text stack: GPUI's
   `TextSystem::typographic_bounds`, cosmic-text's outline through `swash`, egui's glyph rectangle.
   It hands back a `DrawnBullet` (the shape, the disc's ink box against the label's glyph box, and
   the ink) as the marker's `MarkerInk`, and the disc's advance as its width, so the shape sits
   where the disc would.
2. The front end's marker painter draws a `DrawnBullet` as one quad (`DrawnBullet::quad`): a ring
   whose outer diameter is the disc's (the mean of its ink width and height), with a stroke of 2/9
   of that diameter; or a filled square of the disc's area (a side of √π/2 of the diameter), on the
   disc's center.
3. The marker's text is still `◦` or `▪`: accessibility, plain-text copy and HTML read it as before.

A shaper that does not know `DrawnBullet` shapes `◦` and `▪` as text, as before.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: block attributes written key by key (`model/blocks.rs`, `write_block`), so a peer's numbering and another's marker both survive a merge (tested on Automerge and Yrs, and in the collaborative property) |
| Shapers (GPUI, egui, cosmic) | `shape_label` sets the disc for `◦` and `▪` and measures it (`gpui/shaper.rs`, `egui/shaper.rs`, `proseframe-cosmic/src/shaper.rs`; cosmic adds a direct `swash` dependency, the version cosmic-text already builds) |
| `MonoShaper` | none: it draws no ink |
| GPUI front end | the toolkit's marker and the element hooks' marker paint a `DrawnBullet` as a quad (`gpui/toolkit.rs`, `gpui/paint_hooks.rs`) |
| egui front end | the surface draws a `DrawnBullet` as a circle stroke or a filled rectangle (`egui/toolkit.rs`); no seam type changed |
| Cosmic renderer | `SkiaHooks::marker` paints a `DrawnBullet` as a quad (`proseframe-cosmic/src/hooks.rs`) |
| Front-end traits | none changed. `BulletShape` and `DrawnBullet` are public only under the `internals` feature (`adapter::front_end::shaper`), which the cosmic crate uses |
| Accessibility (GPUI and egui) | none of their own: both build their tree with `Accessible::tree`, whose `set_text_run_properties` (`accesskit_runs.rs`) writes a run's `marker` as its description, before a table cell's |
| A third-party front end | none, unless it builds its own accessibility nodes from `TextRunNode`: then it reads `marker`. Its own shaper shapes `◦` and `▪` as text, as before |

## Paste, copy and Word

`engine/html.rs`:

- Paste reads `<ol start>`, `<li value>`, `<ol type>` and `list-style-type` (or the `list-style`
  shorthand) on a list or an item, an item's own winning over its list's. A marker that does not
  fit the item's type is dropped, and so is one that is the default for its depth, so the explicit
  `disc` and `circle` that Word, Google Docs and Notion write on nested bullets stay page defaults.
- Word writes a list as `<p class=MsoListParagraph style='mso-list:l0 level1 lfo1'>` with the
  marker as text, so the marker is the only clue. A level's style is decided from the first glyph
  read for it: `i` and Roman numerals of more than one letter are Roman, other letters
  alphabetic, digits decimal; `o` is a circle and Wingdings' `§` a square. The reader counts the
  pasted blocks with `ListCounters`. Where Word's number is what the model would show, nothing is
  stored. Where it is what continuing would show and Word names the same list (`lfo`) at that
  level, the item continues. Otherwise it starts at Word's number. A shallower Word item forgets
  the deeper levels, as Word restarts them.
- Copy writes `start` and the marker (`type` and `list-style-type`) on each `<ol>` or `<ul>`,
  `value` and an item's own marker on later items, and `data-attr-continue` for continued
  numbering with the number the item shows as `start`, so other applications show the numbers the
  reader saw. Reading back, `data-attr-continue` wins over that `start`.
- A copy of more than one block writes each whole list item's marker before it in its plain text,
  as Word and Google Docs do. Copy has no typography, so
  an item that names no marker gets the default marker for its depth: a host that changes
  `number_markers` gets plain text that differs from what it shows.

What Word itself reads from the copied HTML, and what it writes for every numbering case, was not
checked against Word; the synthetic Word HTML in the tests follows the shape of
`tests/engine/fixtures/html/word.html`.

## Tests

- `proseframe-cosmic/tests/it/bullets.rs`: a three-deep list in Noto Serif drawn at 4x, light and
  dark: the circle's ink box is the disc's within 0.5 px on every edge and open in the middle, the
  square is filled, centered on the disc within 0.5 px, with the side of a square of the disc's area
  within 1 px.
- `tests/gpui_front_end/layout.rs`, `tests/egui/geometry.rs`: the GPUI and egui shapers draw `◦` and
  `▪` as a `DrawnBullet` sized to the disc's ink, in the disc's place, and keep the disc a glyph.
- `tests/view/list_numbering.rs`: over random runs of numbered and bulleted items at random depths
  with random starts, continues and markers, and paragraphs between: each item's marker shows its
  style and the number the counting rule gives; after random retyping, removals and additions the
  incremental layout matches a fresh one; the accessible marker is the shown marker; every number
  from 0 to 4100 shows in each number style.
- `tests/view/sync_props.rs`: random editing with the two commands among the others matches a
  fresh layout.
- `tests/engine/list_numbering.rs`: the commands' targets, `Counted` restores the document, refusal
  without a numbered item, a marker set on the whole list at its depth only where it fits, Enter,
  and the copy's plain text and HTML.
- `tests/engine/html.rs`: bulleted and numbered HTML lists and their nesting in; Word's bulleted
  and numbered list paragraphs in, at their levels and without their typed markers; plain nested
  lists out. Not tested here any more: HTML start, value, type and list-style-type in; Word's
  start, continue across a note and nested number styles in; numbering attributes in the HTML out
  (`tests/engine/list_numbering.rs` still holds the copy side).
- `tests/engine/paste_props.rs`: copy then paste then copy then paste keeps every item's type,
  depth, start, continue and shown marker.
- `tests/model/blocks.rs`, `tests/engine/concurrent_edits.rs`, `tests/engine/collab_props.rs`:
  load and save, merges, convergence on Automerge and Yrs.

## Chosen, not decided

- Start and continue are item attributes, not list attributes (above). Start wins over continue.
- `SetListNumbering` acts on the first numbered item the selection touches; `Counted` on every
  touched one. `SetListMarker` acts on whole lists at the touched depth.
- Continue looks back past headings, paragraphs and bulleted lists, and across parents: a nested
  list that continues counts on from the last nested list at its depth, even under another parent.
- Enter keeps the marker and drops the numbering.
- Default markers: 1. a. i. and disc, circle, square, repeating every three levels.
- The bullet characters: U+2022, U+25E6, U+25AA.
- The circle's stroke is 2/9 of its diameter: Gambetta's `o` has a thin stroke of 0.22 to 0.23 of
  its disc's diameter at every weight from 300 to 700 (measured from the font file), so the ring
  reads at the weight of the face's hairlines. The square has the disc's area. The diameter is the
  mean of the disc's ink width and height.
- A shaper knows the circle and square by the label's text (`◦`, `▪`), so any label of exactly that
  text is drawn as the shape.
- egui reports a glyph's rectangle rounded out to whole device pixels, so under egui the circle and
  square can be up to a device pixel larger than the disc's ink.
- Bulleted items count among themselves, so a number style in `bullet_markers` numbers them.
- A pasted marker equal to its depth's default is not stored; so a marker set to its depth's
  default does not survive a copy through HTML (it shows the same under the default typography).
- Plain text gets markers only for a copy of more than one block, only for items it holds from
  their start, written as the marker and a space, with no indentation.
- The accessible marker is the run's description; there is no list-item node, position in set or
  set size.
- No keys.

## Decided

Dawson, 2026-11-25:

- The default bullets by depth are disc, circle, square, repeating (`ListMarker::BULLETS`).
- The disc is the face's own glyph (U+2022). The circle and the square are drawn as shapes, not
  glyphs from a fallback face, matched to the face's disc in size and visual weight: the circle
  stroked, with the disc's outer diameter; the square filled, optically matched to it.
- Paste maps the nesting Word, Google Docs and Notion write onto that cycle: an explicit circle at
  depth 1 or square at depth 2 is the default, so it is not stored.
- Accessibility and plain-text copy keep the marker characters.
