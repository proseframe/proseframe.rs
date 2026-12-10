# OpenType features

Item 5 of the [CSS text audit](css-text-audit.md): `font-variant-numeric`,
`font-variant-ligatures` and `font-feature-settings`. The user guide is the "OpenType features"
section of [`crates/proseframe/docs/how-to/style.md`](../../crates/proseframe/docs/how-to/style.md).

## What it is

Style, not document content. Nothing is stored in the document, so paste and copy don't carry
it, and a Word round trip has nothing to keep.

| Item | What |
| --- | --- |
| `view::typography::FontFeatures` | `Copy`, no allocation: `numerals: Option<Numerals>` (lining, oldstyle), `figure_spacing: Option<FigureSpacing>` (proportional, tabular), `ligatures`, `discretionary_ligatures`, `contextual_alternates: Option<bool>`, `stylistic_sets: StylisticSets` (ss01 to ss20), `character_variants: CharacterVariants` (cv01 to cv99, each at value 1). `None` and no set are the face's own default |
| `FontFeatures::settings()` | the OpenType tags and values the choices make, what a shaper hands its text stack |
| `Typography::body_features` | paragraphs, list items and any other block that is not a heading or code |
| `Typography::heading_features: [FontFeatures; 6]` | heading levels 1 to 6, as `heading_sizes` |
| `BlockStyle::features` | the block's resolved features; the face's own in a code block |
| `Look::features(FontFeatures)` | a mark's or an annotation's look lays its choices over the block's; a higher `rank` wins |
| `StyledRun::features` | the run's resolved features: what a shaper reads |

No new method on the document, the view, the layout or the host, and no layout internal made
public. `FontFeatures` is `#[non_exhaustive]`, so fractions, ordinals or a slashed zero can be
added later without breaking a caller.

## How it works

1. `Typography::block_style` gives each block its kind's features. `block_text`
   (`view/layout/spoken.rs`) gives them to every run except inline code, as it gives the letter
   spacing.
2. A look with features lays them over the run's (`Look::style_glyphs`). Each choice the look
   makes replaces the block's; the rest stay. Stylistic sets and character variants add to the
   block's. The run is rebuilt from the document's marks at every layout, so a run keeps its
   look's features through edits that split or join it.
3. Each shaper hands `StyledRun::features.settings()` to its text stack.
4. GPUI: `run_for` merges the settings into the `Font` the front end built (after the host's
   font builder), replacing any setting of the same tag. The small-caps and superscript check
   then runs on that font: it shapes the run with and without `smcp` (or `sups`, `subs`) added,
   so the run's own features and the one the check adds end up in one `Font::features`. No
   second path.

### The glyph-outline cache

The audit asked that a feature that changes glyph shapes go into `FontDescriptor`, the key an
extension caches outlines under, in the same change. It does not go in, for two reasons found in
the code and on the real text system:

- A feature such as `onum` or a stylistic set substitutes one glyph for another. The glyph id
  changes; the outline of a glyph id does not. `annotate`'s ink skip keys its outline cache on
  face, glyph id and size (`crates/annotate/src/ink_skip/use_ink_skip_stencil.rs:141`), and GPUI
  says the same of its own glyph cache (`vendor/zed/crates/gpui_apple/src/text_system.rs:82`).
- The field could not be filled truly on macOS. GPUI maps each shaped run back to a font id by
  face instance, ignoring features (`gpui_apple/src/text_system.rs:509`). Shaping `1984 1984`
  in Stornoway with the second half `onum` comes back as one run under the `onum` font's id, so
  a descriptor would record the plain digits as oldstyle. Filling it truly needs a fork patch.

So `FontDescriptor` keeps its three fields, and its doc now says why features are not among
them. The test that guards the requirement behind the request (two runs that differ only in
features never share cached outlines) runs on real CoreText: their glyph ids differ.

## What it costs the adapters

Checked in the code on this branch.

