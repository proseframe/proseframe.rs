# Line styles, skip-ink and text shadow

Items 12 (decoration styles and skip-ink) and 25 (text shadow) of the
[CSS text audit](css-text-audit.md).

## What it is

| CSS | Proseframe | Default |
| --- | --- | --- |
| `text-decoration-style: wavy`, `double`, `dashed` | `Line::wavy`, `Line::double`, `Line::dashed` on a look; `DecorationStyle::underline_style`, `strikethrough_style` (`LineStyle`) page-wide | solid |
| `text-underline-position: under` | `Line::below_descenders`; `DecorationStyle::underline_below_descenders` | off |
| `text-decoration-skip-ink: auto` | `Line::skip_ink`; `DecorationStyle::skip_ink` | off (CSS's default is on) |
| `text-shadow` | `Look::with_shadow(Shadow::new(ink).offset(x, y).blur(r))` | none |

Proseframe's defaults draw exactly what they drew before: shots of eleven existing Proseframe
stories, light and dark, are byte for byte the same before and after the change.

A skip-ink line breaks wherever a glyph's outline crosses the line's band, with a gap of 1.5
times the line's thickness (at least 1.5 px) on each side; it applies to underlines, not to a
strikethrough, as in CSS. A line below the descenders puts its top at the bottom of the glyph
box; a look's `offset` then moves it from there. Double is two lines of the line's thickness, a
thickness apart, centered where one line would sit. Dashed is dashes three thicknesses long with
gaps of two. Wavy is a sine wave of amplitude `max(thickness, 1)` and wavelength six amplitudes,
centered where a straight line would sit.

Reading outlines takes the `skip-ink` cargo feature (off by default), which brings in `skrifa`,
as `hyphenation` brings in `hypher`:

```toml
proseframe = { version = "0.3", features = ["skip-ink"] }
```

Without it, `Line::skip_ink` and `DecorationStyle::skip_ink` are still there, so a caller's code
is the same either way, and a line that asks to skip ink is drawn whole. Meaning turns it on
through `editor-look`, which sets `DecorationStyle::skip_ink` in Meaning's typography (see
Decided); the storybook turns it on too.

There is no page-wide text shadow: a shadow is a property of a kind of text (a mark or an
annotation kind), and a page-wide one has no use on a reading surface.

## The API

| Item | What |
| --- | --- |
| `view::look::Line::{wavy, double, dashed}` | constructors beside `solid`, `dotted` |
| `view::look::Line::{below_descenders, skip_ink}` | builders |
| `view::look::Shadow` (`new`, `offset`, `blur`), `Look::{with_shadow, without_shadow}` | the shadow part of a look |
| `view::typography::LineStyle` | `Solid`, `Dotted`, `Dashed`, `Double`, `Wavy`; `#[non_exhaustive]` |
| `DecorationStyle::{underline_style, strikethrough_style, underline_below_descenders, skip_ink}` | four fields; the struct is `#[non_exhaustive]` |
| `extension::shaper::Shaper::face` | optional, default `None`: the face a `FontDescriptor` is drawn from, with its bytes |
| `adapter::front_end::paint::Step::{Polyline, Shadow}` | two new steps |
| `adapter::front_end::paint::{TextShadow, Decorations::shadows}`, `adapter::front_end::Glyphs::Shadow` | what a front end draws a shadow from; a surface that ignores `Glyphs::Shadow` draws the text without it |
| `adapter::front_end::Glyphs::Shadow`, `Drawn::Shadow` (testing) | the toolkit seam's shadow |

No method a caller of the document, the view or the layout has to call. The geometry of a wave,
a dot's radius and the skip-ink cache stay crate-private (`view::rules`, `view::crossings`):
`Stroke` and `RunDecoration` keep their public fields and gain private ones, so nothing outside
the crate can build one (nothing did).

## How it is done

The page-wide rules are cut into pieces once, when a block is laid out, and kept in
`BlockLayout::decorations`; a mark's line is cut with its block's marked runs. An annotation
kind's line is measured each frame, as before. A wave becomes a `Step::Polyline`, which the
shared paint walk hands to `Painter::stroke_polyline`, so no front end draws anything new for
the line styles.

Skip-ink reads a glyph's outline with `skrifa` from the face's bytes, flattens it, and keeps the
left and right edges of its ink inside the line's band: one interval per glyph, which is what
Skia's text intercepts give Chrome. The interval is cached in the `DocumentLayout` per face,
glyph, size and band. A mark's line reads each glyph's outline once and keeps the pieces with
the layout; an annotation's line, measured each frame, reads nothing after its first frame, and
neither does laying a block out again. The cache is emptied when the shaper's generation changes.

Meaning's annotation mode does its own ink-skip (`crates/annotate/src/ink_skip/`): it builds whole
glyph outlines with `skrifa`, dilates them with `i_overlay` and cuts its contour paths (the glass
selection and code outlines) with polygon booleans, on a worker thread. Proseframe cannot use it,
since `annotate` depends on Proseframe, and needs much less: a horizontal line only needs the
glyph's extent in a band. Both read the same bytes the same way (a `FontRegistry` lookup, the
`wght` and `ital` axes from the descriptor, the same synthetic-italic shear), so the two agree
on where a glyph's ink is.

