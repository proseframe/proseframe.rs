# Style the editor

Set the editor's colors, fonts and sizes to match your app.

A [`Theme`](https://docs.rs/proseframe/latest/proseframe/view/theme/struct.Theme.html) supplies colors. A [`Typography`](https://docs.rs/proseframe/latest/proseframe/view/typography/struct.Typography.html) supplies font settings and lengths. Both have plain defaults.

## Colors

Start from `Theme::light()` or `Theme::dark()` and change the fields your app needs: background, text, selection, caret, link, code, table hairlines and the rest. `marks()` reads back the three colors the shaper bakes into text runs.

```rust
// src/style.rs
use proseframe::view::theme::{Color, Theme};
use proseframe::view::typography::Typography;

// Keep the default theme except for links and selections.
let mut theme = Theme::light();
theme.link = Color::rgb(0x0a5bd8);
theme.selection = Color::rgba(0x0a5bd833);
assert_eq!(theme.marks().link, theme.link);

// Use 17 px Georgia with 26 px lines and a column no wider than 640 px.
let mut typography = Typography::with_family("Georgia", None);
typography.body_size = 17.0;
typography.body_line_height = 26.0;
typography.max_width = 640.0;
```

On GPUI, `set_themes(light, dark)` gives the view a scheme for each window appearance and `set_theme_override` forces one. On egui, `set_theme` on the widget sets the one theme it draws with.

## Fonts in GPUI

A view made with `EditorView::new` takes its text family from the element it is placed in, as any GPUI text does, and sets code in the platform's monospace. The inherited fonts example, `crates/proseframe-examples/examples/inherited_fonts.rs`, puts one editor in a `div` with a family:

```rust,ignore
div()
    .size_full()
    .font_family("Georgia")
    .child(self.georgia.clone()),
```

Naming a family in a `Typography`, through `EditorView::with_typography` or `set_typography`, stops font inheritance. Fonts your app ships go to the text system through `proseframe::gpui::fonts::register_fonts` first.

## Fonts in egui

The egui adapter sets text in Noto Serif, with four font styles embedded in the crate, and code in egui's bundled monospace face. The family cannot be chosen yet. egui cannot use system fonts, and this adapter accepts no font files. Instead, change the sizes with a `Typography`; its family fields are ignored there.

## Sizes and spacing

A `Typography` has the body size and line height, a size and line height for each of the six heading levels, the gap after a block, the list indent, the quote inset, the column padding and measure, and the code, table, caret and decoration styles. Pass one to `with_typography` at creation, or to `set_typography` later, which lays every block out again.

`code_size` is the size of code as a fraction of the text around it, for code blocks and for inline code. Zed's GPUI shapes a line at one size, so on GPUI inline code follows it only when your GPUI's text runs take a size of their own and you install `RunFields::set_size` ([superscript](#superscript-and-subscript) needs the same); code blocks follow it everywhere.

## Scrolling during a drag

Drag a selection past the edge of the page and the page scrolls by itself, faster the further out the pointer is. The speed is in pixels a second, so it is the same on every display. `Typography`'s `autoscroll_speed` scales it: 1 by default, 2 for twice as fast.

The page goes straight to where that speed takes it. To ease it, give the view an easing. Each frame it is told where the page is, where it is heading and how much time passed, and it answers where the page should be now:

```rust,ignore
use proseframe::view::autoscroll::AutoscrollStep;

view.style_mut().set_autoscroll_easing(|| {
    // Runs once per drag: anything kept here starts fresh in the next one.
    |step: AutoscrollStep| {
        // Cover half of what is left every 40 milliseconds.
        let left = 0.5_f32.powf(step.elapsed.as_secs_f32() / 0.040);
        step.heading + (step.page - step.heading) * left
    }
});
```

Letting go or pressing Escape stops the page at once, whatever the easing. Under reduced motion the easing is skipped.

## Trim the space above and below the text

Each row is as tall as its line height, and the letters sit in the middle of it, so there is a little space above the capitals of the first row and below the baseline of the last. In a small box, a card or a note that fits its content, that space makes the text look lower in the box than its padding says. `text_box_trim` takes it away, the way CSS's `text-box: trim-both cap alphabetic` does: the top of the first row's capitals meets the top of the content, and the last row's baseline meets the bottom, so the padding you set is the space you see.

```rust
// src/style.rs
use proseframe::view::typography::{TextBoxTrim, Typography};

// Sit a short note's text in the middle of its padding.
let mut typography = Typography::default();
typography.text_box_trim = TextBoxTrim::Both;
```

`Start` trims only the top and `End` only the bottom. It's off by default. Only a block of text is trimmed: a code block, a block in a table cell and a block your application draws keep their space. The rows keep their line height, so the trim moves the text and shortens the content, and changes nothing else. The capital height comes from the shaper; with egui, which doesn't report one, the top is trimmed only to the top of the letters' box.

## Indent the first line of each paragraph

Books and long essays often set the first line of each paragraph in a little, instead of leaving space between paragraphs. `first_line_indent` does that, the way CSS's `text-indent` does: the first line starts that far in and wraps that much sooner, and the lines after it keep to the left edge.

```rust
// src/style.rs
use proseframe::view::typography::Typography;

// Set each paragraph's first line in by two em, with no gap between paragraphs.
let mut typography = Typography::default();
typography.first_line_indent = 2.0 * typography.body_size;
typography.block_gap = 0.0;
```

It goes to paragraphs of running text, including those in a quotation. Headings, code blocks, list items (and anything inside one) and paragraphs in table cells are left alone, because the marker already marks a list item's first line and a cell is too narrow for it. A line break inside a paragraph (Shift-Enter) doesn't start a new indent. If you split blocks into parts, one per speaker in a conversation for instance, each part is indented like a paragraph of its own.

The first paragraph of the document, and a paragraph right after a heading, start flush, as books set the opening paragraph of a chapter or section. Atom blocks between, such as an image or a rule, don't count: the paragraph after them still starts flush. To indent those paragraphs too, as `text-indent` on every paragraph would, set `indent_openings`:

```rust
// src/style.rs
use proseframe::view::typography::Typography;

// Indent every paragraph, the opening ones too.
let mut typography = Typography::default();
typography.first_line_indent = 2.0 * typography.body_size;
typography.indent_openings = true;
```

Clicks, the caret and selections follow the indented line, so a click in the indent lands at the start of the paragraph. In a narrow column the indent never takes more than half the line's width, so the first line always has room for words.

## Hang the lines under the first

A reference list, a glossary or a bibliography sets each entry with a **hanging indent**: the first line starts at the left edge and stands out, and the lines under it are set in, so the start of each entry is easy to find. CSS calls it `text-indent: hanging`.

A hanging indent belongs to one kind of block, not the whole page, so it comes from the node view of that block type. Ask for it in the view's insets with `with_hanging`:

```rust
// src/references.rs
use proseframe::extension::MeasureText;
use proseframe::extension::node::{Insets, NodeInfo, NodeView};

// Hang every line after the first of a reference entry by two em.
struct ReferenceEntry;

impl NodeView for ReferenceEntry {
    fn insets(&self, node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
        Insets::ZERO.with_hanging(2.0 * node.typography.body_size)
    }
}
```

Register it for the entry's block type with `set_node_view`, as any node view. A container's view can ask for a hang too, and then every paragraph inside it hangs.

Every line after the first hangs, including the lines after a line break (Shift-Enter). A block with a hanging indent takes no first-line indent, since the first line is the one that stands out. Clicks, the caret and selections follow the hung lines. As with the first-line indent, the hang never takes more than half the line's width. To change the hang later (the reader picked another style, say), ask the view's insets again with `invalidate_node_insets`, and the entries are laid out again.

A single paragraph can carry a hang of its own, as Word's hanging indent does: its `hanging-indent` attribute, set with `HangingIndent`, in pixels. It adds to any hang its view asks for, survives Enter and a change of block type, and comes through paste from Word (a negative `text-indent`) and back out in a copy:

```rust
use proseframe::model::{Block, HangingIndent, builtin};

let hung = Block::new(builtin::PARAGRAPH)
    .with_attr(builtin::HANGING_INDENT, &HangingIndent::from(96.0));
```

## Superscript and subscript

The built-in `superscript` and `subscript` marks set text smaller and above or below the line, as in R², H₂O or a footnote number. Cmd-Shift-= and Cmd-= toggle them (Ctrl on other platforms), a pasted `<sup>` or `<sub>` keeps them, and a copy writes them back as `<sup>` and `<sub>`, which Word and browsers read.

When the face has its own superior or inferior glyphs (the OpenType `sups` and `subs` features) for all ten digits and for every character of the run, the GPUI front end uses them: they're designed to sit well in the text. A face with superiors for only some digits gets none of them, so every raised number in it looks the same. Otherwise the run is set smaller and shifted. Two typography fields say how:

```rust
// src/style.rs
use proseframe::view::typography::Typography;

// Set superscript a little larger and higher than the default.
let mut typography = Typography::default();
typography.superscript.scale = 0.75;
typography.superscript.shift = 0.4;
// Subscript sits below the baseline, so its shift is negative.
typography.subscript.shift = -0.25;
```

`scale` is the run's size as a fraction of the text around it, and `shift` is how far its baseline moves, as a fraction of that size. The defaults are 70% and a third of the size up for superscript, a fifth down for subscript, close to what browsers do. The line keeps its height, the caret and selection treat the run as part of the line, and clicks land where the smaller letters are.

A front end draws what its text stack can. Zed's GPUI shapes a line at one size, so on GPUI only the face's own glyphs raise a run, unless your GPUI's text runs take a size of their own and you install `RunFields::set_size` with `proseframe::gpui::runs::set_run_fields`; then GPUI sets the smaller size and the shift. egui sets the size and aligns the run to the top or bottom of the line. The cosmic renderer sets both.

## Small capitals

The built-in `small-caps` mark draws lowercase letters as capitals the height of a lowercase letter, the way some citation styles set authors' names and a careful typesetter sets acronyms. Capitals stay as they are. Cmd-Shift-K toggles it (Ctrl-Shift-K elsewhere), a pasted `font-variant: small-caps` keeps it, and a copy writes that style back, which Word reads.

When the face has small capitals of its own (the OpenType `smcp` feature) for every lowercase letter of the run, the GPUI front end draws those. Otherwise each lowercase letter is drawn as its capital at a fraction of the size, like a browser does. The fraction is a typography field:

```rust
// src/style.rs
use proseframe::view::typography::Typography;

// Draw made-up small capitals at three quarters of the text's size.
let mut typography = Typography::default();
typography.small_caps = 0.75;
```

The made-up kind needs a GPUI whose text runs take a size of their own and the host's `RunFields::scaled`, as superscript does. egui and the cosmic renderer draw the letters as they are. The text underneath doesn't change: copying, searching and the caret all see the lowercase letters you typed.

## Display case

A label or a heading can be drawn in capitals while the document keeps the letters as you typed them, as CSS's `text-transform` does. `body_case` sets the case of body text (paragraphs and list items), and `heading_case` sets it for heading levels 1 to 6. Each is a `TextCase`: `None` (as typed, the default), `Upper`, `Lower` or `Capitalize`, which puts the first letter of each word in its titlecase form when it is lowercase and leaves the rest alone.

```rust
// src/style.rs
use proseframe::view::typography::{TextCase, Typography};

// Small headings in capitals, the rest as typed.
let mut typography = Typography::default();
typography.heading_case[3] = TextCase::Upper;
typography.heading_case[4] = TextCase::Upper;
```

Only the drawing changes. Copying, searching, spelling, screen readers and the saved document all see the letters you typed. The mapping is Unicode's full one, so a letter can become more than one: German `ß` is drawn `SS`, the ligature `ﬁ` is drawn `FI`, and a lowercase Greek sigma at the end of a word is drawn final. Such a letter is still one character: the caret goes before or after it, never between the two capitals, and selecting either of them selects the `ß`. In a block whose language is Turkish or Azerbaijani (`lang`, or `Typography::language`), `i` is drawn `İ` and `I` is drawn `ı`; in Lithuanian, the dot above an `i` is kept and dropped as the language does.

For one run, give a mark's or an annotation's look a case. It replaces the block's for the letters under the mark, and `TextCase::None` draws a run as typed inside a block set in capitals:

```rust
// src/label.rs
use proseframe::view::look::Look;
use proseframe::view::typography::TextCase;

// An all-caps label, spaced a little looser.
let label = Look::drawn().case(TextCase::Upper).letter_spacing(0.05);
assert!(label.draws());
```

Code blocks and inline code keep the case typed. Display case composes with small capitals (a lowercase run in small capitals stays small capitals), letter spacing, hyphenation, right-to-left text and justified rows.

## Italic headings

`heading_italic` sets heading levels 1 to 6 in the italic face, as CSS's `font-style: italic` does, so a small heading the size of body text still stands apart from it. Headings are upright by default.

```rust
// src/style.rs
use proseframe::view::typography::Typography;

// The two smallest headings in italics.
let mut typography = Typography::default();
typography.heading_italic[4] = true;
typography.heading_italic[5] = true;
```

Every run of the heading is drawn italic, and an italic mark inside it stays italic. Inline code in the heading keeps its own monospace face. Only the drawing changes: the document, copy and screen readers see no italic mark.

## Letter and word spacing

Large headings often read better a little tighter, and small text or capitals a little looser. `body_spacing` sets the spacing of body text (paragraphs and list items), and `heading_spacing` sets it for heading levels 1 to 6. Each is a `TextSpacing` with two values in ems of the text's size, so they scale with it: `letter` goes after every character, as CSS's `letter-spacing` does, and `word` goes after every space on top of that, as `word-spacing` does. Negative values tighten. Both are zero by default, which leaves the face's own spacing.

```rust
// src/style.rs
use proseframe::view::typography::{TextSpacing, Typography};

// Track body text out a little, and pull the largest heading in.
let mut typography = Typography::default();
typography.body_spacing = TextSpacing { letter: 0.01, word: 0.05 };
typography.heading_spacing[0] = TextSpacing { letter: -0.02, word: 0.0 };
```

Code blocks and inline code are set without it, so their columns stay lined up.

The spacing is part of shaping. Rows wrap with it, so a row with wider spacing still fits the column. The caret, clicks, selections and screen-reader bounds follow the letters where they are drawn, and a justified paragraph still reaches both edges: its spaces take the word spacing first and share out what's left of the row after it.

For one run, such as a name in small caps or an acronym in capitals, give a mark's or an annotation's look its own letter spacing. It replaces the block's for the letters under the mark:

```rust
// src/caps.rs
use proseframe::view::look::Look;

// Space the letters under the mark a twentieth of an em apart.
let caps = Look::drawn().letter_spacing(0.05);
assert!(caps.draws());
```

The spacing is style, not document content: it isn't saved in the document, paste doesn't bring it in, and copy doesn't write it out.

## Tabs and tab stops

Text pasted from Word often lines up a time, a speaker and their words with tabs. A tab moves the text after it to the next tab stop, measured from the block's start edge (the edge its rows keep to without a first-line or hanging indent; the right edge in a right-to-left paragraph). `tab_size` sets where the stops are in a block without stops of its own, as CSS's `tab-size` does: `TabSize::Spaces` puts them every so many spaces of the block's font, 8 by default, and `TabSize::Length` every so many pixels whatever the font, as a word processor does (Word's half inch is 48). A hanging indent is a stop too, as it is in Word.

A block can carry its own stops in its `builtin::TAB_STOPS` attribute, as Word's paragraphs do. Each `TabStop` has a position in pixels from the start edge and a kind: `Start` puts the text's start at the stop, `Center` centers it there, `End` puts its end there, and `Decimal` puts its first `.` there. Past the last stop, tabs go back to `tab_size`.

```rust
// src/tabs.rs
use proseframe::model::{Block, TabKind, TabStop, TabStops, builtin};
use proseframe::view::typography::{TabSize, Typography};

// Stops every four spaces in blocks without their own.
let mut typography = Typography::default();
typography.tab_size = TabSize::Spaces(4.0);

// Or every half inch, as Word sets them.
typography.tab_size = TabSize::Length(48.0);

// A line with a name at 96 px and the words after it at 200 px.
let stops = TabStops::from(vec![
    TabStop { position: 96.0, kind: TabKind::Start },
    TabStop { position: 200.0, kind: TabKind::Start },
]);
let line = Block::new(builtin::PARAGRAPH).with_attr(builtin::TAB_STOPS, &stops);
assert_eq!(TabStops::try_from(line.attr(builtin::TAB_STOPS).unwrap()), Ok(stops));
```

A tab is one character in the text. The caret steps over it, a click on it lands before or after it, a selection covers it, and copy keeps it. A tab that would pass the end of its row stops at the row's end. In a justified paragraph only the spaces after a row's last tab widen, so the text after a tab keeps to its stop; in a centered or end-aligned one the whole row moves, tabs and all.

Paste reads the tabs Word writes (`mso-tab-count`) and its `tab-stops` style, and copy writes both back so Word reads them. By default the Tab key keeps its meaning (indenting a list item, moving to the next table cell): it does not type a tab. Bind `tab` to `Command::IndentListItemOrInsertTab` for a Tab that types one at a caret outside lists and tables, as in a word processor.

## Hanging punctuation

A paragraph that opens with a quotation mark looks indented by it: the quote sits at the edge and the letters start a little in. Hanging punctuation sets the quote outside the edge so the letters line up with the rows below, as books set quotations and as CSS's `hanging-punctuation` does. `body_hanging_punctuation` sets it for body text and `heading_hanging_punctuation` for heading levels 1 to 6. Each is a `HangingPunctuation` with three parts:

- `first`: an opening bracket or quote that starts the paragraph hangs before the edge its first row starts at, past a first-line indent if there is one.
- `last`: a closing bracket or quote that ends the paragraph hangs past the other edge.
- `end`: whether a full stop or comma at the end of a row hangs. `HangEnd::Allow` hangs one only when its word would not fit otherwise, so the word stays on the row; `HangEnd::Force` hangs every one, so a justified or end-aligned row's letters meet the edge and the stop sits past it.

```rust
// src/hang.rs
use proseframe::view::typography::{HangEnd, HangingPunctuation, Typography};

// Quotes hang at both ends of a paragraph, and a stop or comma hangs
// at a row's end when it would not fit otherwise.
let mut typography = Typography::default();
typography.body_hanging_punctuation = HangingPunctuation {
    first: true,
    last: true,
    end: HangEnd::Allow,
};
```

Nothing hangs by default. Code blocks never hang.

A hung character does not count toward its row's width: rows wrap, center, end-align and justify as if it were not there, and it is drawn past the column's edge, so leave a little room beside the column for it. The caret, clicks and selections follow it where it is drawn. In a right-to-left paragraph the start is on the right and the end on the left; a stop inside a run of left-to-right words in a right-to-left paragraph is not at the row's end on screen, so it does not hang.

## OpenType features

Many faces carry more than one set of figures and ligatures. `body_features` sets which ones body text uses (paragraphs and list items), and `heading_features` sets them for heading levels 1 to 6, as CSS's `font-variant-numeric`, `font-variant-ligatures` and `font-feature-settings` do. Each is a `FontFeatures`:

| Field | Choices | OpenType |
| --- | --- | --- |
| `numerals` | `Lining` (the height of capitals) or `Oldstyle` (rising and falling like lowercase) | `lnum`, `onum` |
| `figure_spacing` | `Proportional` or `Tabular` (every figure one width, so numbers stack) | `pnum`, `tnum` |
| `ligatures` | standard ligatures such as fi and fl, on or off | `liga`, `clig` |
| `discretionary_ligatures` | decorative ligatures such as ct and st, on or off | `dlig` |
| `contextual_alternates` | letters that change with their neighbors, on or off | `calt` |
| `stylistic_sets` | sets 1 to 20 | `ss01` to `ss20` |
| `character_variants` | variants 1 to 99, each at its first alternate | `cv01` to `cv99` |

Every choice is `None` (or no set) by default, which is the face's own default, so `FontFeatures::default()` changes nothing. A face without a feature ignores it: oldstyle figures in a face that has none are its ordinary figures.

```rust
// src/style.rs
use proseframe::view::typography::{FigureSpacing, FontFeatures, Numerals, StylisticSets, Typography};

// Oldstyle figures in body text, and the face's third stylistic set.
let mut typography = Typography::default();
typography.body_features.numerals = Some(Numerals::Oldstyle);
typography.body_features.stylistic_sets = StylisticSets::default().with(3);

// Lining, tabular figures in every heading.
let mut headings = FontFeatures::default();
headings.numerals = Some(Numerals::Lining);
headings.figure_spacing = Some(FigureSpacing::Tabular);
typography.heading_features = [headings; 6];
```

Code blocks and inline code keep the face's own.

For one run, such as a column of times that should stack, give a mark's or an annotation's look its own features. Each choice the look makes replaces the block's, and the rest stay the block's, so tabular times in oldstyle body text get tabular oldstyle figures. Stylistic sets and character variants add to the block's.

```rust
// src/times.rs
use proseframe::view::look::Look;
use proseframe::view::typography::{FigureSpacing, FontFeatures};

let mut tabular = FontFeatures::default();
tabular.figure_spacing = Some(FigureSpacing::Tabular);
let times = Look::drawn().features(tabular);
assert!(times.draws());
```

The GPUI front end and the cosmic renderer set the features. egui can't: its text stack shapes every run with the face's defaults. The features are style, not document content: they aren't saved in the document, paste doesn't bring them in, and copy doesn't write them out.

A front end sets what its text stack can. The cosmic renderer sets both. egui sets both, but egui puts the spacing between letters, so the last character of each line has none after it. Zed's GPUI and GPUI from crates.io have no letter spacing in their text runs, so there GPUI sets text with neither. With a GPUI whose `TextRun` has letter spacing, install `RunFields::set_letter_spacing` with `proseframe::gpui::runs::set_run_fields`, and GPUI sets both where its text system spaces letters. Its Linux text system ignores the spacing.

## Balanced and pretty rows

Each row of a block takes as many words as fit, so a heading can end on one word under a long row, and a paragraph on one short word. `body_wrap` sets how body text's rows are broken (paragraphs and list items), and `heading_wrap` sets it for heading levels 1 to 6. Each is a `TextWrap`:

- `Auto`, the default, fills each row, as CSS's `text-wrap: auto` does.
- `Balance` evens the rows out, as CSS's `text-wrap: balance` does. The block keeps the number of rows `Auto` gives it, wrapped at the narrowest width that keeps that number. It is meant for headings, titles and other short blocks: a block of more than `balance_row_limit` rows (default 6) is wrapped as `Auto`.
- `Pretty` keeps a paragraph from ending on a short row, as CSS's `text-wrap: pretty` does. When the last row is shorter than `pretty_last_row` of the column (default 0.25), words move down to it from the rows before. Only the last four rows change, no row is added, and no row is left emptier than a word and the spaces around it. If no move makes the last row long enough, it takes as many words as those rules allow.

```rust
// src/style.rs
use proseframe::view::typography::{TextWrap, Typography};

// Even out headings, and keep paragraphs from ending on one word.
let mut typography = Typography::default();
typography.heading_wrap = [TextWrap::Balance; 6];
typography.body_wrap = TextWrap::Pretty;
```

Both choose among the places a row could already break, so they never break a word that `Auto` would keep whole. The rows are aligned against the full column, so a centered heading that balances stays centered, and a justified paragraph's rows still reach both edges. A line break (Shift-Enter) ends a line, and each line is balanced or made pretty on its own. The caret, clicks, selections and screen-reader bounds follow the rows as they are drawn.

Code blocks are always wrapped as `Auto`. Like spacing, the wrap is style, not document content.

## Hyphenation

In a narrow column a long word that doesn't fit leaves a ragged gap at the end of the row above it, and a justified paragraph opens wide spaces. Hyphenation lets the row take the start of the word, with a hyphen after it. `body_hyphenation` sets it for body text (paragraphs and list items), and `heading_hyphenation` for heading levels 1 to 6. Each is a `Hyphenation`, as CSS's `hyphens`, `hyphenate-character`, `hyphenate-limit-chars` and `hyphenate-limit-lines` set it:

| Field | What | Default |
| --- | --- | --- |
| `mode` | `Hyphens::None`, `Manual` or `Auto` | `Manual` |
| `character` | what is drawn at the end of a broken row | `-` |
| `min_word` | the fewest letters a word needs before the dictionary breaks it | 5 |
| `min_before` | the fewest letters a dictionary break leaves before the hyphen | 2 |
| `min_after` | the fewest letters a dictionary break leaves after it | 2 |
| `max_consecutive` | the most rows in a row that may end with a hyphen; `None` for no limit | `Some(2)` |

- `Manual`, the default, breaks a word only at a soft hyphen (U+00AD) in the text. A soft hyphen draws nothing and takes no room unless a row ends there. Text without one is set as before.
- `Auto` also breaks words where the dictionary of their language allows. A word with a soft hyphen still breaks only at its soft hyphens.
- `None` breaks no word, not even at a soft hyphen.

```rust
// src/style.rs
use proseframe::view::typography::{Hyphens, Typography};

// Hyphenate body text from the dictionary, and leave three letters
// on each side of a break.
let mut typography = Typography::default();
typography.body_hyphenation.mode = Hyphens::Auto;
typography.body_hyphenation.min_before = 3;
typography.body_hyphenation.min_after = 3;
typography.language = "en-GB".to_owned();
```

A word is broken only where it would otherwise move whole to the next row, or be cut because it's wider than the row. The row then takes as much of the word as fits with the hyphen. Once `max_consecutive` rows in a row end with a hyphen, the next row moves its last word whole instead. Hyphenation works with justified, balanced and pretty rows and with first-line and hanging indents. Code blocks are never hyphenated.

The hyphen is drawn, not written into the text. Copy, find and screen readers see the word whole, and the caret, clicks and selections stay on its letters. The caret can sit at the end of the broken row or at the start of the next.

### Dictionaries and languages

The dictionaries come with the `hyphenation` feature, which embeds the American English patterns (about 27 KB). Without the feature, `Auto` is `Manual`. A block's language is its `lang` attribute (`builtin::LANG`), which paste reads from HTML and copy writes back; a block without one is in `Typography::language` (default `en-US`). Only the language part of the tag counts (`en` of `en-GB`), and a language without a dictionary breaks only at soft hyphens.

For more languages, turn on the matching features of the `hypher` crate in your own manifest. Cargo merges them with Proseframe's, so no Proseframe call changes:

```toml
[dependencies]
proseframe = { version = "0.3", features = ["hyphenation"] }
hypher = { version = "0.1.8", default-features = false, features = ["german", "french"] }
```

Each language adds its patterns to your binary (German about 200 KB) under the license its file states; Proseframe's NOTICE has the English one. Like spacing, the hyphenation settings are style, not document content. The `lang` attribute and soft hyphens are document content: they are saved, merged, pasted and copied.

## Justified rows

How a paragraph is aligned is part of the document, not the style: see [Align paragraphs](align-text.md). One style field shapes justified text. `justify_stretch_limit` caps how much wider than usual a space in a justified row may grow, as a multiple of the font size (default 0.5), and a row that would need more is left ragged instead of gaping.

## List markers

Which numbers a list counts with, and its own marker style, are part of the document: see [Number lists](number-lists.md). The style says what a list that names no marker shows at each depth. `number_markers` and `bullet_markers` hold the markers of depths 0, 1 and 2, repeating from there; by default 1. a. i. and disc, circle, square.

## Dark mode

On GPUI the view follows the window appearance and picks between the two themes from `set_themes`. On egui the widget does not receive theme-change notifications, so read `ui.visuals().dark_mode` each frame and call `set_theme`, as the [egui guide](../getting-started/egui.md#make-it-yours) does.

## Everything is style data

Theme and typography fields control the view's drawing and measurements. Both structs are non-exhaustive, so build them from a constructor and set fields rather than writing a struct literal.

## See also

- [Theme and typography](../concepts/view-and-front-ends.md#theme-and-typography)
- [Add Proseframe to a GPUI app](../getting-started/gpui.md)
- [Add Proseframe to an egui app](../getting-started/egui.md)
