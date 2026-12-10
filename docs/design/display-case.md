# Display case

Item 20 of the [CSS text audit](css-text-audit.md): CSS's `text-transform` (`uppercase`,
`lowercase`, `capitalize`). Meaning's case: an all-caps label or heading kept as ordinary text
underneath. The user guide is the "Display case" section of
[`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

## What it is

Style, not document content, set per block kind as [spacing](spacing.md) is, and per look.
Nothing is stored, so paste, copy and a Word round trip have nothing to carry.

| Item | What |
| --- | --- |
| `view::typography::TextCase` | `None` (as typed, the default), `Upper`, `Lower`, `Capitalize` |
| `Typography::body_case` | paragraphs, list items and any other block that is not a heading or code |
| `Typography::heading_case: [TextCase; 6]` | heading levels 1 to 6 |
| `BlockStyle::case` | the block's resolved case; `None` in a code block |
| `Look::case(TextCase)` | a mark's or an annotation's look draws its run in that case in place of the block's; a higher `rank` wins; `TextCase::None` draws a run as typed inside a block in capitals |

No new method on the document, the view, the layout, the editor or any adapter trait, and no
layout internal made public. `StyledRun` is unchanged: a shaper is never told about case.

## How the layout does it

1. **Which letters.** `block_text` (`view/layout/spoken.rs`) gives each run the block's case, or
   its look's (`Look::text_case`, highest rank last), or none for inline code, and expands that
   to one case per laid-out character, drawn runs included (they take the block's).
2. **The mapping.** `view/layout/cased.rs` maps each character to what it is drawn as, and keeps
   only the ones that change. Uppercase is `char::to_uppercase` (Unicode's full mapping: `ß` to
   `SS`, `ﬁ` to `FI`, `ŉ` to `ʼN`). Lowercase is `str::to_lowercase`, walked a character at a
   time, so a capital sigma at the end of a word is drawn `ς`. Capitalize puts the first
   character of each UAX #29 word, when it is a lowercase letter, in its titlecase form, which
   differs from uppercase for the `ǆ ǉ ǌ ǳ` digraphs, `ß` (`Ss`), the Latin and Armenian ligatures
   (`ﬁ` to `Fi`), the Greek letters with iota subscript, and Georgian (titlecase is itself). By
   the block's language (`lang`, else `Typography::language`): Turkish and Azerbaijani draw `i`
   as `İ`, `I` as `ı`, `İ` as `i`, and `I` with a combining dot as `i`; Lithuanian drops a
   combining dot above after `i`, `j` or `į` in capitals, and keeps it in lowercase `I`, `J`, `Į`
   before an accent and in `Ì Í Ĩ`.
3. **Shaping.** A block where any character changes takes the substitution path inline atoms and
   soft hyphens already use (`shape_with_atoms`, `view/layout.rs`): each character is shaped as
   its mapping, each run's length is recounted in the shaped text's bytes, and every character
   a letter became maps back to it in `BlockLayout::atom_bytes`. A block where nothing changes
   (all `None`, or only digits, or text already in that case) takes the plain path as before.
4. **No caret inside.** A mapping longer than one character is a no-break range, so no row
   wraps or is cut between the two capitals of an `ß`, and a hyphenation point inside it is
   dropped (`Hyphenating::points`). The rows map back to the stored characters, so `xs` holds a
   caret at each stored character boundary only: the `ß` is one character with a cell as wide as
   `SS`. Hit testing, selection, decorations and accessibility bounds read `xs`, so a click
   anywhere on the `SS` lands before or after the `ß`, and selecting part of it selects it.
5. **Glyphs.** `row_glyphs` reports both glyphs of `SS` as glyphs of the `ß`.

Copy, find, spelling and the accessibility tree read the document's text, which never changes.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: style, not document data |
| Shapers (GPUI, egui, cosmic, `MonoShaper`) | none: they shape the letters in their case as ordinary text (`view/layout.rs`, `shape_with_atoms`) |
| GPUI fork | none |
| GPUI front end | none: it paints paint lines as shaped, and finds a shadow's glyphs and their inks through `row_glyphs` (`gpui/paint_hooks.rs`), which maps bytes back |
| egui front end | a shadow's glyphs are found by mapping each glyph's shaped byte through `atom_bytes` (`egui/toolkit.rs`); before, a shadow after an inline atom fell on the wrong glyphs too |
| Cosmic renderer | the same (`proseframe-cosmic/src/painter.rs`, `hooks.rs`) |
| `row_glyphs` (extensions) | core: a character may have several glyphs (`view/glyphs.rs`) |
| Reflow motion, accessibility, find, copy | none: they key glyphs by byte and cluster, and read the document's text |
| A third-party front end | none, if it paints paint lines as shaped; one that compares a shaped glyph's byte with the block's text maps it through `BlockLayout::atom_bytes`, as inline atoms already required |

## Tests

`crates/proseframe/tests/view/display_case.rs`, properties over random text with `ß`, `ﬁ`, `ﬂ`,
`ŉ`, `ǆ`, `İ`, Greek in both cases, final-sigma words, combining marks, Arabic, digits and
punctuation, in paragraphs and headings, each block kind in a random case:

- the shaper is handed the text in its case (oracles: `str::to_uppercase`, `str::to_lowercase`,
  and UAX #29 words with Unicode's titlecase), while the document text, the layout's text, the
  accessibility tree and copy hold the text as typed;
- in all three directions, all five alignments, with letter spacing and small caps on a random
  range: every character paints exactly as many glyphs as its mapping has characters, each
  inside its own cell, a click between the glyphs of one character lands before or after it,
  and every stored grapheme has room between its carets;
- rows tile and carets round-trip through hit testing in every case and direction: that is
  `tests/view/typography.rs`, one property over every typography setting mixed together;
- a word in capitals breaks with a hyphen (soft or, with the `hyphenation` feature, from the
  dictionary) or a cut only between stored characters;
- a mark's look cases only its own letters, `TextCase::None` keeps a run as typed in a heading in
  capitals, and the look of higher rank wins.

`cased.rs` has unit tests of titlecase where it differs from uppercase and of the Turkish and
Lithuanian rules. `proseframe-cosmic/tests/it/decorations.rs`: a shadowed run after letters
whose capitals are shorter and longer in bytes shadows the same glyphs as the capitals typed.
Each was seen to fail on a mutation of its code. Shots of 16 Proseframe stories, light and
dark, are byte for byte the same before and after.

## Chosen, not decided

- Inline code and code blocks keep the case typed, as they keep their spacing. CSS would
  transform inline code too.
- A look's case replaces the block's for its run, as its letter spacing does.
- Capitalize changes only a word's first character, and only a lowercase letter: `3rd`, `ǅ`
  and `(hello` give `3rd`, `ǅ` and `(Hello`. Words are UAX #29's, so `don't` is one word and
  `well-known` two (`Don't`, `Well-Known`).
- Greek uppercase keeps its accents (`ΟΔΥΣΣΈΩΣ`), as Unicode's mapping does; Firefox drops
  them for Greek, which CSS allows but does not require.
- The Lithuanian rules look at the character right before or after (skipping combining marks),
  not at canonical combining classes. Dutch `ij` capitalized as `IJ` is not done.
- The empty-document hint and list markers are drawn as typed.
- Language is the block's, as hyphenation reads it; no run carries a language.

## Not built

- `full-width` and `full-size-kana` (CSS Text 3's other transforms).
- egui's shadow fix has no test of its own: egui has no pixel test rig here; it is the same
  change as the cosmic one, which is tested.
