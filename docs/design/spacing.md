# Letter and word spacing

Items 6 (`letter-spacing`) and 21 (`word-spacing`) of the [CSS text audit](css-text-audit.md).
The user guide is the "Letter and word spacing" section of
[`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

## What it is

Style, not document content. Nothing is stored in the document, so paste and copy don't carry
it, and a Word round trip has nothing to keep.

| Item | What |
| --- | --- |
| `view::typography::TextSpacing { letter, word }` | in ems of the text's size; `letter` after every character, `word` after every U+0020 space on top of it; a NaN or infinite value counts as zero |
| `Typography::body_spacing` | paragraphs, list items and any other block that is not a heading or code |
| `Typography::heading_spacing: [TextSpacing; 6]` | heading levels 1 to 6, as `heading_sizes` |
| `BlockStyle::spacing` | the block's resolved spacing; zero in a code block |
| `Look::letter_spacing(em)` | a mark's or an annotation's look spaces its run in place of the block's letter spacing; a higher `rank` wins |
| `StyledRun::letter_spacing` | pixels after each character of the run: what a shaper sets |

No new method on the document, the view or the layout, and no layout internal made public.

## How it works

The layout resolves everything into `StyledRun::letter_spacing`, the only thing a shaper reads:

1. `block_text` (`view/layout/spoken.rs`) gives each run the block's letter spacing (`spaced_run`),
   except inline code. A look with a letter spacing then replaces it (`Look::style_glyphs`).
2. Word spacing needs no shaper support. Before shaping, `view/layout/spaced.rs` gives every
   space its own run with the word spacing added to its letter spacing. The no-break spaces an
   inline atom, a token or hidden text is shaped as get zero, so a chip keeps its width; the atom's
   unit is measured unspaced for the same reason.
3. The shaper sets each run's spacing and wraps with it. Rows fit the column, and `xs` carries the
   spacing, so the caret, hit testing, selection, decorations, `row_glyphs` and accessibility
   bounds follow with no change.
4. Justify ([alignment.md](alignment.md)) works on the spaced rows. A row's slack is what is left
   after the word spacing, and its word-by-word paint pieces are shaped from the same spaced runs.
   `justify_stretch_limit` compares the extra width with the font size, so word spacing doesn't
   use up the limit.

Glyph outlines don't change. Spacing moves glyphs and leaves their shapes alone, and an extension
that cuts outlines (`annotate`'s ink skip) keys them on face, glyph and size and places them from
`row_glyphs` each frame. Its cut cache depends on the block layout's generation, which a
typography change bumps. So the `FontDescriptor` key (`view/fonts.rs`) holds, and its doc now
says so.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: style, not document data |
| `MonoShaper` (`view/shaper.rs`) | adds each run's spacing to its advance and wraps by width, not by character count |
| GPUI shaper (`gpui/shaper.rs`, `gpui/compat.rs`) | one call: `spaced(run, letter_spacing)` hands the spacing to the host's `RunFields::set_letter_spacing` and does nothing without one |
| GPUI fork | `letter-spacing-runs.patch`: run merges compare `letter_spacing`, and a run with none on macOS removes the kern it took from the run before |
| egui shaper (`egui/shaper.rs`) | epaint's `extra_letter_spacing` goes before a glyph, so each run that changes the spacing starts with a one-character section at the previous run's spacing |
| cosmic shaper (`proseframe-cosmic/src/shaper.rs`) | `Attrs::letter_spacing`, in ems of the run's own size |
| GPUI, egui and cosmic painters | none: the shaped lines carry the positions |
| Reflow motion, `row_glyphs`, accessibility | none |
| A third-party shaper | sets `StyledRun::letter_spacing` after each character and wraps with it; without that its text is unspaced, but the geometry still matches what it shaped |

## What each front end does

| Front end | Letter | Word | Where it falls short |
| --- | --- | --- | --- |
| `MonoShaper` | yes | yes | none |
| cosmic | yes | yes | one spacing per glyph, so a ligature gets one for its characters (`cosmic-text-0.19.0/src/shape.rs:216`) |
| egui | yes | yes | nothing after the last character of a line: epaint adds the spacing before a glyph (`epaint-0.36.2/src/text/text_layout.rs:296`) |
| GPUI fork, macOS | yes | yes | CoreText's kern goes per glyph, as cosmic's does |
| GPUI fork, Windows | yes (`gpui_windows/src/direct_write.rs:1801`) | yes | not run here |
| GPUI fork, Linux | no | no | `gpui_wgpu/src/cosmic_text_system.rs` carries `letter_spacing` and never applies it |
| Zed's GPUI, crates.io GPUI | no | no | `TextRun` has no `letter_spacing`; the published front end cannot name the field, so it's set only through the host's `RunFields` |

## Tests

- `tests/view/spacing.rs`, properties over random paragraphs, block kinds, widths and spacings:
  every row fits its column; each character's advance grows by its letter spacing and each
  space's by the word spacing too, per block kind; a justified row with word spacing still
  reaches both edges.
- `tests/view/typography.rs`, one property over every typography setting mixed together: with
  letter and word spacing, carets are monotonic and hit tests return them, and glyphs paint at
  their carets under every alignment.
- `tests/document/looks.rs`: a mark's look spaces only its own letters.
- `tests/gpui_front_end/spacing.rs`: through the GPUI shaper and a stand-in text system that kerns
  as CoreText does, each letter and each space keeps its own spacing and glyphs paint at carets.
- `tests/egui/contracts.rs`, `proseframe-cosmic/tests/it/contracts.rs`: each shaper puts a run's
  spacing after its characters and wraps with it.
- `ui-tests/tests/it/font_shaping.rs`: on the real macOS text system, three runs (spaced, a wider space,
  none) are as wide as their spacings say.

## Chosen, not decided

- Units are ems of the block's size, so spacing scales with it. A look's em is of the block's size
  too.
- Word spacing widens U+0020 only. A no-break space is not widened, since an inline atom's
  placeholder is one.
- Code blocks and inline code take neither spacing.
- A look's letter spacing replaces the block's, as a CSS `letter-spacing` on a span does, and does
  not add to it.
- The spacing after the last character of a row is kept, as Chrome keeps it, so it counts in a
  centered or end-aligned row's width.
- Ligatures are not turned off when letter spacing is set (CSS says a browser should).
- List items take body spacing; there is no per-kind value for lists, quotations or table cells.
- The empty-document hint is spaced like the paragraph it stands in.
- Letter spacing shares `RunFields` with the per-run size and shift, one hook for what a forked GPUI's text runs take.
