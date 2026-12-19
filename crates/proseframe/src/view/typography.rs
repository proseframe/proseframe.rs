//! Type sizes, line heights, block spacing, and every other length the
//! view lays out or paints with.
//!
//! [`Typography`] is style data the host supplies: nothing the view
//! measures or draws with is a constant of its own. Its [`Default`] is a
//! deliberately plain fallback, not a look.

use std::time::Duration;

use crate::model::{Block, ListMarker, ListStyle, Schema, builtin};

use crate::view::fonts::{MONO_FAMILY, READING_FAMILY};
use crate::view::shaper::Script;

/// A length that follows the space it sits in: `base * fraction`,
/// clamped to `min..=max`. What the base is depends on the field that
/// holds it (a block's text inset, a row's height).
///
/// A fixed length is `fraction: 0.0` with `min == max`
/// ([`Scaled::fixed`]). A `min` above `max` is not an error, since a host
/// may hand a user these numbers: `max` wins, and a NaN bound is no
/// bound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scaled {
    /// The share of the base.
    pub fraction: f32,
    /// The least it may be.
    pub min: f32,
    /// The most it may be.
    pub max: f32,
}

impl Scaled {
    /// The same length whatever the base.
    pub const fn fixed(length: f32) -> Scaled {
        Scaled {
            fraction: 0.0,
            min: length,
            max: length,
        }
    }

    /// The length for a base.
    pub fn of(&self, base: f32) -> f32 {
        (base * self.fraction).max(self.min).min(self.max)
    }
}

/// The underline and strikethrough rules the view draws for a shaper
/// that does not draw its own ([`crate::extension::shaper::Shaper::draws_decorations`]).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct DecorationStyle {
    /// Thickness of an underline or a strikethrough.
    pub thickness: f32,
    /// How far below the baseline an underline sits, as a fraction of the
    /// block's descent.
    pub underline_offset: f32,
    /// How far above the baseline a strikethrough crosses, as a fraction
    /// of the block's ascent.
    pub strikethrough_offset: f32,
    /// A further rise of the strikethrough, as a fraction of the row's
    /// half-leading (the space between the glyph box and the row's top),
    /// for a strikethrough that follows the line height as well as the
    /// face.
    pub strikethrough_leading: f32,
    /// How an underline, and a link's underline, is drawn
    /// (`text-decoration-style`). Solid by default.
    pub underline_style: LineStyle,
    /// How a strikethrough is drawn. Solid by default.
    pub strikethrough_style: LineStyle,
    /// Set an underline just below the descenders, at the bottom of the
    /// glyph box, rather than at [`Self::underline_offset`]
    /// (`text-underline-position: under`). Off by default.
    pub underline_below_descenders: bool,
    /// Break an underline where a letter's descender crosses it, with a
    /// small gap on each side (`text-decoration-skip-ink`). Off by
    /// default. It takes the `skip-ink` feature, which reads glyph
    /// outlines; without it, and under a shaper that cannot hand over its
    /// faces ([`crate::extension::shaper::Shaper::face`]), the line is
    /// drawn whole.
    pub skip_ink: bool,
}

/// How an underline or a strikethrough is drawn: CSS's
/// `text-decoration-style`. [`crate::view::look::Line`] has a
/// constructor for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum LineStyle {
    /// One solid line.
    #[default]
    Solid,
    /// Round dots, twice the line's thickness long, with gaps as long.
    Dotted,
    /// Dashes three times the line's thickness long, with gaps two
    /// thicknesses long.
    Dashed,
    /// Two lines, each as thick as the line, a thickness apart.
    Double,
    /// A wave: what a spelling or grammar checker draws.
    Wavy,
}

/// The underline under IME marked text (the composition), drawn inside
/// the bottom of each row the marked text covers.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CompositionStyle {
    /// Thickness of the underline.
    pub thickness: f32,
    /// How far above the bottom of the row the underline's top sits.
    pub rise: f32,
}

/// The default drawing of an inline atom with no registered renderer: a
/// box in the cell its placeholder occupies with the fallback text in it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChipStyle {
    /// The label's size as a fraction of the surrounding text's. The
    /// layout measures the chip at this size and the adapters paint the
    /// label at it, so both read this one field.
    pub text_scale: f32,
    /// Horizontal padding on each side of the label.
    pub padding_x: f32,
    /// How far the box is inset from the top and the bottom of the row,
    /// scaled by the row's height.
    pub padding_y: Scaled,
    /// Corner radius of the box.
    pub radius: f32,
}

/// The placeholder the view draws for an `image` block it cannot decode.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ImageStyle {
    /// The height of an image with no usable `height` attribute.
    pub default_height: f32,
    /// Corner radius of the box.
    pub radius: f32,
    /// Width of the box's border.
    pub border_width: f32,
    /// The `alt` text's size as a fraction of the block's.
    pub label_scale: f32,
}

/// The caret and how the view keeps it in sight.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct CaretStyle {
    /// Width of the caret bar, centered on the caret's position.
    pub width: f32,
    /// How long the caret stays on, and off, while blinking
    /// ([`crate::adapter::front_end::blink::Blink`]); zero for a caret that does not
    /// blink, which is what a platform's "don't blink the caret" setting
    /// asks for.
    pub blink_interval: Duration,
    /// Slack kept between what is revealed (the caret, a range, a cell)
    /// and the edge of the viewport when the view scrolls to it.
    pub reveal_margin: f32,
}

/// The gap cursor's line: the caret between two blocks where no text is.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GapCursorStyle {
    /// How long the line is.
    pub width: f32,
    /// How thick the line is.
    pub thickness: f32,
    /// How far above the boundary between the two blocks it sits.
    pub rise: f32,
}

/// A table's lines and column widths.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct TableStyle {
    /// The hairline between two cells, and around the table.
    pub border: f32,
    /// The narrowest a column may be made by a drag, and the least an
    /// unsized column is given.
    pub min_column_width: f32,
    /// The width a column with no stored width is counted as when the
    /// table's own width is being decided.
    pub default_column_width: f32,
    /// Width of the line a column-resize drag paints at the boundary it
    /// is moving.
    pub resize_handle_width: f32,
}

