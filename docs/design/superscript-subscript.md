# Superscript and subscript

Item 2 of the CSS text audit ([css-text-audit.md](css-text-audit.md)). Dawson said yes to it on
2026-11-23. The citation crate made superscript and subscript per piece and the reference list
dropped them; pasted `<sup>` and `<sub>` kept their text and lost their place.

## What it does

Two built-in marks, `superscript` and `subscript`, which exclude each other.

| Where | What happens |
| --- | --- |
| Keys | Cmd-Shift-= toggles superscript, Cmd-= subscript (Ctrl on other platforms), as in Word |
| Paste | `<sup>`, `<sub>` and `vertical-align: super / sub` set the mark; `vertical-align: baseline` inside one clears it; a `<sup>` inside a `<sub>` is superscript |
| Copy | `<sup>` and `<sub>`, which Word, Google Docs and browsers read |
| Layout | the run is set at `Typography::superscript` or `subscript`: its size as a fraction of the block's, and its baseline shifted by a fraction of the block's size |
| GPUI | the face's own `sups` or `subs` glyphs when the face has one for each of the ten digits and for every character of the run; otherwise the smaller, shifted run (through the host's `RunFields::set_size`) |
| Caret, clicks, selection | follow the smaller letters: every geometry query reads the shaped `xs`, which hold the smaller advances |
| Reference list | a piece the citation style sets raised or lowered gets the mark |

Chosen, not decided (his words were silent; the four values are sliders in the "Superscript and
subscript" story):

- Superscript at 70% of the text's size, its baseline raised by a third of the text's size.
  Subscript at 70%, lowered by a fifth. Browsers raise by a third and lower by a fifth, at
  about 83%; 70% sits closer to the size of a face's own superior figures.
- Word's keys, not Google Docs' (Cmd-. and Cmd-,): in Meaning Cmd-, opens Settings and Cmd-.
  opens the citation menu.
- The line keeps its height. A raised run never pushes the line above it away.
- The caret in a raised run is the line's caret, full height, not a small raised one.
- A run is set one way as a whole: the face's glyphs only when every character has one.

Not built:

- Assistive technology is not told that a run is raised. Proseframe reports no formatting to it
  yet (bold and italic neither); AccessKit's `vertical_offset` is where it would go.
- In-text citations drawn by the citation crate stay on the baseline: they are drawn as text
  runs without the citation's formatting. Only the reference list carries it.
- None of the four bundled citation styles (ASA, APA, Chicago author-date and notes) sets
  superscript in its reference list, so no list in the app shows one today. A numeric style
  (Nature, AMA, Vancouver) would.

## How

`StyledRun::position` carries `RunPosition::Super(Script)` or `Sub(Script)`, filled from the
marks and the typography. Each shaper sets the run as its text stack can:

- **GPUI.** The shaper shapes the ten digits, and the run's text, once with the face's `sups` (or
  `subs`) feature and once without; when every glyph of both changed, the face covers the run and
  the feature goes into the run's `Font::features`. Asking the digits of the face, not only the
  run, keeps every raised number in one face alike. Otherwise the host's `RunFields::set_size` gives the run's `TextRun` its own
  `font_size` and a `baseline_shift`. GPUI shapes a line at one size, so that needs the fork
  patch `run-size.patch` (`vendor/zed/crates/gpui/RUN_SIZE.md`): macOS sets each run at its own
  size, and GPUI's core moves the shifted glyphs' `position.y`, which the painter already adds.
  Zed's GPUI and GPUI 0.2 from crates.io have no per-run size, so without the feature a run the
  face does not cover stays on the baseline at full size. The feature is off in the published
  crate and on in Meaning (`editor-look`).
- **egui.** The run's format gets the smaller size and is aligned to the top of the row
  (superscript) or the bottom (subscript). egui has no baseline shift, so the rise is the
  difference in ascent, not the typography's.
- **Cosmic.** The run's attributes get their own metrics, and each of its glyphs' `y_offset`
  moves by the shift.
- **`MonoShaper`.** The run's characters advance by the scaled advance and sit at the shifted
  baseline, so the layout's geometry properties run over mixed-size rows.

A glyph walk (`row_glyphs`) gives each glyph its run's size: `ShapedLineData::run_font_size`,
which a shaper that never sets a run's size leaves at its default, the line's size.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: two more flag marks, stored like bold |
| GPUI shaper | the feature check (the ten digits and the run) and, through the host's `RunFields`, the run's size and shift (`gpui/shaper.rs`, `gpui/runs.rs`) |
| GPUI front end | none: GPUI paints each run at its size; the label painter takes a run's size too |
| egui shaper | the run's size and alignment (`egui/shaper.rs`) |
| Cosmic shaper | the run's metrics and the glyphs' offset (`proseframe-cosmic/src/shaper.rs`) |
| `MonoShaper` | scaled advances and shifted baselines (`view/shaper.rs`) |
| A third-party shaper | none required: a run it leaves on the baseline at full size is drawn as before. To draw it, read `StyledRun::position`; a shaper that sets a run's size reports it through `ShapedLineData::run_font_size` |
| GPUI fork | `run-size.patch`, and `run-size-gpui-kit.patch` for gpui-kit's run literals; Meaning's own `TextRun` literals name the two new fields |

## In Meaning

Meaning's `editor-look` installs `RunFields` for its GPUI fork, so every editor in the app (pages, sources, transcripts,
notes) sets superscript and subscript. Gambetta, the reading face, has superior figures for 1 to
4 only, and no inferior figures, so every superscript and subscript in it is the smaller, shifted
run (`crates/editor-look/tests/platform_text/gambetta_superscripts.rs`).

## Decided

Dawson, 2026-11-25:

- Superscript and subscript are drawn (scaled and raised or lowered), never a face's partial set
  of superior or inferior figures. A face's own `sups` or `subs` glyphs are used only when the face
  has them for all ten digits and for every character of the run, decided per face, not per run,
  so every raised run in one face matches. Gambetta, with superiors for 1 to 4 only, always gets
  the drawn run. The GPUI glyph path stays for faces with full superiors.
- Kept as built: 70% size for superscript, subscript and small caps.