| Adapter | Change |
| --- | --- |
| Store adapters (memory, Automerge, Yrs) | none: style, not document data |
| `MonoShaper` (`view/shaper.rs`) | none: features change no advance it draws |
| GPUI shaper (`gpui/shaper.rs:155`, `with_features` at `:308`) | merges the settings into the run's `Font::features` before the `smcp`/`sups` check |
| GPUI fork | none: `Font::features` is in the fork, in Zed's GPUI and in crates.io GPUI 0.2 (`gpui-0.2.2/src/text_system/font_features.rs:8`) |
| cosmic shaper (`proseframe-cosmic/src/shaper.rs:174`) | `Attrs::font_features`, which cosmic-text hands to harfrust (`cosmic-text-0.19.0/src/shape.rs:159`) |
| egui shaper | none, and it can't: see below |
| GPUI, egui and cosmic painters | none |
| Reflow motion, `row_glyphs`, accessibility | none |
| A third-party shaper | none required; to set features, hand `StyledRun::features.settings()` to its text stack. Without that it sets the face's defaults |
| Extensions that cut outlines | none: outlines are cached per glyph id, which a substitution feature changes |

## What each front end does

| Front end | Features | Where it falls short |
| --- | --- | --- |
| GPUI fork, macOS | yes: CoreText applies the list (`gpui_apple/src/open_type.rs:32`) | a feature the face lacks is ignored |
| GPUI fork, Windows | yes: DirectWrite typography (`gpui_windows/src/direct_write.rs:362`) | not run here |
| GPUI fork, Linux | yes: cosmic-text (`gpui_wgpu/src/cosmic_text_system.rs:90`) | not run here |
| cosmic | yes | none |
| egui | no | epaint's `TextFormat` has no features (`epaint-0.36.2/src/text/text_layout_types.rs:478`) and it shapes with none (`epaint-0.36.2/src/text/text_layout.rs:1433`) |
| `MonoShaper` | nothing to draw | none |

## Tests

- `tests/view/features.rs`: every run of each block kind takes its kind's features (body, heading
  levels 1 to 3 and 5, a list item); a code block and inline code
  keep the face's own.
- `tests/document/looks.rs`: a mark's look lays tabular figures over the block's oldstyle ones
  and its letters keep both through bolding the middle of the mark, typing inside it and
  joining its runs again.
- `tests/gpui_front_end/run_position.rs`: through the GPUI shaper and a stand-in text system, a
  block's features reach the `Font` of every run, beside the `smcp` and `sups` the face draws.
- `proseframe-cosmic/tests/it/contracts.rs`: in Noto Serif, tabular figures share an advance,
  proportional ones do not, and oldstyle figures are other glyphs.
- `ui-tests/tests/it/font_shaping.rs`: on the real macOS text system, Stornoway's tabular figures share
  one advance, its proportional ones do not, and `onum` gives other glyphs than `lnum`; in one
  line, a run with `onum` and a plain run of the same digits draw other glyph ids, so no outline
  cached for one is used for the other.

## Chosen, not decided

- One `FontFeatures` for all six heading levels in the story; the type takes one per level, as
  spacing does.
- A look's choices replace the block's one by one; stylistic sets and character variants add up.
  CSS's `font-variant-numeric` on a span resets every numeric choice it does not name; this keeps
  the page's oldstyle figures under a look that asks only for tabular ones.
- "Ligatures off" turns off `liga` and `clig`, as CSS's `no-common-ligatures` does.
- A character variant is turned on at its first alternate (value 1); CSS can pick another.
- List markers ("3.") keep the face's defaults: `Shaper::shape_label` takes no run, and passing
  features would change the shaper trait.
- Code is set without the page's features.
- Not built: fractions (`frac`), ordinals (`ordn`), slashed zero (`zero`), historical ligatures
  (`hlig`) and stylistic alternates (`salt`). Gambetta, the reading face, has `liga`, `salt`,
  `frac`, `case` and `sups` and no figure features or stylistic sets, so in Meaning only the
  standard-ligature switch changes anything until one of those is added or the face changes.