/// One variable-font axis setting ([`Typography::variations`]): the
/// axis's four-character OpenType tag (`*b"wght"`, `*b"opsz"`, a font's
/// own `*b"CONT"`) and its value in the axis's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontVariation {
    /// The axis's tag, four ASCII characters.
    pub tag: [u8; 4],
    /// The axis's value.
    pub value: f32,
}

impl FontVariation {
    /// The axis `tag` at `value`.
    pub const fn new(tag: [u8; 4], value: f32) -> FontVariation {
        FontVariation { tag, value }
    }

    /// The tag as text, as a text stack names axes (`"wght"`); `None`
    /// for a tag that is not ASCII.
    pub fn tag_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.tag)
            .ok()
            .filter(|tag| tag.is_ascii())
    }
}

/// Letter and word spacing, in ems of the text's size, as CSS's
/// `letter-spacing` and `word-spacing` set them: [`TextSpacing::letter`]
/// is added after every character, and [`TextSpacing::word`] after every
/// space (U+0020) on top of that. Negative values tighten. Zero for both
/// is the face's own spacing, the default. A NaN or infinite value counts
/// as zero.
///
/// The spacing is part of shaping, so rows wrap with it and the caret,
/// hit testing, selection and accessibility bounds follow it. Inline code
/// and code blocks are set without it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextSpacing {
    /// Added after every character, in ems.
    pub letter: f32,
    /// Added after every space, in ems, on top of
    /// [`TextSpacing::letter`].
    pub word: f32,
}

impl TextSpacing {
    pub(crate) fn letter_at(&self, font_size: f32) -> f32 {
        finite_or_zero(self.letter) * font_size
    }

    pub(crate) fn word_at(&self, font_size: f32) -> f32 {
        finite_or_zero(self.word) * font_size
    }
}

fn finite_or_zero(em: f32) -> f32 {
    if em.is_finite() { em } else { 0.0 }
}

/// The case text is drawn in, as CSS's `text-transform` sets it. Only the
/// drawing changes: the document keeps the letters as they were typed, so
/// copy, find, spelling, the accessibility tree and the stores see them,
/// and the caret, hit testing and selection stay on them. A letter whose
/// other case is longer (German `ß` drawn as `SS`) is one character with a
/// wider cell: no caret lands inside what it is drawn as.
///
/// The mapping is Unicode's full one, with Turkish and Azerbaijani dotted
/// and dotless `i` and Lithuanian's dot above when the block's language
/// ([`Typography::language`], the block's [`crate::model::builtin::LANG`])
/// is one of those. Inline code and code blocks keep the case typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextCase {
    /// As typed. The default.
    #[default]
    None,
    /// Every letter in its uppercase form (CSS's `uppercase`).
    Upper,
    /// Every letter in its lowercase form (CSS's `lowercase`), with a Greek
    /// capital sigma drawn final at the end of a word.
    Lower,
    /// The first letter of each word, when it is lowercase, in its titlecase
    /// form, and the rest as typed (CSS's `capitalize`). Words are Unicode's
    /// (UAX #29), so `don't` is one word and `well-known` two.
    Capitalize,
}

/// Which punctuation a block's rows hang outside their edges, as CSS's
/// `hanging-punctuation` sets it. A hung character is drawn past the edge
/// and does not count toward the row's width: rows wrap, align and justify
/// as if it were not there, so the text's edge looks straight. The caret,
/// hit testing and selection follow it where it is drawn. A right-to-left
/// paragraph hangs its start on the right and its end on the left.
///
/// Everything is off by default, so nothing hangs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct HangingPunctuation {
    /// An opening bracket or quote that starts the block hangs outside the
    /// start edge of its first row (CSS's `first`), from wherever that row
    /// starts: past a first-line indent, or at the edge when the block
    /// hangs its other rows. The opening characters are Unicode's open,
    /// initial and final punctuation (`Ps`, `Pi`, `Pf`) and the straight
    /// quotes `'` and `"`.
    pub first: bool,
    /// A closing bracket or quote that ends the block's text hangs outside
    /// the end edge of its last row (CSS's `last`). The closing characters
    /// are Unicode's close, initial and final punctuation (`Pe`, `Pi`,
    /// `Pf`) and the straight quotes.
    pub last: bool,
    /// Whether a stop or comma at the end of a row hangs (CSS's
    /// `allow-end` and `force-end`).
    pub end: HangEnd,
}

/// When a stop or comma at the end of a row hangs outside its end edge
/// ([`HangingPunctuation::end`]): `.`, `,`, and their Arabic, CJK,
/// fullwidth, halfwidth and small forms, as CSS lists them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HangEnd {
    /// Never: a stop or comma counts toward its row's width. The default.
    #[default]
    Never,
    /// When it would not otherwise fit: the word it ends stays on the row
    /// rather than wrapping, and the stop hangs past the edge. A stop that
    /// fits stays inside the edge (CSS's `allow-end`).
    Allow,
    /// Always at the end of a row: it is left out of the row's width for
    /// wrapping and for alignment, so a justified or end-aligned row's
    /// letters meet the edge and the stop hangs past it (CSS's
    /// `force-end`).
    Force,
}

/// How far apart the tab stops of a block without stops of its own are,
/// as CSS's `tab-size` sets it: a number of spaces or a length
/// ([`Typography::tab_size`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabSize {
    /// So many spaces of the block's font, letter spacing included (CSS's
    /// `<number>`), so the stops follow the block's size: a code block's
    /// are its own spaces. The default, 8.
    Spaces(f32),
    /// A length in logical pixels, whatever the block's font (CSS's
    /// `<length>`), as a word processor's default stops are: Word's are
    /// half an inch, 48 pixels.
    Length(f32),
}

impl Default for TabSize {
    fn default() -> Self {
        TabSize::Spaces(8.0)
    }
}