A shadow is a `Step::Shadow` just before its block's `Step::Text`: under the glyphs, over the
selection. The front end draws the glyphs of the run's bytes again, moved by the offset and
inked in the shadow's color. None of GPUI, egui and the cosmic renderer can blur a glyph, so a
blurred shadow is drawn as the copies `TextShadow::copies` gives: one at the offset and two rings
of eight fainter copies, half the blur and the whole blur out, whose inks add up to the shadow's
own where they all overlap. While text moves after a change of what is hidden (`reflow`), a
moving block's shadow is not drawn.

## What it costs the adapters

| Adapter | Change | Checked in |
| --- | --- | --- |
| Store adapters (Automerge, memory, Yrs) | none: nothing is saved | no store file changed |
| `Shaper` implementors | `face` is optional; without it skip-ink draws the line whole; without the `skip-ink` feature the view never asks | `view/shaper.rs` |
| GPUI | with the `skip-ink` feature, `face` answers from the bytes `register_fonts` was handed, which it then keeps in a process-wide list (without it, nothing is kept); `GpuiSurface` and `ElementHooks` draw a shadow glyph by glyph (`paint_block_shadow`) | `gpui/fonts.rs`, `gpui/shaper.rs`, `gpui/toolkit.rs`, `gpui/glyphs.rs` |
| egui | no `face`: its glyphs do not name themselves (`GlyphDetail::PositionsOnly`), so skip-ink draws the line whole; draws a shadow by copying each glyph's quad from the galley mesh | `egui/toolkit.rs` |
| cosmic (`proseframe-cosmic`) | `face` from its registry; `SkiaSurface` blits the run's glyphs for `Glyphs::Shadow` | `proseframe-cosmic/src/{shaper,surface}.rs` |
| A toolkit outside the crate (`Surface`) | a match on `Glyphs` without a wildcard arm must add `Shadow` | `view/seam/toolkit.rs` |
| Code that matches `Step` without a wildcard arm | must add `Polyline` and `Shadow` (three tests in the crate did) | `view/paint.rs` |
| Dependencies | `skrifa` 0.40 (pure Rust, the version `annotate` already builds), optional, behind the `skip-ink` feature; the feature is in `ci/checks.sh`'s feature lists, `crates/check-deps.sh` and `crates/check-layering.sh` beside `hyphenation` | `crates/proseframe/Cargo.toml` |

Platform-only faces (the system font, Georgia) are not in GPUI's list, so text set in them draws
a skip-ink line whole.

## Tests

- `tests/view/paint.rs`: a wave stays inside its band and reaches both edges across the whole
  run; double is two lines a thickness apart; dashed repeats equal dashes and gaps; below the
  descenders is under the glyph box and a strikethrough ignores it; a shadow is a step under its
  run's text with its bytes, offset, blur and ink.
- `tests/document/looks.rs`: skip-ink reads each glyph's outline at most
  once, and no frame or relayout after the first reads one again (a shaper that counts `face`
  calls, over the cosmic shaper and Noto Serif, with a mark and an annotation kind; with the
  feature); without the feature, the same underlines are each one piece and no outline is read.
- `proseframe-cosmic/tests/it/decorations.rs`, rendered in Noto Serif: a skip-ink underline never
  crosses a descender's pixels and is unbroken wherever no descender is near, and without
  skip-ink crosses them (with proseframe-cosmic's `skip-ink` feature, which turns on
  Proseframe's); with no descender it draws the same pixels as without skip-ink; the
  page-wide wavy underline and double strikethrough; a shadow lands only under its run, at its
  offset.

## Decided

- Underlines and links skip ink in Meaning (Dawson, 2026-11-25). `editor-look` enables
  Proseframe's `skip-ink` feature and sets `DecorationStyle::skip_ink` in Meaning's typography,
  so every page-wide underline and link underline on a Meaning page breaks around descenders.
  Annotation kinds' and marks' own lines are unchanged: each asks for it with `Line::skip_ink`.
  `editor-look/tests/platform_text/links_skip_ink.rs` holds it on the real text system in
  Meaning's reading face.

  What it costs, counted (calls to `Shaper::face`, each one glyph outline read, over the cosmic
  shaper and Noto Serif, the way `tests/document/looks.rs` counts them): a page of 20 paragraphs
  holding 200 links reads 30 outlines on its first layout, one per distinct glyph, and cuts the
  links into 520 pieces; the next frame reads none, an edit with a letter already on the page
  reads none, laying every block out again reads none, and typing a letter new to the page
  reads one. The feature adds no crate to the app: `skrifa` 0.40 was already in it through
  `annotate` (689 packages in `meaning`'s tree before and after). The app's dev binary grew by
  320,304 bytes (389,079,064 to 389,399,368, one build each at the same commit).

## Chosen, not decided

- Proseframe's default is off for skip-ink, so a host that does not ask draws as before.
- The skip gap (1.5 thicknesses, at least 1.5 px), the dash and gap lengths, the wave's amplitude
  and wavelength, the double line's gap: what browsers do, roughly. None is a setting yet.
- No page-wide text shadow.
- A shadow's blur drawn as soft copies rather than a true blur.
- `Shadow::new`'s offset of one pixel right and one down when none is given.
