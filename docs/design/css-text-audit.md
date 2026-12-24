# CSS text features: what Proseframe has and lacks

Proseframe does the editor's work and the browser's text layout. The parity work compared it
with ProseMirror and TipTap. Those leave layout to CSS, so no one compared the layout
features a browser gives an editor for free. First-line indent was one of them
([first-line-indent.md](first-line-indent.md)). This page goes through the rest: the CSS Text,
Inline Layout, Fonts, Text Decoration, Lists and Writing Modes features, plus a few more in
that family.

Read on 2026-11-23, at main `db15f33e`. Everything below comes from reading the code, with the
file and line given. Two claims could not be settled that way and are marked "not run" (see
[Not verified](#not-verified)).

## How to read it

**Status**: **Yes** works today. **Partly** works with gaps, and the gaps are named. **No** is
not there at all. **N/A** means Proseframe has no surface it could apply to.

**Size** is a rough cost to add it, including the four shapers (GPUI, egui, cosmic and the
`MonoShaper` test stand-in), the stores where something is saved, and tests:

| Size | Roughly |
| --- | --- |
| S | a day or two: one style field, through the layout and the shapers |
| M | a few days to a week: a new layout pass, or a block or mark attribute with its commands, paste, copy and Word round trip |
| L | a week or more, or a patch to the GPUI fork |
| XL | a new subsystem |

**Order**: by how much it matters to Meaning's reading and writing surfaces (source pages,
transcripts, notes, the reference list). The first group is where Meaning's own code already
makes the data and nothing draws it, as with first-line indent.

## The list

| # | Feature | Status | Size |
| --- | --- | --- | --- |
| 1 | [Hanging indent](#1-hanging-indent) (`text-indent: hanging`, negative indent) | No | S–M |
| 2 | [Superscript and subscript](#2-superscript-and-subscript) (`vertical-align: super/sub`, `font-variant-position`) | No | M–L |
| 3 | [Small caps](#3-small-caps) (`font-variant-caps`) | No | M–L |
| 4 | [Text alignment](#4-text-alignment-left-center-right) (`text-align`: left, center, right) | Yes ([alignment.md](alignment.md)) | M |
| 5 | [OpenType features](#5-opentype-features) (`font-feature-settings`, ligatures, numeral styles) | Yes ([opentype-features.md](opentype-features.md)) | S page-wide, M per run |
| 6 | [Letter spacing](#6-letter-spacing) (`letter-spacing`) | Yes ([spacing.md](spacing.md)) | S–M |
| 7 | [List markers and counters](#7-list-markers-and-counters) (`list-style-type`, `start`, `counter-*`) | Yes, no `1.1` ([lists.md](lists.md)) | M |
| 8 | [Balanced and pretty wrapping](#8-balanced-and-pretty-wrapping) (`text-wrap: balance / pretty`) | Yes ([wrap.md](wrap.md)) | M |
| 9 | [Hyphenation](#9-hyphenation) (`hyphens`, soft hyphens, `hyphenate-character`) | Yes ([hyphenation.md](hyphenation.md)) | L |
| 10 | [Right-to-left and mixed-direction text](#10-right-to-left-and-mixed-direction-text) (`direction`, `unicode-bidi`) | Yes: layout, paint, hits, selection, caret movement, accessibility, paste and copy ([bidi.md](bidi.md)) | XL |
| 11 | [Line breaking in Thai, Lao, Khmer and Burmese](#11-line-breaking-in-thai-lao-khmer-and-burmese) | Yes, on the GPUI fork (`thai-line-breaks.patch`) | M |
| 12 | [Decoration styles and skip-ink](#12-decoration-styles-and-skip-ink) (`text-decoration-style`, `-skip-ink`, `-position`) | Yes ([decorations.md](decorations.md)) | S–M |
| 13 | [Tabs and tab stops](#13-tabs-and-tab-stops) (`tab-size`) | Yes ([tabs.md](tabs.md)) | S–M |
| 14 | [Selection painting](#14-selection-painting) (`::selection`) | Yes, line breaks; no selected-text color ([line-breaks-headings-trim.md](line-breaks-headings-trim.md)) | S |
| 15 | [Line height, heading levels, text-box trim](#15-line-height-heading-levels-text-box-trim) | Yes ([line-breaks-headings-trim.md](line-breaks-headings-trim.md)) | S–M |
| 16 | [Justified text](#16-justified-text) (`text-align: justify`, `text-align-last`, `text-justify`) | Yes, spaces only ([alignment.md](alignment.md)) | L |
| 17 | [Hanging punctuation](#17-hanging-punctuation) (`hanging-punctuation`) | Yes ([hanging-punctuation.md](hanging-punctuation.md)) | M |
| 18 | [Per-run font size and family](#18-per-run-font-size-and-family) | No | L |
| 19 | [Language tagging](#19-language-tagging) (`lang`, `locl`) | Partly: per block, no `locl` ([hyphenation.md](hyphenation.md)) | M |
| 20 | [Display case](#20-display-case) (`text-transform`) | Yes ([display-case.md](display-case.md)) | M |
| 21 | [Word spacing](#21-word-spacing) (`word-spacing`) | Yes ([spacing.md](spacing.md)) | S–M |
| 22 | [Drop caps, `::first-letter`, `::first-line`](#22-drop-caps-first-letter-first-line) (`initial-letter`) | No | L |
| 23 | [Pages: widows, orphans, breaks](#23-pages-widows-orphans-breaks) | N/A | — |
| 24 | [Vertical text, ruby, emphasis marks](#24-vertical-text-ruby-emphasis-marks) | No | L–XL |
| 25 | [Text shadow](#25-text-shadow) | Yes ([decorations.md](decorations.md)) | S |

What already works is listed at the end: [Already there](#already-there). Things found on the
way that are not missing features are in [Side findings](#side-findings).

## Already made by Meaning, drawn by nothing

### 1. Hanging indent

**Built** after this audit: [hanging-indent.md](hanging-indent.md). What follows is the audit as
it was read.

**Status: No.** `Typography::first_line_indent` takes a positive length only. Zero, a negative
length and NaN set nothing in (`crates/proseframe/src/view/typography.rs:271`,
[first-line-indent.md](first-line-indent.md), "No hanging indent"). There is no indent for the
rows after the first, and no `each-line` (indenting again after a line break).

**In Meaning**: the reference list. APA, Chicago, MLA and most author-date styles set each
entry with a hanging indent. The citation crate reads it from the style
(`crates/citation-style/src/render.rs:61`, `hanging_indent`, asserted in
`crates/citation-style/tests/it/bibliography.rs:13`), and nothing reads it after that. The
reference list Meaning draws today has no hanging indent in any style. Beyond that: a hanging
indent for speaker turns in a transcript (the name and time out at the left, the words under one
another), and for glossary or codebook definitions.

**Size: S–M, core only.** The first-line indent machinery already shapes a paragraph's first row
on its own and the rest as a second paint line (`shape_paragraph`,
`crates/proseframe/src/view/layout.rs:752`; `set_in_first_lines`, `:835`; `line_left`, `:1065`).
A hanging indent is the same split with the offset on the second paint line: the first row at
the full width, the rest at the width less the indent. Every painter already adds `line_left`
for each paint line, so no adapter changes. Settle with him: a separate field
(`hanging_indent`) or a signed `first_line_indent`, and whether it goes per block (a reference
list's paragraphs only) or page-wide.

### 2. Superscript and subscript

**Built** after this audit: [superscript-subscript.md](superscript-subscript.md). What follows
is the audit as it was read.

**Status: No.** The built-in schema has six marks: bold, italic, underline, strikethrough, code
and link (`crates/proseframe/src/model/schema.rs:1613`). A run carries those flags and one
color (`StyledRun`, `crates/proseframe/src/view/shaper.rs:46`), with no size and no baseline
shift. Pasted `<sup>` and `<sub>` lose their formatting and keep the text
(`crates/proseframe/src/engine/html.rs:2125`).

**In Meaning**:

- Footnote and endnote reference numbers, in notes and in documents pasted from Word.
- Numeric citation styles (Vancouver, AMA, Nature) that put the citation number in superscript.
  The citation crate makes `superscript` and `subscript` per piece
  (`crates/citation-style/src/pieces.rs:47`), and the reference list drops them because there
  is no mark to turn them into (`marks_of`,
  `crates/notebook-page/src/citations/reference_list/drawing.rs:455`). So a superscript style
  renders its numbers on the baseline.
- Statistics and notation in write-ups: R², χ², ordinals (1st) and chemical formulas.

**Size: M–L.** It needs a mark (built-in, or Meaning's own with a look that asks for it), a
smaller size and a baseline shift for its runs, and paste, copy and Word round trip. The hard
part is GPUI. GPUI shapes a line at one size (`shape_text`,
`vendor/zed/crates/gpui/src/text_system.rs:726`, called once per block at
`crates/proseframe/src/gpui/shaper.rs:233`), so there are two ways to do it:

- the font's own `sups` and `subs` features, per run (M; it works only in faces that have them,
  and the features must go into the run's `Font`, see item 5);
- a GPUI fork patch for a size and a rise per run (L). That one also gives item 18.

### 3. Small caps

**Built** after this audit: [small-caps.md](small-caps.md). What follows is the audit as it
was read.

**Status: No.** There is no mark, no per-run OpenType feature, and no synthesized small caps.

**In Meaning**: some citation styles set author names in small caps, and the citation crate makes
`small_caps` per piece (`crates/citation-style/src/pieces.rs:45`). The reference list drops it
(`drawing.rs:455`, as above). Acronyms in running text (an NHS trust, a UK sample) read better
in small caps in a serif like the reading face.

**Size: M with the font's `smcp` and `c2sc`** (a per-run feature, item 5). **L when synthesized**
for faces without them, which needs a smaller size per run (item 18).

## Every page

### 4. Text alignment: left, center, right

**Status: Yes** since `t3/proseframe-align` ([alignment.md](alignment.md)). Paragraphs, headings
and list items take an `align` attribute (start, center, end, justify, justify-all), set by
`Command::SetAlignment`; paste reads `text-align` and Word's `align`, copy writes `text-align`.
The layout moves each row by its slack and paints a row per paint line, so no front end or shaper
changed.

What it was: every row was laid out from the left edge. The GPUI painter passes
`TextAlign::Left` (`crates/proseframe/src/gpui/compat.rs:131`,
`crates/proseframe/src/gpui/glyphs.rs:305`), and the egui shaper sets `halign: Align::LEFT`
(`crates/proseframe/src/egui/shaper.rs:320`). No block type had an alignment attribute, and paste
dropped alignment.

**In Meaning**: a document's centered title, a right-aligned epigraph attribution or date line,
centered captions under figures. Word round trip is Meaning's main interop, and a Word document
with a centered title comes back left-aligned. Numbers right-aligned in table columns
(participant counts, ages).

**Size: M.** The layout part is small: each row moves by its slack (a fraction of the column
less its width), which every geometry query already follows through `text_x + xs`. GPUI's
`WrappedLine::paint` already takes an alignment and a width, and egui and cosmic align too. Most
of the cost is the model: an attribute on text blocks, a command, keys, paste and copy of
`text-align`, Word in and out, and the stores' merge of a changed attribute. Right-to-left
paragraphs would later want `start` and `end` instead of left and right.

### 5. OpenType features

**Status: Yes** ([opentype-features.md](opentype-features.md)). `FontFeatures` (numerals,
figure spacing, standard and discretionary ligatures, contextual alternates, stylistic sets and
character variants) per block kind on `Typography` and per run from a look; GPUI and the cosmic
renderer set them, egui cannot. Fractions, ordinals, slashed zero, historical ligatures and
stylistic alternates (`salt`) are not built.

What the audit found before:

- CoreText applies a face's default features (kerning, standard ligatures, contextual
  alternates), so those work.
- The GPUI fork applies any `Font::features` list
  (`vendor/zed/crates/gpui/src/text_system.rs:1160`;
  `apply_features_and_fallbacks`, `vendor/zed/crates/gpui_apple/src/open_type.rs:32`).
- Proseframe set none.
- egui and cosmic ignored features.

The condition the audit set on the glyph-outline cache (a feature that changes glyph shapes goes
into `FontDescriptor`) turned out not to apply: a substitution feature changes the glyph id, not
an outline, and outlines are cached per glyph id. See the design doc.

### 6. Letter spacing

**Status: Yes** since `t3/proseframe-spacing` ([spacing.md](spacing.md)).
`Typography::body_spacing` and `heading_spacing` set it per block kind, in ems, and a mark's or
an annotation's look can set it for its run (`Look::letter_spacing`). Shaping takes it into
account, so wrapping, the caret, hit testing and selection follow. GPUI sets it through the
host's `RunFields`, on a fork whose text runs carry it. What follows is the audit as it was
read.

**Status then: No.** The GPUI fork has `TextRun::letter_spacing`
(`vendor/zed/crates/gpui/src/text_system.rs:1100`, applied by the macOS text system at
`vendor/zed/crates/gpui_apple/src/text_system.rs:713`), patched in for this purpose. Proseframe
never sets it: its runs take the default of zero (`text_run`,
`crates/proseframe/src/gpui/compat.rs:70`). `Typography` has no field for it.

**In Meaning**: tighter tracking on large headings, looser on small caps and all-caps runs, and a
user setting beside the typeface, size and weight the Settings window already has.

**Size: S–M.** A field on `Typography` (page-wide, maybe per heading level), passed to each run;
egui's `extra_letter_spacing` and cosmic's letter spacing for the other front ends, and an
advance in `MonoShaper`. Positions come from shaping, so the caret, hit testing and selection
follow with no change. Per run (for small caps) is M.

### 7. List markers and counters

**Status: Yes** since `t3/proseframe-lists` ([lists.md](lists.md)), except `1.1` outline
numbering. A numbered item takes a start number and continued numbering
(`Command::SetListNumbering`), and a list its marker style: decimal, letters, Roman numerals,
disc, circle or square (`Command::SetListMarker`). `Typography::number_markers` and
`bullet_markers` set the page's markers per depth, 1. a. i. by default. Paste reads `<ol start>`,
`<li value>`, `type`, `list-style-type` and Word's list paragraphs; copy writes them, and a
multi-block copy's plain text writes the markers it shows. Marker color, size and inside markers
are not built. What follows is the audit as it was read.

**Status then: Partly.**

- Bullets are `•` at every depth. Numbers are decimal with a period (`1.`) at every depth
  (`crates/proseframe/src/view/layout.rs:5496-5501`).
- Numbering starts at 1. Any block that is not a list item ends the list, so the next item
  starts again at 1 (`crates/proseframe/src/view/layout.rs:3548-3566`). There is no start
  number and no "continue numbering".
- There are no letter or roman styles (a., i.), no `1.1` outline numbering, no marker color or
  size of its own (markers are drawn in the muted ink at the block's size), and no inside
  markers.
- Markers sit right-aligned against the text with a gap, as CSS's outside markers do
  (`crates/proseframe/src/view/paint.rs:560`). That part matches.

**In Meaning**: an interview guide with numbered questions and notes between them restarts at 1
after each note. Nested outlines of a chapter or a codebook read better with 1. / a. / i. A
pasted Word list that starts at 4 starts at 1.

**Size: M.** The marker text and the counters are in one place in the layout, and no shaper
changes. The cost is the model: a start or continue attribute, a style per depth, paste and copy,
and Word round trip.

### 8. Balanced and pretty wrapping

**Status: Yes** since `t3/proseframe-wrap` ([wrap.md](wrap.md)). `Typography::body_wrap` and
`heading_wrap` set a `TextWrap` per block kind: `Balance` wraps a block of at most
`balance_row_limit` rows at the narrowest width that keeps its row count, and `Pretty` moves words
down into a short last row, changing at most the last four rows. Rows are aligned against the
full column, and a line break balances each line on its own. `Auto` everywhere by default. The
layout does it; no shaper or front end changed. What follows is the audit as it was read.

Rows were filled greedily by the text stack's wrapper.

**In Meaning**: `balance` for headings, document titles, excerpt cards and pull quotes, so a
two-row heading is not one long row and one word. `pretty` for reading text, so a paragraph does
not end on a single short word.

**Size: M.** The layout reshapes a block at narrower widths and keeps the narrowest width with
the same number of rows (balance), or reshapes the last rows when the last is too short
(pretty). It costs more shaping per block, so it fits headings and short blocks first. The
per-keystroke rule (only what changed) still holds, since it is per block.

### 9. Hyphenation

**Status: Yes** since `t3/proseframe-hyphens` ([hyphenation.md](hyphenation.md)).
`Typography::body_hyphenation` and `heading_hyphenation` set a `Hyphenation` per block kind: the
mode (`None`, `Manual`, the default, or `Auto`), the hyphen drawn and the limits a dictionary
break keeps. Dictionaries are Knuth–Liang patterns behind the `hyphenation` feature, English
embedded, chosen by the block's `lang` or `Typography::language`. The layout makes every break and
draws the hyphen at the row's end; soft hyphens never reach a shaper.

As the audit read it: there were no dictionaries. Run since: for a soft hyphen (U+00AD), GPUI's
line breaker (ICU, `vendor/zed/crates/gpui/src/text_system/line_wrapper.rs:544`) breaks after it
and draws no hyphen, and on macOS GPUI's shaper splits the advance of the letter before it
between that letter and the soft hyphen, so a caret beside it sits inside the letter.

**In Meaning**: narrow columns, such as excerpts in the inspector, the margin rail and side
panes, where long words leave ragged gaps. It is close to required for justified text (item 16).

**Size: L.** It needs patterns per language (Knuth–Liang; English is a few hundred KB), breaks
fed into the text stack's wrapper, the hyphen glyph drawn and measured at the end of a row, and
the caret and hit testing kept on the real characters. `hyphenate-character` and
`hyphenate-limit-chars` come with it.

### 10. Right-to-left and mixed-direction text

**Status: Yes** since `t3/proseframe-bidi-caret`, after `t3/proseframe-bidi-layout`
([bidi.md](bidi.md)). A text block's
direction is its `dir` attribute (`model::TextDirection`; absent, its first strong character
decides) and `Command::SetTextDirection` sets it. Each row is ordered by UAX #9 (the
`unicode-bidi` crate) after the paragraph is wrapped, each directional run shaped and painted in
its direction; a right-to-left paragraph sets start alignment, indents and list markers on the
right. The caret takes the side of a direction change its affinity names, clicks land on the
character under the point, selections paint one piece per visual segment, and paste and copy
carry `dir`. Left and Right move on screen; Shift-arrows, word moves and Cmd-arrows move through
the text, read through the paragraph's direction. Accessibility runs are cut where the direction
changes and report it. egui draws Hebrew and Arabic words right to left and reads their glyphs
back to their letters. Left open: the line clamp's ellipsis and the margin rail's word
measurements read a right-to-left row as left to right ([bidi.md](bidi.md#open)).

As the audit read it: "Left to right only" (`crates/proseframe/src/extension/layout.rs:40`). On
GPUI, CoreText drew right-to-left glyphs in their visual order, but the caret, clicks and selection
followed logical order, spread evenly across the row; egui drew such words garbled. Run since: GPUI
wraps a line by walking its glyphs in visual order, so its rows of right-to-left text broke inside
words; the GPUI shaper now breaks such lines itself.

**In Meaning**: interviews in Arabic, Hebrew, Persian or Urdu, an English report quoting a
participant in one of them, and researchers who write in those languages. The tools Meaning is
compared with support right-to-left text. It does not matter for an English-only pilot.

**Size: XL.** Bidi runs (UAX #9) in the layout, visual caret movement and affinity, selections
split across direction runs, paragraph direction, alignment by `start` and `end`, and every
shaper's glyph order.

### 11. Line breaking in Thai, Lao, Khmer and Burmese

**Status: Yes**, since this page was written, on the GPUI fork: `thai-line-breaks.patch` breaks
those four scripts between words with ICU4X's dictionaries, built once
(Meaning's `vendor/README.md`, entry 51). Dawson approved it at the measured cost of
about 1 MB of app size. Chinese and Japanese are unchanged. The egui and cosmic front ends wrap with
their own breakers, which this does not change.

One limit remains, seen in the Thai, Lao, Khmer and Burmese story:

- ICU4X's dictionary (2.4) mis-segments some words, so a row can still start inside one: it
  breaks "หลังบ้านจนถึงเย็น" as หลัง | บ้านจ | นถึ | งเ | ย็ | น. That is the library's data.

Khmer and Burmese glyphs are reordered by shaping. When a line's glyphs are out of order,
Proseframe's GPUI shaper sets GPUI's rows aside and wraps again itself (`logical_row_starts`,
`crates/proseframe/src/view/shaper.rs`). That wrap broke only after spaces, so the dictionary's
breaks did not reach those two scripts in a Proseframe page, and a row of Burmese could even
split a letter from its mark (ငါးစာ | း). It now takes its break opportunities from GPUI's
wrapper (`LineWrapper::break_indices`, made public by `line-break-indices.patch`, entry 52), the
same cached dictionary segmenter, so all four scripts break between words in the page. Its rows
then start at the first glyph of their first cluster, so a vowel drawn before its consonant (the
េ of Khmer នៅ) is painted on the row that holds it. With crates.io GPUI the wrap still breaks
after spaces only. What follows is the state this was written in.

**Status then: No.** GPUI's breaker is ICU's `new_for_non_complex_scripts`
(`vendor/zed/crates/gpui/src/text_system/line_wrapper.rs:545`), which leaves out the dictionaries
those scripts need. They have no spaces between words, so rows break only at spaces, or between
any two letters when a row overflows.

**In Meaning**: transcripts and documents in those languages. CJK is not affected: ideographs
break between characters under UAX #14.

**Size: M.** A fork patch to use ICU's full segmenter, which brings in more data.

### 12. Decoration styles and skip-ink

**Status: Yes**, since this page was written: wavy, double and dashed lines, an underline below
the descenders and skip-ink, on a look's `Line` and page-wide on `DecorationStyle`
([decorations.md](decorations.md)). What follows is the state it was written in.

- Underline and strikethrough thickness and offset, page-wide: `DecorationStyle`
  (`crates/proseframe/src/view/typography.rs:52`, set at `:294`).
- Per mark or annotation look: solid or dotted, a thickness, an offset in pixels or em, and an
  ink of its own (`Line`, `crates/proseframe/src/view/look.rs:209-272`), plus a wash behind the
  text. That covers `text-decoration-color`, `-thickness` and `text-underline-offset`.
- Missing: wavy, double and dashed lines; `text-decoration-skip-ink` (a line that breaks around
  descenders); `text-underline-position: under`. The glyph walk exists for skip-ink
  (`crates/proseframe/src/extension/glyphs.rs:3` names it as a use), and nothing uses it for that.

**In Meaning**: wavy lines for spelling and grammar, if Meaning gets a checker. Skip-ink for
links and underlined text in the reading face, where an underline through descenders looks
heavy. Double or dashed lines to tell kinds of codes or suggestions apart.

**Size: S** for wavy, double and dashed (a painter path per style). **M** for skip-ink (outline
intersections per row, cached with the layout).

### 13. Tabs and tab stops

**Built** after this audit: `Typography::tab_size`, a block's own start, center, end and decimal
stops, and Word's tabs and stops through paste and copy ([tabs.md](tabs.md)). What follows is
the audit as it was read.

**Status: No.** No tab stops and no `tab-size`. The Tab key indents a list item or moves to the
next cell (`crates/proseframe/src/engine/keymap.rs:555`), so typing never inserts a tab. Plain
text pasted with tabs keeps them. How wide CoreText draws a tab, against GPUI's wrapper measuring
it as one glyph, was not run.

**In Meaning**: transcripts pasted or imported from Word often separate speaker and words, or
time and words, with tabs. Code blocks are rare in research writing.

**Size: S** for a fixed tab size (advance to the next multiple of a width, in the layout's
positions and in paint). **M** for real tab stops.

### 14. Selection painting

**Built** after this audit: a selected line break paints a narrow box
([line-breaks-headings-trim.md](line-breaks-headings-trim.md)). The selected-text color is not
built. What follows is the audit as it was read.

**Status: Partly.** Selections are one rectangle per row, drawn under the text, with node and
cell selections and a per-node-view tint (`crates/proseframe/src/view/paint.rs:506-522`). What a
browser does that this does not:

- a selected line break, or an empty paragraph inside the selection, draws nothing (the
  contract in `crates/proseframe/src/extension/layout.rs`, "empty rows and newlines produce no
  rectangle"). A browser draws a narrow box there, so a selection that crosses empty lines
  reads as one piece;
- a color for the selected text itself (`::selection { color }`).

**In Meaning**: selecting several paragraphs of a source to code them. Gaps at empty lines make
it look like two selections.

**Size: S** for the line-break box. The text color is S on GPUI and more on the others.

### 15. Line height, heading levels, text-box trim

**Built** after this audit: heading levels 4 to 6 and text-box trim
([line-breaks-headings-trim.md](line-breaks-headings-trim.md)). What follows is the audit as it was
read.

**Status: Partly.**

- Line height in pixels per block kind (body and three heading levels), with the glyph box
  centered in the row as CSS's half-leading does
  (`crates/proseframe/src/view/layout.rs:1115`, baseline at `:8608`). That matches.
- Headings 4 to 6 take level 3's size (`clamp(1, 3)`,
  `crates/proseframe/src/view/typography.rs:384`), though the schema allows six levels. A pasted
  `<h4>` looks like an `<h3>`.
- No `text-box-trim` and `text-box-edge` (trimming the half-leading above the cap height and
  below the baseline), so the first row's ink sits lower than a box's padding says.

**In Meaning**: trim for excerpt cards, the inspector and fit-to-content boxes, where the text
should sit optically centered in its padding. Heading 4 to 6 for documents pasted from Word.

**Size: S** for more heading levels. **M** for trim (the face's cap height and x-height from
the shaper's metrics, then a trimmed block box).

## Reading polish

### 16. Justified text

**Status: Yes** since `t3/proseframe-align` ([alignment.md](alignment.md)). `justify` spreads every
row but the last of a paragraph line over its spaces; `justify-all` (Word's distribute, CSS
`text-align-last: justify`) spreads the last row too. A justified row is painted a word per paint
line, so GPUI's missing justify (`vendor/zed/crates/gpui/src/style.rs:439`) needs no fork patch.
`Typography::justify_stretch_limit` leaves a row ragged rather than widen its spaces past 0.5 em.
Not done: `text-justify: inter-character` (spacing between letters), which CJK text wants, and
hyphenation (item 9), which narrow justified columns want.

**In Meaning**: a book-like reading mode, or a draft that looks like the printed thesis. Most
screen writing apps leave text ragged, and without hyphenation (item 9) justified narrow columns
open rivers.

**Size: L.** Spread each row's slack over its spaces, in the positions and in paint. GPUI paints
a whole shaped line at one origin, so this needs per-glyph painting (as the reflow hooks do) or
a fork patch.

### 17. Hanging punctuation

**Built** after this audit: `first`, `last`, `allow-end` and `force-end`, per block kind
([hanging-punctuation.md](hanging-punctuation.md)). What follows is the audit as it was read.

**Status: No.**

**In Meaning**: an opening quotation mark at the start of a quoted passage or a participant's
quoted words hangs into the margin, so the text edge looks straight. Small, and visible to a
reader who cares about type.

**Size: M.** The same seam as first-line indent: move the first row left by the opening
punctuation's width, and let the end of a row's punctuation overhang the column.

### 18. Per-run font size and family

**Status: No.** One size and one reading family per block. GPUI shapes a line at one size
(`vendor/zed/crates/gpui/src/text_system.rs:726`). Marks choose bold, italic and the mono
family only.

**In Meaning**: what items 2 and 3 need when the face has no `sups` or `smcp`. Also a smaller
size for an aside or a quoted fragment inside a paragraph. See also the inline-code side finding
below.

**Size: L.** A fork patch for per-run size in GPUI's line layout, the row metrics taking the
largest run, and every shaper.

### 19. Language tagging

**Status: Partly** since `t3/proseframe-hyphens` ([hyphenation.md](hyphenation.md)). A text block's
`lang` attribute (`builtin::LANG`) is pasted from HTML `lang` (the block's own or the element
around it) and copied as `lang`, kept through Enter and a change of type, saved and merged; a
block without one is in `Typography::language`. Hyphenation reads it. No run carries a language
(a `lang` on a `<span>` is not read), and the shaper is not told it, so no `locl` forms.

As the audit read it: no run or block carried a language.

**In Meaning**: hyphenation needs it (item 9). So do the font's `locl` forms (Polish, Romanian and
Serbian letter shapes, Chinese and Japanese ideograph variants) and language-aware quotation
marks in typography input rules. It matters once interviews in other languages come in.

**Size: M**, mostly model: a block or mark attribute, paste and copy of `lang`, passed to the
shaper.

### 20. Display case

**Built** after this audit: [display-case.md](display-case.md). What follows is the audit as it
was read.

**Status: No.** Commands change the case of the text itself (the engine's case commands), but
there is no display-only `text-transform`.

**In Meaning**: an all-caps or small-caps label kept as ordinary text underneath. Mostly
interface chrome, which Meaning draws itself.

**Size: M.** Transforming before shaping is easy. The caret and hit testing must map back where
the length changes (ß to SS).

### 21. Word spacing

**Status: Yes** since `t3/proseframe-spacing` ([spacing.md](spacing.md)): `TextSpacing::word`
beside the letter spacing. The layout gives each space its own run with more letter spacing, so
no shaper and no GPUI patch needed a word spacing of its own, and justify still reaches both
edges.

**Status then: No**, and GPUI has no word spacing either.

**In Meaning**: hardly any. It comes with justification.

**Size: S–M.**

### 22. Drop caps, `::first-letter`, `::first-line`

**Status: No.**

**In Meaning**: book conventions (a drop cap, or small caps on the opening line of a chapter).
Low for a research app.

**Size: L** (a first glyph set over several rows, and the rows beside it wrapped around it).

## Does not matter now

### 23. Pages: widows, orphans, breaks

**N/A.** Proseframe has no pages. `widows`, `orphans` and `break-*` matter to Word and PDF
export, which have their own writers.

### 24. Vertical text, ruby, emphasis marks

**Status: No.** `writing-mode`, `text-orientation`, `text-combine-upright`, ruby and
`text-emphasis` are all absent.

**In Meaning**: ruby (readings over Japanese kanji) only if Japanese transcripts come in.
Vertical writing is not used in research writing.

**Size: L for ruby, XL for vertical.**

### 25. Text shadow

**Status: Yes**, since this page was written: `Look::with_shadow` ([decorations.md](decorations.md)).

**In Meaning**: none on reading surfaces.

**Size: S.**

## Already there

| CSS | In Proseframe |
| --- | --- |
| `text-indent` (positive, first row) | `Typography::first_line_indent` ([first-line-indent.md](first-line-indent.md)) |
| `white-space: pre-wrap` | every space is kept; a space a soft wrap swallowed stays on the row it ended (`LineFragment`, `crates/proseframe/src/view/shaper.rs`) |
| `line-break` (UAX #14), no-break space, word joiner | ICU line breaker in GPUI (`vendor/zed/crates/gpui/src/text_system/line_wrapper.rs:544`); inline atoms held whole (`ShapeRequest::no_break`) |
| `overflow-wrap: anywhere` | a word wider than the column breaks at a grapheme boundary (`line_wrapper.rs:166-175`) |
| `max-width` (the measure), padding | `Typography::max_width`, `padding` |
| `line-height`, half-leading | per block kind, glyph box centered (item 15) |
| `-webkit-line-clamp`, `text-overflow: ellipsis` | `Sizing::FitContent` line clamp with an ellipsis step (`crates/proseframe/src/view/fit.rs`, `Step::Ellipsis` in `crates/proseframe/src/view/paint.rs:148`) |
| `font-weight`, `font-style`, a separate bold family | `Typography::weight`, `bold_weight`, `bold_family`; CoreText synthesizes a missing cut |
| `font-variation-settings` | `Typography::variations`, applied by the host's font builder (GPUI only) |
| `font-optical-sizing: auto` | CoreText sets `opsz` from the size (`vendor/zed/crates/gpui_apple/src/open_type.rs:291`) |
| `font-kerning`, standard ligatures | the face's defaults, by CoreText |
| `color` per run | `TextColors` extensions (`StyledRun::color`) and mark looks (`Ink`) |
| `text-decoration` color, thickness, offset | item 12 |
| `list-style-position: outside` | markers right-aligned before the text (item 7) |
| `list-style-type`, `<ol start>`, `<li value>` | item 7 ([lists.md](lists.md)) |
| `caret-color`, caret width, blink | `Theme::caret`, `CaretStyle` |

## Side findings

- **Inline code size differed between front ends.** `Typography::code_size` scaled code blocks
  everywhere, but only egui scaled inline code. Fixed: egui and the cosmic renderer scale it, and
  GPUI does where the host installs `RunFields::set_size`. Upstream GPUI shapes a line at one
  size, so without the host's fields inline code stays at the size of the text around it.
- **The reference list loses three kinds of formatting the citation crate makes.** Small caps,
  superscript and subscript (items 2 and 3), and its hanging indent (item 1).
- **Paste keeps fewer heading levels than it reads.** `<h4>` to `<h6>` arrive as levels 4 to 6
  and are drawn as level 3 (item 15). Fixed: each level has its own size.
- **Meaning's reading face misstates its cap height.** Gambetta's OS/2 `sCapHeight` is its
  x-height, 450 of 1000 units, so a cap-height trim takes too much in Meaning
  ([line-breaks-headings-trim.md](line-breaks-headings-trim.md)).
- **Meaning's reading settings** are typeface, size, weight, line spacing, line length,
  paragraph spacing and first-line indent (`ReadingStyle`, `crates/editor-look/src/lib.rs:136`).
  Each of them reaches Proseframe now. Nothing in the settings saves a value that nothing draws.

## Not verified

These were read from code and not run:

- How CoreText draws a tab inside a GPUI line, and whether the row's width agrees with GPUI's
  wrapper (item 13). Settled since by a probe with GPUI's macOS text system: CoreText sets a tab
  to the next multiple of 28 px from the start of the whole unwrapped line, whatever the row or
  the font size, and ignores letter spacing on it; GPUI's wrapper counts every tab as 28 px. They
  disagree, so the layout now shapes a tab as a space it widens itself ([tabs.md](tabs.md)).
- That no hyphen is drawn at a soft-hyphen break (item 9). Settled since by a probe with GPUI's
  macOS text system: no hyphen is drawn, GPUI breaks after the soft hyphen, and the letter before
  it shares its advance with it.