/// How a block's rows are broken, as CSS's `text-wrap-style` sets it.
///
/// Every style breaks rows only where ordinary wrapping may, and keeps the
/// rows ordinary wrapping makes for a paragraph line: balance and pretty
/// choose among the same break opportunities. The rows are aligned and
/// justified against the full column, so a centered, balanced heading stays
/// centered. A line break (Shift-Enter) ends a line, and each line is
/// balanced or made pretty on its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextWrap {
    /// Each row takes as many words as fit, as CSS's `auto` does. The
    /// default.
    #[default]
    Auto,
    /// The rows are as even as they can be: the block is wrapped at the
    /// narrowest width that keeps the row count ordinary wrapping gives, as
    /// CSS's `balance` does. For headings, titles and other short blocks: a
    /// block of more rows than [`Typography::balance_row_limit`] is wrapped
    /// as [`TextWrap::Auto`].
    Balance,
    /// A paragraph line does not end on a short row, as CSS's `pretty`
    /// does: when its last row is shorter than [`Typography::pretty_last_row`]
    /// of the column, words move down from the rows before it until it is
    /// not. Only the last four rows of the line change, no row is added, and
    /// no row is left emptier than a word and the spaces around it, the most
    /// ordinary wrapping leaves empty. When no move reaches the length, the
    /// last row takes as many words as those rules allow; when none can move,
    /// the rows stay as ordinary wrapping made them.
    Pretty,
}

/// Which ends of the page's text drop the space a row keeps above its
/// capitals and below its baseline, as CSS's `text-box: trim-both cap
/// alphabetic` does on a box, so the text sits optically centered in its
/// padding: the cap height of the first row at the top of the content, the
/// baseline of the last row at its bottom.
///
/// It trims the first block's first row and the last block's last row of
/// the document, and only a block of text: not a code block's panel, a
/// block in a table cell or a block an application draws. Each row keeps
/// its line height; the block is that much shorter and the rows after the
/// trimmed top move up with it. The cap height is the shaper's
/// ([`crate::view::shaper::LineMetrics::cap_height`]); a shaper that cannot
/// give one trims to the top of the glyph box (CSS's `text` edge).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextBoxTrim {
    /// Nothing is trimmed. The default.
    #[default]
    None,
    /// The top, to the first row's cap height.
    Start,
    /// The bottom, to the last row's baseline.
    End,
    /// Both.
    Both,
}

impl TextBoxTrim {
    pub(crate) fn start(self) -> bool {
        matches!(self, TextBoxTrim::Start | TextBoxTrim::Both)
    }

    pub(crate) fn end(self) -> bool {
        matches!(self, TextBoxTrim::End | TextBoxTrim::Both)
    }
}

/// Whether and where a block's words are broken across rows with a hyphen,
/// as CSS's `hyphens` sets it.
///
/// A soft hyphen (U+00AD) in the text is a place a word may break. It draws
/// nothing and takes no width unless a row ends there, and then the row
/// ends with a hyphen ([`Hyphenation::character`]). The hyphen is drawn and
/// measured at the end of the row, not inserted into the text: copy, the
/// accessibility tree and find see the word whole, and the caret, hit
/// testing and selection stay on the word's own characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Hyphens {
    /// No word is broken with a hyphen, not even at a soft hyphen, which
    /// still draws nothing.
    None,
    /// A word breaks only at a soft hyphen, as CSS's `manual` does. The
    /// default.
    #[default]
    Manual,
    /// A word also breaks where the dictionary of its language allows
    /// ([`Typography::language`], the block's
    /// [`crate::model::builtin::LANG`]), as CSS's `auto` does. A word with a
    /// soft hyphen breaks only at its soft hyphens. Dictionaries come with
    /// the `hyphenation` feature; without it, or for a language it has no
    /// dictionary for, this is [`Hyphens::Manual`].
    Auto,
}

/// How a block's words are hyphenated: the mode, the hyphen drawn at the
/// end of a broken row, and the limits a dictionary break keeps to, as
/// CSS's `hyphens`, `hyphenate-character` and `hyphenate-limit-chars` set
/// them.
///
/// A word is broken only where ordinary wrapping would otherwise move it
/// whole to the next row, or cut it because it is wider than the row: the
/// row takes as much of the word as fits with the hyphen after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hyphenation {
    /// Where words may break. Default [`Hyphens::Manual`].
    pub mode: Hyphens,
    /// What is drawn at the end of a broken row. Default `-` (U+002D).
    pub character: char,
    /// The fewest letters a word must have before the dictionary breaks it.
    /// Default 5.
    pub min_word: usize,
    /// The fewest letters a dictionary break leaves before the hyphen.
    /// Default 2.
    pub min_before: usize,
    /// The fewest letters a dictionary break leaves after the hyphen.
    /// Default 2.
    pub min_after: usize,
    /// The most rows in a row that may end with a hyphen, as CSS's
    /// `hyphenate-limit-lines` sets it; `None` for no limit. Once that many
    /// rows in a row have ended with one, the next row breaks without
    /// hyphenating, moving its last word whole to the row after it, or
    /// cutting it when it is wider than the row. Default 2.
    pub max_consecutive: Option<u8>,
}

impl Default for Hyphenation {
    fn default() -> Self {
        Hyphenation {
            mode: Hyphens::Manual,
            character: '-',
            min_word: 5,
            min_before: 2,
            min_after: 2,
            max_consecutive: Some(2),
        }
    }
}

/// The OpenType features text is set with, as CSS's
/// `font-variant-numeric`, `font-variant-ligatures` and
/// `font-feature-settings` set them: the style and spacing of figures,
/// which ligatures are drawn, and the face's stylistic sets and character
/// variants.
///
/// Every choice left at its default (`None`, or no set) is the face's own
/// default, so [`FontFeatures::default`] changes nothing. A feature the
/// face does not have is ignored: oldstyle figures in a face with none are
/// its ordinary figures.
///
/// Style, not document content: it lives on the [`Typography`] (per block
/// kind) and on a mark's or an annotation's look
/// ([`crate::view::look::Look::features`]), and nothing of it is stored in
/// the document, so paste and copy do not carry it. Code is set without
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FontFeatures {
    /// Lining or oldstyle figures (`lnum`, `onum`).
    pub numerals: Option<Numerals>,
    /// Proportional or tabular figures (`pnum`, `tnum`).
    pub figure_spacing: Option<FigureSpacing>,
    /// The face's standard ligatures, such as fi and fl, on or off (`liga`
    /// and `clig`).
    pub ligatures: Option<bool>,
    /// The face's discretionary ligatures, such as ct and st, on or off
    /// (`dlig`).
    pub discretionary_ligatures: Option<bool>,
    /// The face's contextual alternates, letters that change with their
    /// neighbors, on or off (`calt`).
    pub contextual_alternates: Option<bool>,
    /// The stylistic sets turned on (`ss01` to `ss20`).
    pub stylistic_sets: StylisticSets,
    /// The character variants turned on (`cv01` to `cv99`), each at its
    /// first alternate.
    pub character_variants: CharacterVariants,
}

