# Small caps

Item 3 of the CSS text audit ([css-text-audit.md](css-text-audit.md)). Dawson said yes to it on
2026-11-23. The citation crate made small caps per piece and the reference list dropped them.

## What it does

A built-in mark, `small-caps`: lowercase letters drawn as capitals the height of a lowercase
letter, as CSS's `font-variant-caps: small-caps` does. Capitals, digits and punctuation keep
their size.

| Where | What happens |
| --- | --- |
| Keys | Cmd-Shift-K toggles it (Ctrl-Shift-K on other platforms), as in Word |
| Paste | `font-variant: small-caps` and `font-variant-caps: small-caps` set the mark; `font-variant: normal` inside one clears it |
| Copy | `<span style="font-variant:small-caps">`, which Word reads |
| GPUI | the face's own small capitals (`smcp`) when it has one for every lowercase letter of the run; otherwise each lowercase letter is drawn as its capital at `Typography::small_caps` of the run's size (through the host's `RunFields::scaled`) |
| The text | unchanged: copy, find, spelling and the caret see the lowercase letters typed |
| Reference list | a piece the citation style sets in small caps gets the mark |

Chosen, not decided (the size is a slider in the story):

- Made-up small capitals at 70% of the text's size, as browsers draw them.
- `small-caps` only, not `all-small-caps`: capitals stay full size, as citation styles and CSS's
  `small-caps` ask. A pasted `all-small-caps` is dropped.
- Word's key. Meaning binds nothing to Cmd-Shift-K.
- A letter whose capital is longer than the letter (German ß becomes SS) or takes more bytes is
  drawn as it is, not as a small capital, so the drawn text and the document keep one
  character per character.

Not built:

- egui and the cosmic renderer draw the letters as they are.
- Assistive technology is not told about small capitals, as it is told about no formatting yet.
- In-text citations stay as they are, as with superscript. None of the four bundled citation
  styles sets small caps in its reference list.

## How

`StyledRun::small_caps` carries the fraction from the typography when the mark is on. The GPUI
shaper shapes the run once with `smcp` and once without, and keeps `smcp` when every lowercase
letter's glyph changed (capitals are left alone by `smcp`, so they are not asked about).
Otherwise it splits the run into pieces of lowercase letters and pieces of everything else, and
sends GPUI the lowercase pieces as their capitals in a run at the smaller size. The text GPUI
shapes then differs from the block's only in those letters, each the same length in bytes as
the letter it stands for, so every byte index the shaper hands back, and every caret, click and
selection, still refers to the block's own text. `MonoShaper` advances a small capital by the
scaled advance, so the layout's geometry properties cover mixed rows.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: one more flag mark |
| GPUI shaper | the `smcp` check and, through the host's `RunFields::scaled`, the split into scaled capitals (`gpui/shaper.rs`, `gpui/runs.rs`) |
| GPUI front end | none: the smaller runs are runs at their own size (`run-size.patch`) |
| egui and cosmic shapers | none: they draw the letters as they are |
| `MonoShaper` | scaled advances for small capitals (`view/shaper.rs`) |
| A third-party shaper | none required; to draw small capitals, read `StyledRun::small_caps` |

## In Meaning

Gambetta, the reading face, has no small capitals, so every small capital in the app is the
made-up kind.
