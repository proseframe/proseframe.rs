# Hanging indent

Item 1 of the CSS text audit ([css-text-audit.md](css-text-audit.md)). Dawson said yes to it on
2026-11-23. The citation code worked out each style's hanging indent and nothing drew it, so
APA, Chicago and ASA reference lists had every line flush.

## What it does

A node view asks for a hang in its insets: `Insets::hanging`, set with
`Insets::ZERO.with_hanging(px)`. Every row of a paragraph after its first is set in that much past
the block's text edge, as CSS's `text-indent: hanging` does. The first row keeps to the edge and
stands out. `BlockStyle::hanging_indent` and `BlockLayout::hanging_indent` carry it.

| Case | What happens |
| --- | --- |
| The rows a soft wrap makes | hang |
| The rows after a line break (Shift-Enter) | hang: only the paragraph's first row stands out |
| A block drawn as parts (`BlockParts`) | each part's first row stands out and its other rows hang |
| A block with a hang and a first-line indent | the hang wins: the first row is the one that stands out |
| A hang on a container's view | every paragraph inside it hangs; hangs of nested views add up |
| A hang wider than half the text width | set at half of it, as the first-line indent is |
| Zero, negative, NaN | no hang (`Insets::sanitized` makes them zero) |
| A changed hang (`invalidate_node_insets`) | the node's blocks are laid out again |

Chosen, not decided (his words were silent):

- The hang comes from a node view, per block type, not from `Typography`. A page-wide hang
  would hang every paragraph; the reference list needs it for its entries only.
- A node view's hang is not stored in the document. Copying the reference list to Word gives
  plain paragraphs. A hand-set hang is stored: see "A block's own hang" below.
- The reference list hangs its entries by 2 em of the body size (the "Hanging indent (em)"
  slider in the Citations story, `ListTuning::hanging_em`). Zotero's HTML bibliography uses
  1 em, and APA asks for half an inch on paper, about 3 em at 16 px.

## A block's own hang

Dawson said yes to keeping Word's hanging indent through paste: a transcript set as time, tab,
speaker, tab, words, with the words' wrapped rows under the words, not under the time.

| Item | What |
| --- | --- |
| `model::builtin::HANGING_INDENT` | the block attribute `"hanging-indent"`, on paragraphs, headings and list items (not code blocks) |
| `model::HangingIndent` | the hang in CSS pixels: `pixels()`, `From<f32>` (kept to a hundredth; not positive or not finite is no hang), `From<&HangingIndent> for AttrValue`, `TryFrom<&AttrValue>` |

The attribute is a string, the pixels to a hundredth (`"192"`, `"28.8"`), and an absent one is no
hang, so a document that never used it loads and saves byte for byte as before (tested). The
layout adds it to the hang the block's views ask for (`hang_of` in `view/layout.rs`), so it hangs
as a view's hang does, table above, and it is a tab stop, as in Word
([tabs.md](tabs.md), "Where a tab goes"). A block keeps it through Enter and a change of type, as
it keeps its tab stops.

Paste (`engine/html.rs`) reads a block's negative `text-indent` as its hang: from its `style`, or
from a class rule in a `<style>` block (`p.Entry {text-indent:-2.0in}`), where Word writes a
named paragraph style's indents. Paste reads the class's `tab-stops` from there too, since a
named style carries both; nothing else is read from a stylesheet, and a block's own
`style` beats its class's. Copy writes the hang as `margin-left` and a negative
`text-indent`, both in points, which Word reads back as a hanging indent.

**Left indent.** Word writes a hang as a left indent and a negative first-line indent:
`margin-left:1in; text-indent:-1in`. Meaning stores no plain left indent, so paste keeps the hang
and does not read `margin-left`. When the two differ (`margin-left:2.5in; text-indent:-2in`, a
paragraph set in half an inch and hanging two), the block hangs two inches from Meaning's own
left edge, and the extra half inch is dropped, as every left indent was dropped before. A copy
back to Word then writes `margin-left` equal to the hang.

**Lists.** A Word list paragraph (`mso-list`, `MsoListParagraph`) writes its marker's hang the
same way (`margin-left:.5in; text-indent:-.25in`). The list draws its own marker, so that hang is
not read. A hang on an HTML `<li>` is read.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: a block attribute written key by key, so a peer's hang survives a merge beside another's alignment (tested on Automerge and Yrs) |
| Shapers, front ends, `row_glyphs`, accessibility | none: the hang reaches them as a view's hang does |
| Meaning's sync protocol | none: block attributes travel key by key |

## How

The first-line indent already split a paragraph into its first row and the rest
([first-line-indent.md](first-line-indent.md), "How"). The split now takes two offsets, one for
the first row and one for the rest (`Indent` in `view/layout.rs`). For a hang the layout wraps
the paragraph's first line at the full width to find where its first row ends, shapes that row on
its own, and shapes the rest at the width less the hang. Those rows' `LineFragment::xs` count the
hang, so hit testing, the caret, selections, glyph rects and accessibility follow it, and
`BlockLayout::line_left` gives the hang for the rest's paint lines.

A paragraph whose first line fits in one row is shaped twice when it has a line break after
that row (the line, then the rest at the hung width), and once otherwise. One that wraps is
shaped three times: the probe, the first row, and the rest.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: nothing is stored |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: they never see the hang |
| GPUI front end | none: it paints each paint line at `line_left`, which now gives the hang |
| egui front end | none: it paints through the toolkit seam, which adds `line_left` |
| Cosmic renderer | none: `SkiaSurface` paints each line where `BlockText::lines` places it, `line_left` included (`proseframe-cosmic/src/surface.rs`) |
| `row_glyphs` (reflow motion, extensions) | none: it adds `line_left` |
| A node view | none unless it hangs. A view that builds `Insets` with a struct literal adds `..Insets::ZERO` (Proseframe's own `QuoteView` already did); `Insets::new` and `Insets::all` are unchanged |
| A third-party front end | none beyond adding `line_left`, which it already does for the first-line indent |

## In Meaning

The citation crate reads the style's `hanging-indent` (`Bibliography::hanging_indent`). The
reference list's answer carries it (`ListAnswer::hanging`). The entry's node view
(`reference_list::view::EntryView`) asks for `hanging_em` times the body size when the style
hangs, and the list asks the entries' insets again when the style's answer changes or the
slider moves. All four bundled styles hang.