/// The style of figures ([`FontFeatures::numerals`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Numerals {
    /// Figures the height of capitals, on the baseline (`lnum`).
    Lining,
    /// Figures that rise and fall like lowercase letters (`onum`).
    Oldstyle,
}

/// The widths of figures ([`FontFeatures::figure_spacing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FigureSpacing {
    /// Each figure as wide as its shape (`pnum`).
    Proportional,
    /// Every figure one width, so numbers stack in columns (`tnum`).
    Tabular,
}

/// A face's stylistic sets that are turned on, `ss01` to `ss20`
/// ([`FontFeatures::stylistic_sets`]). None by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StylisticSets(u32);

impl StylisticSets {
    /// These sets and set `n` (1 to 20); a number outside that changes
    /// nothing.
    #[must_use]
    pub fn with(self, n: u8) -> StylisticSets {
        StylisticSets(self.0 | bit_of(n, 20).map_or(0, |bit| 1 << bit))
    }

    /// Whether set `n` is on.
    pub fn contains(self, n: u8) -> bool {
        bit_of(n, 20).is_some_and(|bit| self.0 & (1 << bit) != 0)
    }
}

/// A face's character variants that are turned on, `cv01` to `cv99`
/// ([`FontFeatures::character_variants`]). None by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CharacterVariants([u32; 4]);

impl CharacterVariants {
    /// These variants and variant `n` (1 to 99); a number outside that
    /// changes nothing.
    #[must_use]
    pub fn with(mut self, n: u8) -> CharacterVariants {
        if let Some(bit) = bit_of(n, 99) {
            self.0[bit / 32] |= 1 << (bit % 32);
        }
        self
    }

    /// Whether variant `n` is on.
    pub fn contains(self, n: u8) -> bool {
        bit_of(n, 99).is_some_and(|bit| self.0[bit / 32] & (1 << (bit % 32)) != 0)
    }
}

fn bit_of(n: u8, most: u8) -> Option<usize> {
    (1..=most).contains(&n).then(|| usize::from(n - 1))
}

fn numbered(prefix: [u8; 2], n: u8) -> [u8; 4] {
    [prefix[0], prefix[1], b'0' + n / 10, b'0' + n % 10]
}

impl FontFeatures {
    /// The OpenType settings these choices make, as a text stack takes
    /// them: each feature's four-character tag and its value (1 on, 0
    /// off). Empty for the face's defaults.
    pub fn settings(self) -> impl Iterator<Item = ([u8; 4], u32)> {
        let numerals = self.numerals.map(|numerals| match numerals {
            Numerals::Lining => (*b"lnum", 1),
            Numerals::Oldstyle => (*b"onum", 1),
        });
        let spacing = self.figure_spacing.map(|spacing| match spacing {
            FigureSpacing::Proportional => (*b"pnum", 1),
            FigureSpacing::Tabular => (*b"tnum", 1),
        });
        let switch = |tag: [u8; 4], on: Option<bool>| on.map(|on| (tag, u32::from(on)));
        let ligatures = [*b"liga", *b"clig"].map(|tag| switch(tag, self.ligatures));
        let sets = (1..=20)
            .filter(move |n| self.stylistic_sets.contains(*n))
            .map(|n| (numbered(*b"ss", n), 1));
        let variants = (1..=99)
            .filter(move |n| self.character_variants.contains(*n))
            .map(|n| (numbered(*b"cv", n), 1));
        [numerals, spacing]
            .into_iter()
            .chain(ligatures)
            .chain([
                switch(*b"dlig", self.discretionary_ligatures),
                switch(*b"calt", self.contextual_alternates),
            ])
            .flatten()
            .chain(sets)
            .chain(variants)
    }

    pub(crate) fn over(self, below: FontFeatures) -> FontFeatures {
        FontFeatures {
            numerals: self.numerals.or(below.numerals),
            figure_spacing: self.figure_spacing.or(below.figure_spacing),
            ligatures: self.ligatures.or(below.ligatures),
            discretionary_ligatures: self
                .discretionary_ligatures
                .or(below.discretionary_ligatures),
            contextual_alternates: self.contextual_alternates.or(below.contextual_alternates),
            stylistic_sets: StylisticSets(self.stylistic_sets.0 | below.stylistic_sets.0),
            character_variants: CharacterVariants(std::array::from_fn(|k| {
                self.character_variants.0[k] | below.character_variants.0[k]
            })),
        }
    }
}

