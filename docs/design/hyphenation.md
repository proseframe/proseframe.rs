# Hyphenation

Items 9 (`hyphens`, soft hyphens, `hyphenate-character`, `hyphenate-limit-chars`,
`hyphenate-limit-lines`) and, in part,
19 (`lang`) of the [CSS text audit](css-text-audit.md). The user guide is the "Hyphenation"
section of [`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

Meaning's case: narrow columns (inspector excerpts, the margin rail, side panes) where a long
word leaves a ragged gap, and justified text, which opens wide spaces without it.

## What it is

How words break is style, set per block kind as [spacing](spacing.md) and [wrap](wrap.md) are.
Which language a block is in is document content, a block attribute as
[alignment](alignment.md) is. Soft hyphens are document text.

| Item | What |
| --- | --- |
| `view::typography::Hyphens` | `None`, `Manual` (the default, CSS's own), `Auto` |
| `view::typography::Hyphenation { mode, character, min_word, min_before, min_after, max_consecutive }` | the mode, the hyphen drawn (`-`), the limits a dictionary break keeps (5, 2, 2, as Chrome's `hyphenate-limit-chars: auto`), and the most rows in a row that end with a hyphen (`Some(2)`, CSS's `hyphenate-limit-lines`; `None` for no limit) |
| `Typography::body_hyphenation` | paragraphs, list items and any other block that is not a heading or code |
| `Typography::heading_hyphenation: [Hyphenation; 6]` | heading levels 1 to 6 |
| `Typography::language: String` | the language of a block without `lang`, a BCP 47 tag; default `en-US` |
| `BlockStyle::hyphenation` | the block's resolved setting; mode `None` in a code block |
| `model::builtin::LANG` | the block attribute `"lang"`, a string, on paragraphs, headings and list items |
| cargo feature `hyphenation` | adds the `hypher` crate with its `english` and `alloc` features: the dictionaries |

Every block is `Manual` by default, so text changes only where a soft hyphen already is. No new
method on the document, the view, the layout, the editor or any adapter trait; no command; no
layout internal made public; no host hook to register a dictionary.

## How the layout does it

`view/layout/hyphenated.rs`, called from the greedy wrap of each paragraph line
(`wrapped::wrap_piece`), which balance and pretty already go through.

1. **Soft hyphens never reach a shaper.** A block with a U+00AD goes through the substitution
   path inline atoms use (`shape_with_atoms`), which shapes it with each soft hyphen taken out and
   maps the rows back to the real text. The positions are kept, in the shaping text's bytes, as
   break points. Why: on macOS GPUI's ICU wrapper breaks after a soft hyphen and draws no hyphen,
   and GPUI's shaper gives the soft hyphen half the advance of the letter before it, so a caret
   beside it sits inside the letter (probed with GPUI's macOS text system, Gambetta, Stornoway and
   Helvetica). Taking them out makes every shaper agree without a change to any of them.
2. **Break points.** In `Manual` and `Auto`, after each soft hyphen. In `Auto` with a dictionary,
   also the dictionary's points in every run of letters of at least `min_word` letters, keeping
   `min_before` and `min_after`, in words without a soft hyphen. A point must have a letter that
   is not whitespace on each side.
3. **Greedy with hyphens.** The line is wrapped greedily by the shaper, as before. For each row
   in order: if the shaper moved the next word whole to the next row, or cut a word too wide for
   a row, the row takes the latest break point of that word that fits with the hyphen's width
   (measured once per line with `Shaper::measure_run_text`). The rows above it are shaped again as
   one piece (two when the row is inside a word cut over several rows, so that word's rows stay
   its own), the row is shaped alone with the hyphen character added after its text, and the rest
   of the line is wrapped again from the break with the hanging indent. When the row comes back
   wider than its room, or the rows above it come back as a different number of rows, the line
   keeps the shaper's rows from there. A row directly after `max_consecutive` hyphenated rows is
   not considered, so its word moves whole (or is cut). No line ends with a hyphen, so a run of
   hyphenated rows never crosses a line break, and counting per line is enough.
4. **The hyphen is paint only.** The broken row's fragment is trimmed to its real characters,
   and its width is kept beside the rows. Its paint line keeps the hyphen glyph. So the caret, hit
   testing, selection, decorations, copy, find and the accessibility tree see the word whole. A
   soft hyphen at a break stays on the row it ends (`end_rows_with_soft_hyphens`), so the caret can
   sit after it at the row's end or before the next row's first letter.
5. **Alignment.** `aligned::set_rows` counts the hyphen in the row's width, so a centered row
   centers with it and a justified row spreads to put it on the edge, and it adds the hyphen to the
   row's last paint piece.
6. **Balance and pretty.** Balance bisects over the hyphenated greedy wrap, so its rows break the
   same way at a narrower width. Pretty chooses its tail rows after spaces only, as before, and
   never starts its tail after a hyphenated row.
7. **Glyphs.** `row_glyphs` reports the hyphen as a glyph of the row's last character (the soft
   hyphen itself at a soft-hyphen break), so reflow motion keys it apart from the next row's first
   letter.

Incremental relayout is unchanged: a keystroke lays out and hyphenates only its own block
(tested).

A fix on the way: `real_fragments`, which maps substituted rows back to the real text, moved
every row back to x 0. That dropped the center and end shift of any aligned block shaped through
substitution, inline atoms included. It now keeps the row's x.

## What it costs

Only a block whose mode can break pays: `Manual` with a soft hyphen in the block, or `Auto` with a
dictionary for its language. Such a block is wrapped a line at a time (as balance and pretty
already are). Counted in calls to `Shaper::shape`, per line, where a pass is one call, or up to
three when the line's first row has a first-line or hanging indent:

| What | Calls, at most |
| --- | --- |
| the line's greedy wrap | one pass |
| each row broken with a hyphen | two passes (the rows above it, the rest of the line), one shape of the row with its hyphen, and one more when the row is inside a word too long for a row |
| measuring the hyphen | one `measure_run_text` per line that has break points |
| aligned rows | as before: the hyphen joins the row's last piece, no extra call |

The dictionary runs once per word of such a line, in microseconds, with no allocation for words
under 45 bytes. `tests/view/hyphens.rs` counts the calls with a counting shaper and asserts the
bound.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: `lang` is a block attribute written key by key (`model/blocks.rs`), so it merges and reloads like `align` (tested on Automerge and Yrs); soft hyphens are text |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: they never see a soft hyphen (`view/layout.rs`, `shape_with_atoms`), and a hyphenated row is an ordinary `Shaper::shape` call with no wrap limit (`view/layout/hyphenated.rs`, `with_hyphen`) |
| GPUI fork | none |
| GPUI front end | none: `paint_block_text` paints each paint line at `line_left` (`gpui/glyphs.rs:303`), the hyphen inside it |
| egui front end | none: the toolkit seam adds `line_left` (`view/seam/toolkit.rs:228`) |
| Cosmic renderer | none: `SkiaSurface` paints each line where `BlockText::lines` places it, `line_left` included (`proseframe-cosmic/src/surface.rs`) |
| `row_glyphs` (extensions) | core: a glyph past its row's last character is that character's (`view/glyphs.rs`, `RowGlyphs::byte`) |
| Reflow motion, accessibility, find, copy | none: they read fragments, glyphs and the document text |
| A third-party front end | none, if it paints every paint line as it was shaped; a paint line may draw one glyph past its row's text |

## Dictionaries and licenses

The `hypher` crate (MIT OR Apache-2.0, no dependencies) embeds Knuth–Liang patterns from the
hyph-utf8 package as finite automata, so nothing loads at run time. It was chosen over the
`hyphenation` crate, which builds its dictionaries with serde and bincode and loads them at run
time, because `hypher` adds no dependency and takes each language as a cargo feature.

Proseframe's `hyphenation` feature turns on `english` (about 27 KB) and `alloc`. A host adds
languages by turning on more of `hypher`'s features in its own manifest. Cargo merges them, and
`hypher::Lang::from_iso` then finds them by the tag's language part, so no hook or method is
needed. A language with no dictionary compiled in breaks only at soft hyphens.

The patterns' licenses, from each file's header (the headers of the other 38 files were not
read):

| Language | File | License |
| --- | --- | --- |
| English (embedded) | `hyph-en-us.tex`, © 1990, 2004, 2005 Gerard D.C. Kuiken | permissive notice: copy and distribute freely, keep the copyright and the notice (in Proseframe's NOTICE) |
| German | `hyph-de-1996.tex` | MIT |
| French | `hyph-fr.tex` | MIT |
| Spanish | `hyph-es.tex` | MIT/X11 |
| Dutch | `hyph-nl.tex` | LPPL 1 or later |
| Italian | `hyph-it.tex` | LPPL 1.3 or later, or MIT |
| Portuguese | `hyph-pt.tex` | BSD-3-Clause |
| Swedish | `hyph-sv.tex` | LPPL 1.2 or later |
| Polish | `hyph-pl.tex` | MIT, or public domain under Knuth's conditions |
| Russian | `hyph-ru.tex` | LPPL 1.2 or later |

`hypher` excludes the pattern files from its published crate, so their notices are not in the
build; a host that embeds another language carries that language's notice itself.

## Paste, copy and Word

`engine/html.rs` reads a block's `lang` (or `xml:lang`), or the one of an element around it, as
`builtin::LANG`; a `lang` on an inline element is not read, and a value that is not a language
tag (letters, digits and hyphens, at most 35) is dropped. Copy writes `lang="…"` on the block's
own element. Paste keeps U+00AD, raw or as `&shy;`, `&#173;` or `&#xAD;`, and copy writes it raw in
HTML and text. Word writes `lang` on spans (`<span lang=EN-GB>`), which is not read; Meaning writes
no `.docx`.

## Tests

`crates/proseframe/tests/view/hyphens.rs`, properties over random text of long words and soft
hyphens, block kinds, widths, first-line and hanging indents, all five alignments and all three
wrap styles, using the 10 px monospace shaper and `hypher` itself as the oracle for dictionary
points:

- every row fits its column with its hyphen, and the hyphen is drawn at the row's end;
- no more rows in a row end with a hyphen than `max_consecutive` (none, 0, 1 and 2 at random), and
  a row left without a hyphen though a point fit follows that many hyphenated rows;
- a row ends with a hyphen only at a soft hyphen (`Manual`) or a dictionary point within the
  limits (`Auto`), never at a line's end, and, wrapped greedily, only where the word would not fit
  whole, at the latest point that fits; and a row left without a hyphen had no point that fit;
- with `None` no row ends with a hyphen and a soft hyphen takes no room;
- the hyphen is a glyph of the row's last character, and a caret at the break sits at the row's
  end upstream and at the next row's start downstream;
- rows tile, carets round-trip through hit testing and glyphs paint at their carets with each
  hyphenation mode: that is `tests/view/typography.rs`, one property over every typography
  setting mixed together;
- the accessibility text and copy hold the document's text, with no hyphen the layout drew;
- a block in a language with no dictionary breaks only at soft hyphens;
- a typed key lays out and hyphenates only its own block;
- the shaping calls per line stay within the bound above.

`tests/engine/html.rs`: `lang` read from a block and from the element around it, and written
back as `lang` by the next copy. Not tested here any more: `xml:lang`, a `lang` on an inline
element or with an invalid value being ignored, and soft hyphens pasted raw or spelled and copied
raw. `tests/engine/alignment.rs`: a block keeps its language through Enter, a change of
type and a list. `tests/model/blocks.rs`: a document without `lang` saves unchanged, and a block
with it reloads with it. `tests/engine/concurrent_edits.rs`: a peer's language survives a merge
beside another peer's alignment. Each requirement was seen to fail once on a mutation of its code.

## Chosen, not decided

- The default is `Manual` everywhere, CSS's own, so nothing hyphenates by itself.
- The limit on hyphenated rows in a row counts within a paragraph line (a line break ends a run,
  since no line ends with a hyphen). Balance and pretty keep it: balance wraps with the same rule,
  and pretty only takes hyphens away.
- The hyphen is `-` (U+002D), not U+2010, which some faces lack; one character, not a string.
- The limits are 5, 2 and 2, Chrome's, and apply to dictionary breaks only. A soft hyphen breaks
  wherever it is.
- A word with a soft hyphen breaks only there, as CSS says; dictionary points inside such a word
  are ignored.
- Dictionary points are found per run of letters, so `well-known` and `don't` are hyphenated in
  their letter runs and punctuation never counts as a letter.
- A word too wide for a row is hyphenated before it is cut.
- Pretty's tail rows break after spaces only, so a word greedy hyphenated in the last four rows
  of a line may be set whole when pretty moves it.
- The hyphen is not underlined or struck through with its word.
- The language attribute is on paragraphs, headings and list items, not code blocks. Only its
  language part picks the dictionary (`en-GB` uses the American English patterns).
- A surface with formatting off still takes a pasted language: it is not formatting. A paste into
  an empty block keeps the block's own language.
- The page's default language is `en-US`.

## Decided

Dawson, 2026-11-25:

- `Hyphenation` limits how many rows in a row may end with an added hyphen, as CSS's
  `hyphenate-limit-lines` does. The default is 2.
- Meaning turns on the `hyphenation` feature and sets `Hyphens::Auto` in its narrow columns only:
  the margin rail (comments and notes), inspector excerpts and side panes. The page's own text
  stays `Manual`.

What that changed in Meaning:

- The margin rail's notes, both a code application's notes and standalone notes, hyphenate their
  paragraphs and list items: `annotate::note_editor::NoteEditorStyle::typography`, the one
  typography every note editor is built from, sets `body_hyphenation.mode` to `Auto`, and
  `annotate` turns on the `hyphenation` feature. Note headings stay `Manual`.
- Inspector excerpts are not Proseframe text: `ui::excerpt_card` sets them with GPUI's own text
  (`shape_text` and `line_wrapper`), so no `Typography` reaches them and they do not hyphenate.
- No side pane or comment in the app is a Proseframe editor yet, so there was nothing to set.
- The page, sources and transcripts build on `editor_look::typography`, which stays `Manual`.

## Open

- `locl` forms and per-run language (audit item 19) are not done: no run carries a language and
  the shaper is not told one.