/// The typography: one text family, sizes per block kind, the spacing
/// between blocks, and every other length the view lays out or paints
/// with. Everything is in logical pixels.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Typography {
    /// The text family. Bold and italic are selected by weight and style
    /// within it, unless [`Typography::bold_family`] is set.
    pub family: String,
    /// A separate family for bold text, for fonts shipped as one family per
    /// instance (a `Foo Bold` family beside `Foo`). `None` selects
    /// `FontWeight::BOLD` within [`Typography::family`].
    pub bold_family: Option<String>,
    /// The weight the reading family is set in, on the CSS scale
    /// (`font-weight`: 400 regular, 700 bold), for text that is not bold.
    /// A front end that selects faces by weight takes it (GPUI's
    /// `Font::weight`, which a variable face with a `wght` axis meets
    /// exactly); one that cannot (egui) ignores it. Code is set in the
    /// mono family's own weights. Default 400.
    pub weight: f32,
    /// The weight bold text is set in within the reading family, when
    /// [`Typography::bold_family`] is `None`. Default 700.
    pub bold_weight: f32,
    /// Variable-font axis values for the reading family's faces (a
    /// contrast or optical-size axis, a `wght` that must not follow
    /// [`Typography::weight`]): `(tag, value)` in the axis's own units.
    /// Axes the face does not have are ignored. Empty by default.
    ///
    /// Carried as data so every front end sees the same typography and a
    /// change lays the page out again. A front end applies what its text
    /// stack can express: the GPUI front end hands them to the host's
    /// font builder (`proseframe::gpui::set_font_builder`), since GPUI
    /// itself has no axis settings to put them in; egui ignores them.
    pub variations: Vec<FontVariation>,
    /// The monospace family for inline code and code blocks. Handled like
    /// [`Typography::family`]: this is the default guess, and
    /// [`crate::view::fonts::typography_for`] replaces it with the first of
    /// [`crate::view::fonts::MONO_FAMILIES`] the platform actually has.
    pub mono_family: String,
    /// Code font size as a fraction of the surrounding size.
    pub code_size: f32,
    /// How far the quad behind an inline code run is grown horizontally
    /// past the run's glyphs. It is *padding around* the ink: the glyphs
    /// do not move, so per-character x positions are untouched.
    pub code_inset: f32,
    /// The most the quad behind an inline code run is grown above and
    /// below the glyph box of its row (never past the row itself). Zero
    /// or less grows it not at all.
    pub code_inset_y: f32,
    /// Corner radius of the quad behind an inline code run.
    pub code_radius: f32,
    /// Padding inside a code block's panel, on all four sides.
    pub code_block_padding: f32,
    /// Corner radius of a code block's panel.
    pub code_block_radius: f32,
    /// Body font size.
    pub body_size: f32,
    /// Body line height.
    pub body_line_height: f32,
    /// Heading sizes for levels 1 to 6. A heading whose level is out of
    /// that range is drawn at the nearest one.
    pub heading_sizes: [f32; 6],
    /// Heading line heights for levels 1 to 6.
    pub heading_line_heights: [f32; 6],
    /// Whether headings are set bold.
    pub heading_bold: bool,
    /// Whether headings are set italic, levels 1 to 6, as CSS's
    /// `font-style: italic` sets them: every run but inline code is drawn
    /// in the italic face, and an italic mark inside stays italic. Upright
    /// by default.
    pub heading_italic: [bool; 6],
    /// Letter and word spacing of body text: paragraphs, list items and
    /// whatever else is not a heading or code.
    pub body_spacing: TextSpacing,
    /// Letter and word spacing of headings, levels 1 to 6.
    pub heading_spacing: [TextSpacing; 6],
    /// The case body text is drawn in: paragraphs, list items and whatever
    /// else is not a heading or code. As typed by default.
    pub body_case: TextCase,
    /// The case headings are drawn in, levels 1 to 6. As typed by default.
    pub heading_case: [TextCase; 6],
    /// Which punctuation body text hangs outside its edges: paragraphs,
    /// list items and whatever else is not a heading or code. None by
    /// default.
    pub body_hanging_punctuation: HangingPunctuation,
    /// Which punctuation headings hang, levels 1 to 6. None by default.
    pub heading_hanging_punctuation: [HangingPunctuation; 6],
    /// The OpenType features of body text: paragraphs, list items and
    /// whatever else is not a heading or code. The face's own by default.
    pub body_features: FontFeatures,
    /// The OpenType features of headings, levels 1 to 6: lining figures
    /// beside oldstyle body text, say.
    pub heading_features: [FontFeatures; 6],
    /// How body text's rows are broken: paragraphs, list items and whatever
    /// else is not a heading or code. Default [`TextWrap::Auto`].
    pub body_wrap: TextWrap,
    /// How headings' rows are broken, levels 1 to 6. Default
    /// [`TextWrap::Auto`].
    pub heading_wrap: [TextWrap; 6],
    /// The most rows a block may have, wrapped as [`TextWrap::Auto`] would
    /// wrap it, and still be balanced ([`TextWrap::Balance`]); a longer
    /// block is wrapped as [`TextWrap::Auto`]. Counted per part of a block
    /// drawn as parts. Default 6, as Chrome limits it.
    pub balance_row_limit: usize,
    /// How short the last row of a paragraph line may be before
    /// [`TextWrap::Pretty`] moves words down to it, as a fraction of the
    /// row's room. Default 0.25. Zero, a negative value and NaN move nothing.
    pub pretty_last_row: f32,
    /// How body text is hyphenated: paragraphs, list items and whatever
    /// else is not a heading or code. Default [`Hyphenation::default`],
    /// soft hyphens only.
    pub body_hyphenation: Hyphenation,
    /// How headings are hyphenated, levels 1 to 6. Default
    /// [`Hyphenation::default`].
    pub heading_hyphenation: [Hyphenation; 6],
    /// The language of text whose block names none
    /// ([`crate::model::builtin::LANG`]), as a BCP 47 tag: what
    /// [`Hyphens::Auto`] finds a dictionary by. Default `en-US`.
    pub language: String,
    /// Space after every block.
    pub block_gap: f32,
    /// Space after a list item, scaled by [`Typography::block_gap`].
    pub list_item_gap: Scaled,
    /// Extra space before a heading.
    pub heading_gap_before: f32,
    /// Indentation per list depth (the marker sits inside it).
    pub list_indent: f32,
    /// How far the first line of a paragraph starts in from the
    /// paragraph's left edge, as CSS's `text-indent` does. The lines after
    /// it keep to the edge, and the first line wraps that much sooner.
    ///
    /// It goes to paragraphs set as body text, and to each part of a block
    /// split into parts ([`crate::extension::BlockParts`]), since each
    /// reads as a paragraph of its own. A paragraph in a quotation takes
    /// it, measured from the quotation's inset. A heading, a code block, a
    /// list item and anything inside one, and a paragraph in a table cell
    /// do not: a list item's first line is the marker's, and a cell is too
    /// narrow for prose. Only the first row of a paragraph is set in, not
    /// the row after a line break within it.
    ///
    /// An indent wider than half the paragraph's width is set at half
    /// its width, so the first line always keeps room for text. Zero, a
    /// negative length and NaN set nothing in. Default 0.
    ///
    /// A paragraph that opens the document, or follows a heading, starts
    /// flush, as books set the first paragraph of a chapter or section,
    /// unless [`Typography::indent_openings`] is set. Atom blocks between
    /// (an image, a label) do not count: the paragraph after them still
    /// opens.
    pub first_line_indent: f32,
    /// Whether a paragraph that opens the document, or follows a heading,
    /// takes [`Typography::first_line_indent`] as every other paragraph
    /// does, as CSS's `text-indent` on each paragraph would. Default
    /// false: it starts flush. A block drawn as parts that opens sets none
    /// of its parts in.
    pub indent_openings: bool,
    /// How superscript is set when the face has no superior glyphs for it
    /// ([`crate::extension::shaper::RunPosition`]): by default at 70% of the size around it, its
    /// baseline raised by a third of that size, as browsers raise it.
    pub superscript: Script,
    /// How subscript is set when the face has no inferior glyphs for it:
    /// by default at 70% of the size around it, its baseline lowered by a
    /// fifth of that size, as browsers lower it.
    pub subscript: Script,
    /// The size of a lowercase letter drawn as a small capital when the
    /// face has no small capitals of its own, as a fraction of the text's
    /// size. Default 0.7, as browsers draw them.
    pub small_caps: f32,
    /// How much wider than its natural width a space in a justified row
    /// may grow, as a multiple of the row's font size. A row that would
    /// need its spaces wider than that is left at its start instead of
    /// spread, as a row with no space is, so a narrow column gets a ragged
    /// row rather than a gaping one. Default 0.5. Zero, a negative value
    /// and NaN spread nothing. A block set to
    /// [`crate::model::Alignment::JustifyAll`] asked for every row spread
    /// and is spread whatever this says.
    pub justify_stretch_limit: f32,
    /// How far apart the tab stops of a block without stops of its own
    /// ([`crate::model::TabStops`]) are, in spaces of the block's font or
    /// as a length, as CSS's `tab-size` sets them. A tab advances the text
    /// after it to the next multiple of that from the block's start edge,
    /// the edge its rows keep to without a first-line or hanging indent;
    /// one that would pass the end of its row stops there. A block with
    /// stops of its own takes these past its last stop. Default 8 spaces,
    /// as CSS's. Zero, a negative value and NaN make a tab as wide as
    /// nothing.
    pub tab_size: TabSize,
    /// Gap between a list marker's right edge and the item text, scaled by
    /// the block's text inset.
    pub marker_gap: Scaled,
    /// What a numbered list item's marker shows at depths 0, 1 and 2,
    /// repeating from there (depth 3 is depth 0's), unless the item names
    /// its own ([`crate::model::builtin::MARKER`]). Default decimal,
    /// lower-alpha, lower-roman: `1.`, `a.`, `i.`. A bullet shape here
    /// draws that bullet.
    pub number_markers: [ListMarker; 3],
    /// What a bulleted list item's marker shows at depths 0, 1 and 2,
    /// repeating from there, unless the item names its own. Default disc,
    /// circle, square: `•`, `◦`, `▪`. A number style here counts the item
    /// among the bulleted items around it, as CSS counts every list item.
    pub bullet_markers: [ListMarker; 3],
    /// Blockquote text inset (the bar sits at the left of it): the left
    /// inset of the built-in quotation's node view
    /// ([`crate::extension::node::QuoteView`]).
    pub quote_inset: f32,
    /// Width of the blockquote bar, scaled by the block's text inset.
    pub quote_bar_width: Scaled,
    /// Horizontal padding inside a table cell, on each side of its
    /// content, between the cell's border and the block's own box.
    pub cell_padding_x: f32,
    /// Vertical padding inside a table cell, above the first block and
    /// below the last.
    pub cell_padding_y: f32,
    /// The reading measure: the content column never exceeds this.
    pub max_width: f32,
    /// Padding around the content column (all sides).
    pub padding: f32,
    /// Whether the top of the first row and the bottom of the last are
    /// trimmed to the cap height and the baseline. Default
    /// [`TextBoxTrim::None`].
    pub text_box_trim: TextBoxTrim,
    /// Thickness of a horizontal rule block.
    pub rule_thickness: f32,
    /// The underline and strikethrough the view draws itself.
    pub decoration: DecorationStyle,
    /// The underline under IME marked text.
    pub composition: CompositionStyle,
    /// The default drawing of an inline atom.
    pub chip: ChipStyle,
    /// The image placeholder.
    pub image: ImageStyle,
    /// The caret.
    pub caret: CaretStyle,
    /// The gap cursor's line.
    pub gap_cursor: GapCursorStyle,
    /// A table's lines and column widths.
    pub table: TableStyle,
    /// How fast the page scrolls by itself during a drag
    /// ([`crate::view::autoscroll`]), as a multiple of the usual speed: 1
    /// by default, 2 twice as fast, 0 not at all.
    pub autoscroll_speed: f32,
}

impl Typography {
    /// The default typography with another text family.
    pub fn with_family(family: impl Into<String>, bold_family: Option<String>) -> Typography {
        Typography {
            family: family.into(),
            bold_family,
            ..Typography::default()
        }
    }

    /// The style of one block: its own type's, plus whatever the
    /// containers it is inside add.
    ///
    /// List and code-like styling comes from the schema's own properties,
    /// so a user-defined type gets it too: `list` gives the marker and the
    /// indent per level, `code_like` gives the panel and the monospace
    /// face. The built-in `heading` is matched by name and reads its
    /// `level` attribute for the size. A type the schema does not know,
    /// or knows without any of those properties, is set as body text.
    ///
    /// A container adds nothing here: the room a container keeps (a
    /// quotation's inset and bar) is its node view's
    /// ([`crate::extension::node`]), which the layout adds
    /// ([`crate::extension::layout::DocumentLayout::block_style`]).
    ///
    /// A block in a table cell is set in its cell: only the list items
    /// inside the table count. The ones around the table indent the table
    /// instead ([`Typography::table_indent`]).
    pub fn block_style(&self, schema: &Schema, block: &Block) -> BlockStyle {
        let body = BlockStyle {
            font_size: self.body_size,
            line_height: self.body_line_height,
            bold: false,
            italic: false,
            indent: 0.0,
            first_line_indent: 0.0,
            hanging_indent: 0.0,
            inset_right: 0.0,
            gap_before: 0.0,
            gap_after: self.block_gap,
            marker: None,
            quote: false,
            mono: false,
            panel: false,
            spacing: self.body_spacing,
            case: self.body_case,
            hanging_punctuation: self.body_hanging_punctuation,
            features: self.body_features,
            wrap: self.body_wrap,
            hyphenation: self.body_hyphenation,
        };
        let spec = schema.block(&block.type_name);
        let parents = parents_in_cell(block);
        let mut style = match spec.and_then(|spec| spec.list) {
            Some(list) => {
                let depth = list_items(schema, parents);
                BlockStyle {
                    indent: self.list_indent * (depth as f32 + 1.0),
                    marker: Some(self.list_marker(list, depth, block)),
                    gap_after: self.list_item_gap.of(self.block_gap),
                    ..body
                }
            }
            None if spec.is_some_and(|spec| spec.code_like) => BlockStyle {
                font_size: self.body_size * self.code_size,
                indent: self.code_block_padding,
                inset_right: self.code_block_padding,
                gap_before: self.code_block_padding,
                gap_after: self.code_block_padding + self.block_gap,
                mono: true,
                panel: true,
                spacing: TextSpacing::default(),
                case: TextCase::None,
                hanging_punctuation: HangingPunctuation::default(),
                features: FontFeatures::default(),
                wrap: TextWrap::Auto,
                hyphenation: Hyphenation {
                    mode: Hyphens::None,
                    ..self.body_hyphenation
                },
                ..body
            },
            None if block.type_name == builtin::HEADING => {
                let level = block
                    .int_attr("level")
                    .unwrap_or(1)
                    .clamp(1, 6)
                    .unsigned_abs() as usize;
                BlockStyle {
                    font_size: self.heading_sizes[level - 1],
                    line_height: self.heading_line_heights[level - 1],
                    bold: self.heading_bold,
                    italic: self.heading_italic[level - 1],
                    gap_before: self.heading_gap_before,
                    spacing: self.heading_spacing[level - 1],
                    case: self.heading_case[level - 1],
                    hanging_punctuation: self.heading_hanging_punctuation[level - 1],
                    features: self.heading_features[level - 1],
                    wrap: self.heading_wrap[level - 1],
                    hyphenation: self.heading_hyphenation[level - 1],
                    ..body
                }
            }
            None => BlockStyle {
                first_line_indent: self.first_line_indent,
                ..body
            },
        };
        if spec.is_none_or(|spec| spec.list.is_none()) {
            let items = list_items(schema, parents);
            style.indent += self.list_indent * items as f32;
            if items > 0 || parents.len() < block.parents.len() {
                style.first_line_indent = 0.0;
            }
        }
        style
    }

    /// How far the list items around the table a block's cell is in set
    /// the table in from the content's left edge, each as it would a
    /// paragraph in the same place (an item's text edge). Zero for a block
    /// in no table. The containers around it set it in by their node
    /// views' insets, which the layout adds.
    pub fn table_indent(&self, schema: &Schema, block: &Block) -> f32 {
        let Some(table) = block.parents.iter().rposition(|p| p == builtin::TABLE) else {
            return 0.0;
        };
        let around = &block.parents[..table];
        self.list_indent * list_items(schema, around) as f32
    }
}

fn parents_in_cell(block: &Block) -> &[String] {
    match block.parents.iter().rposition(|p| p == builtin::TABLE) {
        Some(table) => &block.parents[table + 1..],
        None => &block.parents,
    }
}

impl Typography {
    pub(crate) fn list_marker(&self, list: ListStyle, depth: usize, block: &Block) -> ListMarker {
        ListMarker::of(block).unwrap_or_else(|| {
            let markers = match list {
                ListStyle::Bullet => &self.bullet_markers,
                ListStyle::Number => &self.number_markers,
            };
            markers[depth % markers.len()]
        })
    }

    pub(crate) fn shows_count(&self, schema: &Schema, block: &Block) -> bool {
        schema
            .block(&block.type_name)
            .and_then(|spec| spec.list)
            .is_some_and(|list| {
                let depth = list_items(schema, parents_in_cell(block));
                self.list_marker(list, depth, block).counts()
            })
    }
}

fn list_items(schema: &Schema, parents: &[String]) -> usize {
    parents
        .iter()
        .filter(|name| {
            schema
                .parent_spec(name)
                .is_some_and(|spec| spec.list.is_some())
        })
        .count()
}

impl Default for Typography {
    /// A deliberately plain fallback, not a look: ordinary sizes (16 px
    /// on a 24 px line, headings at the browser's 2, 1.5, 1.17, 1, 0.83
    /// and 0.67 em, bold), square corners, no measure (the column fills the view), and
    /// the browser's own list indent. A host supplies its own.
    ///
    /// The families are Noto Serif and Noto Sans Mono, the faces in the
    /// repository's `fixtures/fonts` that the PNG renderer and the tests
    /// set text in. A front end that takes its families from where it is
    /// placed (the GPUI view made with `EditorView::new`) replaces both
    /// and keeps the rest.
    fn default() -> Self {
        Typography {
            family: READING_FAMILY.to_owned(),
            bold_family: None,
            weight: 400.0,
            bold_weight: 700.0,
            variations: Vec::new(),
            mono_family: MONO_FAMILY.to_owned(),
            code_size: 1.0,
            code_inset: 0.0,
            code_inset_y: 0.0,
            code_radius: 0.0,
            code_block_padding: 8.0,
            code_block_radius: 0.0,
            body_size: 16.0,
            body_line_height: 24.0,
            heading_sizes: [32.0, 24.0, 18.72, 16.0, 13.28, 10.72],
            heading_line_heights: [40.0, 30.0, 24.0, 24.0, 20.0, 16.0],
            heading_bold: true,
            heading_italic: [false; 6],
            body_spacing: TextSpacing::default(),
            heading_spacing: [TextSpacing::default(); 6],
            body_case: TextCase::None,
            heading_case: [TextCase::None; 6],
            body_hanging_punctuation: HangingPunctuation::default(),
            heading_hanging_punctuation: [HangingPunctuation::default(); 6],
            body_features: FontFeatures::default(),
            heading_features: [FontFeatures::default(); 6],
            body_wrap: TextWrap::Auto,
            heading_wrap: [TextWrap::Auto; 6],
            balance_row_limit: 6,
            pretty_last_row: 0.25,
            body_hyphenation: Hyphenation::default(),
            heading_hyphenation: [Hyphenation::default(); 6],
            language: "en-US".to_owned(),
            block_gap: 16.0,
            list_item_gap: Scaled {
                fraction: 0.5,
                min: 0.0,
                max: f32::INFINITY,
            },
            heading_gap_before: 0.0,
            list_indent: 40.0,
            first_line_indent: 0.0,
            indent_openings: false,
            superscript: Script {
                scale: 0.7,
                shift: 1.0 / 3.0,
            },
            subscript: Script {
                scale: 0.7,
                shift: -0.2,
            },
            small_caps: 0.7,
            justify_stretch_limit: 0.5,
            tab_size: TabSize::Spaces(8.0),
            marker_gap: Scaled::fixed(8.0),
            number_markers: ListMarker::NUMBER_CYCLE,
            bullet_markers: ListMarker::BULLETS,
            quote_inset: 16.0,
            quote_bar_width: Scaled::fixed(2.0),
            cell_padding_x: 5.0,
            cell_padding_y: 3.0,
            max_width: f32::INFINITY,
            padding: 16.0,
            text_box_trim: TextBoxTrim::None,
            rule_thickness: 1.0,
            decoration: DecorationStyle::default(),
            composition: CompositionStyle::default(),
            chip: ChipStyle::default(),
            image: ImageStyle::default(),
            caret: CaretStyle::default(),
            gap_cursor: GapCursorStyle::default(),
            table: TableStyle::default(),
            autoscroll_speed: 1.0,
        }
    }
}

impl Default for DecorationStyle {
    fn default() -> Self {
        DecorationStyle {
            thickness: 1.0,
            underline_offset: 0.35,
            strikethrough_offset: 0.3,
            strikethrough_leading: 0.0,
            underline_style: LineStyle::Solid,
            strikethrough_style: LineStyle::Solid,
            underline_below_descenders: false,
            skip_ink: false,
        }
    }
}

impl Default for CompositionStyle {
    fn default() -> Self {
        CompositionStyle {
            thickness: 1.0,
            rise: 2.0,
        }
    }
}

impl Default for ChipStyle {
    fn default() -> Self {
        ChipStyle {
            text_scale: 1.0,
            padding_x: 4.0,
            padding_y: Scaled::fixed(2.0),
            radius: 0.0,
        }
    }
}

impl Default for ImageStyle {
    fn default() -> Self {
        ImageStyle {
            default_height: 150.0,
            radius: 0.0,
            border_width: 1.0,
            label_scale: 1.0,
        }
    }
}

impl Default for CaretStyle {
    fn default() -> Self {
        CaretStyle {
            width: 1.0,
            blink_interval: Duration::from_millis(530),
            reveal_margin: 24.0,
        }
    }
}

impl Default for GapCursorStyle {
    fn default() -> Self {
        GapCursorStyle {
            width: 20.0,
            thickness: 1.0,
            rise: 2.0,
        }
    }
}

impl Default for TableStyle {
    fn default() -> Self {
        TableStyle {
            border: 1.0,
            min_column_width: 25.0,
            default_column_width: 100.0,
            resize_handle_width: 2.0,
        }
    }
}

/// The resolved style of one block.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct BlockStyle {
    /// Font size.
    pub font_size: f32,
    /// Line height; every row of the block is this tall.
    pub line_height: f32,
    /// Whether the whole block is bold (headings).
    pub bold: bool,
    /// Whether the whole block but its inline code is italic
    /// ([`Typography::heading_italic`]).
    pub italic: bool,
    /// Left inset of the text within the block.
    pub indent: f32,
    /// How much further in than [`BlockStyle::indent`] the first row of
    /// the paragraph, and of each of its parts, starts
    /// ([`Typography::first_line_indent`]). The layout sets it in by at
    /// most half the text's width.
    pub first_line_indent: f32,
    /// How much further in than [`BlockStyle::indent`] every row after the
    /// first of the paragraph, and of each of its parts, starts: the hang
    /// the node views around the block and its own ask for
    /// ([`crate::extension::node::Insets::hanging`]). When it is set, the
    /// block takes no first-line indent. The layout hangs the rows by at
    /// most half the text's width.
    pub hanging_indent: f32,
    /// Right inset of the text within the block (a code block's padding).
    pub inset_right: f32,
    /// Space above the first row.
    pub gap_before: f32,
    /// Space below the last row.
    pub gap_after: f32,
    /// What the marker in the indent shows, on a list item: the item's own
    /// ([`crate::model::builtin::MARKER`]), else the page's for its depth
    /// ([`Typography::number_markers`], [`Typography::bullet_markers`]).
    pub marker: Option<ListMarker>,
    /// Whether a quote bar is drawn in the indent: the block is inside a
    /// container drawn by [`crate::extension::node::QuoteView`].
    pub quote: bool,
    /// Whether the whole block is set in the monospace family.
    pub mono: bool,
    /// Whether a background panel is filled behind the block's whole box.
    pub panel: bool,
    /// Letter and word spacing, in ems of [`BlockStyle::font_size`]
    /// ([`Typography::body_spacing`], [`Typography::heading_spacing`]);
    /// none in a code block.
    pub spacing: TextSpacing,
    /// The case it is drawn in ([`Typography::body_case`],
    /// [`Typography::heading_case`]); as typed in a code block.
    pub case: TextCase,
    /// Which punctuation it hangs outside its edges
    /// ([`Typography::body_hanging_punctuation`],
    /// [`Typography::heading_hanging_punctuation`]); none in a code block.
    pub hanging_punctuation: HangingPunctuation,
    /// The OpenType features its text is set with
    /// ([`Typography::body_features`], [`Typography::heading_features`]);
    /// the face's own in a code block.
    pub features: FontFeatures,
    /// How its rows are broken ([`Typography::body_wrap`],
    /// [`Typography::heading_wrap`]); [`TextWrap::Auto`] in a code block.
    pub wrap: TextWrap,
    /// How its words are hyphenated ([`Typography::body_hyphenation`],
    /// [`Typography::heading_hyphenation`]); [`Hyphens::None`] in a code
    /// block.
    pub hyphenation: Hyphenation,
}
