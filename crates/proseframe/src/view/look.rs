//! How a mark or an annotation kind looks: what a feature says for each
//! one it declares ([`crate::document::Feature::mark`],
//! [`crate::document::Feature::annotation`]), so nothing is declared that
//! draws as nothing by mistake.
//!
//! A look the view draws is built from parts: an ink for the glyphs, bold,
//! italic and letter spacing, a wash behind the text, an underline and a
//! strikethrough. Each colored part has an [`Ink`]. The layout reads the glyph parts where it
//! reads the built-in marks, into the [`crate::extension::shaper::StyledRun`]
//! fields every front end already draws, and measures the rows of a marked
//! run once, with its block's layout. The washes and lines are drawn by
//! the shared view through [`crate::extension::Painter`], so GPUI,
//! egui and an outside front end draw them with no work of their own.
//!
//! ```
//! use proseframe::view::look::{Ink, Line, Look, Wash};
//! use proseframe::view::Color;
//!
//! let teal = Ink::pair(Color::rgb(0x00796b), Color::rgb(0x80cbc4));
//! let look = Look::drawn()
//!     .ink(teal.clone())
//!     .with_wash(Wash::new(teal.clone().opacity(0.16)).radius(2.0).outset(1.0, -1.0))
//!     .with_underline(Line::dotted(teal).thickness(1.5).offset(2.5).dots(2.0, 2.0));
//! assert!(look.draws());
//! ```

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use crate::model::{Document, InstanceId, Mark, Payload};
use crate::view::layout::{RangeRow, Rect};
use crate::view::rules::{Pattern, Wave, spans_between};
use crate::view::shaper::StyledRun;
use crate::view::theme::{Color, Theme};
use crate::view::typography::{FontFeatures, TextCase, Typography};

/// What an [`Ink`] or a [`Look::when`] is asked about: the theme in force,
/// the document, and the mark or the annotation being drawn.
#[derive(Clone, Copy)]
pub struct Inked<'a> {
    theme: &'a Theme,
    document: &'a Document,
    mark: Option<&'a Mark>,
    annotation: Option<(&'a InstanceId, &'a Payload)>,
}

impl fmt::Debug for Inked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inked")
            .field("dark", &self.theme.dark)
            .field("mark", &self.mark)
            .field("annotation", &self.annotation.map(|(id, _)| id))
            .finish_non_exhaustive()
    }
}

impl<'a> Inked<'a> {
    pub(crate) fn of_mark(theme: &'a Theme, document: &'a Document, mark: &'a Mark) -> Inked<'a> {
        Inked {
            theme,
            document,
            mark: Some(mark),
            annotation: None,
        }
    }

    pub(crate) fn of_annotation(
        theme: &'a Theme,
        document: &'a Document,
        id: &'a InstanceId,
        payload: &'a Payload,
    ) -> Inked<'a> {
        Inked {
            theme,
            document,
            mark: None,
            annotation: Some((id, payload)),
        }
    }

    /// The theme in force: `Theme::dark` says which appearance.
    pub fn theme(&self) -> &'a Theme {
        self.theme
    }

    /// The document as it stands.
    pub fn document(&self) -> &'a Document {
        self.document
    }

    /// The mark being drawn, with its attribute: a suggestion's id.
    pub fn mark(&self) -> Option<&'a Mark> {
        self.mark
    }

    /// The annotation being drawn.
    pub fn annotation(&self) -> Option<&'a InstanceId> {
        self.annotation.map(|(id, _)| id)
    }

    /// The payload of the annotation being drawn: a comment's author.
    pub fn payload(&self) -> Option<&'a Payload> {
        self.annotation.map(|(_, payload)| payload)
    }
}

type InkOf = dyn Fn(&Inked<'_>) -> Color;

#[derive(Clone)]
enum Source {
    Color(Color),
    Pair(Color, Color),
    Theme(fn(&Theme) -> Color),
    Of(Rc<InkOf>),
}

/// A color a part of a [`Look`] is drawn in, chosen when the text is laid
/// out: one color, a pair for light and dark, a color of the theme, or a
/// function of the mark or annotation and the document (a suggestion's
/// author). [`Ink::opacity`] scales any of them.
#[derive(Clone)]
pub struct Ink {
    source: Source,
    opacity: f32,
}

impl fmt::Debug for Ink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let source = match &self.source {
            Source::Color(c) => format!("{c:?}"),
            Source::Pair(light, dark) => format!("{light:?} / {dark:?}"),
            Source::Theme(_) => "theme".to_owned(),
            Source::Of(_) => "of".to_owned(),
        };
        f.debug_struct("Ink")
            .field("source", &source)
            .field("opacity", &self.opacity)
            .finish()
    }
}

impl Ink {
    fn new(source: Source) -> Ink {
        Ink {
            source,
            opacity: 1.0,
        }
    }

    /// `color`, in light and dark alike.
    pub fn color(color: Color) -> Ink {
        Ink::new(Source::Color(color))
    }

    /// `light` in the light theme, `dark` in the dark one.
    pub fn pair(light: Color, dark: Color) -> Ink {
        Ink::new(Source::Pair(light, dark))
    }

    /// A color of the theme in force: `Ink::theme(|t| t.link)`.
    pub fn theme(slot: fn(&Theme) -> Color) -> Ink {
        Ink::new(Source::Theme(slot))
    }

    /// What `ink` answers for the mark or annotation drawn, the document
    /// and the theme: an ink per author.
    pub fn of(ink: impl Fn(&Inked<'_>) -> Color + 'static) -> Ink {
        Ink::new(Source::Of(Rc::new(ink)))
    }

    /// This ink at `opacity` (0 to 1) of its own alpha.
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Ink {
        self.opacity *= opacity.clamp(0.0, 1.0);
        self
    }

    /// The color it gives `inked`.
    pub fn resolve(&self, inked: &Inked<'_>) -> Color {
        let color = match &self.source {
            Source::Color(color) => *color,
            Source::Pair(light, dark) => {
                if inked.theme.dark {
                    *dark
                } else {
                    *light
                }
            }
            Source::Theme(slot) => slot(inked.theme),
            Source::Of(ink) => ink(inked),
        };
        Color {
            a: color.a * self.opacity,
            ..color
        }
    }
}

/// An underline or a strikethrough: its ink, its style (solid, dotted,
/// dashed, double or wavy), its thickness and where it sits.
#[derive(Clone, Debug)]
pub struct Line {
    ink: Ink,
    pattern: Pattern,
    thickness: Option<f32>,
    offset: Option<(f32, f32)>,
    below_descenders: bool,
    skip_ink: bool,
}

pub(crate) type Gaps<'a> = dyn Fn(&RangeRow, (f32, f32), (f32, f32), f32) -> Vec<(f32, f32)> + 'a;

impl Line {
    /// A solid line in `ink`.
    pub fn solid(ink: Ink) -> Line {
        Line {
            ink,
            pattern: Pattern::Solid,
            thickness: None,
            offset: None,
            below_descenders: false,
            skip_ink: false,
        }
    }

    /// A dotted line in `ink`: dots twice the line's thickness long, with
    /// gaps as long, unless [`Line::dots`] says otherwise.
    pub fn dotted(ink: Ink) -> Line {
        Line {
            pattern: Pattern::Dotted {
                dot: None,
                gap: None,
            },
            ..Line::solid(ink)
        }
    }

    /// A dashed line in `ink`: dashes three times the line's thickness
    /// long, with gaps two thicknesses long.
    pub fn dashed(ink: Ink) -> Line {
        Line {
            pattern: Pattern::Dashed,
            ..Line::solid(ink)
        }
    }

    /// Two lines in `ink`, each the line's thickness, a thickness apart,
    /// centered where a single line would sit.
    pub fn double(ink: Ink) -> Line {
        Line {
            pattern: Pattern::Double,
            ..Line::solid(ink)
        }
    }

    /// A wavy line in `ink`, centered where a straight one would sit: the
    /// squiggle of a spelling or grammar checker.
    pub fn wavy(ink: Ink) -> Line {
        Line {
            pattern: Pattern::Wavy,
            ..Line::solid(ink)
        }
    }

    /// Dots `dot` pixels long with `gap` pixels between them. Makes a
    /// solid line dotted.
    #[must_use]
    pub fn dots(mut self, dot: f32, gap: f32) -> Line {
        self.pattern = Pattern::Dotted {
            dot: Some(dot.max(0.25)),
            gap: Some(gap.max(0.0)),
        };
        self
    }

    /// `thickness` pixels thick. The default is the typography's
    /// [`crate::view::typography::DecorationStyle::thickness`].
    #[must_use]
    pub fn thickness(mut self, thickness: f32) -> Line {
        self.thickness = Some(thickness.max(0.0));
        self
    }

    /// The line's middle `pixels` below the baseline (negative: above).
    /// Without an offset an underline and a strikethrough sit where the
    /// built-in ones do ([`crate::view::typography::DecorationStyle`]).
    /// Below the descenders ([`Line::below_descenders`]), the offset
    /// moves the line from there instead.
    #[must_use]
    pub fn offset(mut self, pixels: f32) -> Line {
        let em = self.offset.map_or(0.0, |(_, em)| em);
        self.offset = Some((pixels, em));
        self
    }

    /// The line's middle `em` times the font size below the baseline, on
    /// top of [`Line::offset`]: a strikethrough at `-0.3` crosses at three
    /// tenths of the size above it, at every size.
    #[must_use]
    pub fn offset_em(mut self, em: f32) -> Line {
        let pixels = self.offset.map_or(0.0, |(px, _)| px);
        self.offset = Some((pixels, em));
        self
    }

    /// An underline just below the descenders, its top at the bottom of
    /// the glyph box (`text-underline-position: under`). A strikethrough
    /// ignores it.
    #[must_use]
    pub fn below_descenders(mut self) -> Line {
        self.below_descenders = true;
        self
    }

    /// An underline that breaks where a letter's descender crosses it,
    /// with a small gap on each side (`text-decoration-skip-ink`). A
    /// strikethrough ignores it. It takes the `skip-ink` feature, which
    /// reads glyph outlines; without it, and under a shaper that cannot
    /// hand over its faces ([`crate::extension::shaper::Shaper::face`]),
    /// the line is drawn whole.
    #[must_use]
    pub fn skip_ink(mut self) -> Line {
        self.skip_ink = true;
        self
    }

    fn strokes(
        &self,
        part: StrokePart,
        rows: &[RangeRow],
        inked: &Inked<'_>,
        (typography, gaps): (&Typography, &Gaps<'_>),
        out: &mut Vec<Stroke>,
    ) {
        let color = self.ink.resolve(inked);
        let rules = typography.decoration;
        let thickness = self.thickness.unwrap_or(rules.thickness);
        let under = part == StrokePart::Underline;
        let half = self.pattern.half_band(thickness);
        let mut pieces = Vec::new();
        for row in rows {
            if row.ink.width <= 0.0 {
                continue;
            }
            let below =
                (under && self.below_descenders).then_some(row.baseline + row.descent + half);
            let middle = match (self.offset, below) {
                (Some((pixels, em)), Some(below)) => below + pixels + em * row.font_size,
                (None, Some(below)) => below,
                (Some((pixels, em)), None) => row.baseline + pixels + em * row.font_size,
                (None, None) if under => {
                    row.baseline + row.descent * rules.underline_offset + thickness / 2.0
                }
                (None, None) => {
                    let half_leading = (row.line.height - row.ascent - row.descent) / 2.0;
                    row.baseline
                        - row.ascent * rules.strikethrough_offset
                        - half_leading * rules.strikethrough_leading
                        + thickness / 2.0
                }
            };
            let top = middle - thickness / 2.0;
            let span = (row.ink.x, row.ink.x + row.ink.width);
            let skips = if under && self.skip_ink {
                gaps(
                    row,
                    (middle - half, middle + half),
                    span,
                    skip_gap(thickness),
                )
            } else {
                Vec::new()
            };
            let spans = spans_between(span, &skips, thickness);
            pieces.clear();
            self.pattern
                .pieces(span, top, thickness, &spans, &mut pieces);
            out.extend(pieces.iter().map(|piece| Stroke {
                part,
                rect: piece.rect,
                radius: piece.radius,
                color,
                wave: piece.wave,
            }));
        }
    }
}

pub(crate) fn skip_gap(thickness: f32) -> f32 {
    (1.5 * thickness).max(1.5)
}

/// A wash behind the text: its ink, its corner radius, and how far it
/// reaches past the text.
#[derive(Clone, Debug)]
pub struct Wash {
    ink: Ink,
    radius: f32,
    outset: (f32, f32),
    glyph_box: bool,
    merged: bool,
}

impl Wash {
    /// A wash in `ink` over the line box of each row the text covers.
    pub fn new(ink: Ink) -> Wash {
        Wash {
            ink,
            radius: 0.0,
            outset: (0.0, 0.0),
            glyph_box: false,
            merged: false,
        }
    }

    /// Round its corners by `radius` pixels.
    #[must_use]
    pub fn radius(mut self, radius: f32) -> Wash {
        self.radius = radius.max(0.0);
        self
    }

    /// Reach `x` pixels past the text on the left and on the right, and
    /// `y` above and below it. Negative values draw it inside.
    #[must_use]
    pub fn outset(mut self, x: f32, y: f32) -> Wash {
        self.outset = (x, y);
        self
    }

    /// Cover the glyph box (ascent and descent) rather than the line box.
    #[must_use]
    pub fn glyph_box(mut self) -> Wash {
        self.glyph_box = true;
        self
    }

    /// Never draw over another wash of the same annotation kind: where two
    /// annotations of the kind overlap on a line, the overlap is drawn once,
    /// by the first in document order, and each later one draws only what
    /// is left of it. Without it, each draws all of its own and an overlap
    /// is drawn twice. Two marks of one name never overlap, so a mark's
    /// wash is drawn as it is.
    #[must_use]
    pub fn merged(mut self) -> Wash {
        self.merged = true;
        self
    }

    fn strokes(&self, rows: &[RangeRow], inked: &Inked<'_>, out: &mut Vec<Stroke>) {
        let color = self.ink.resolve(inked);
        let (dx, dy) = self.outset;
        for row in rows {
            let base = if self.glyph_box { row.ink } else { row.line };
            if base.width <= 0.0 {
                continue;
            }
            out.push(Stroke {
                wave: None,
                part: StrokePart::Wash,
                rect: Rect::new(
                    base.x - dx,
                    base.y - dy,
                    (base.width + 2.0 * dx).max(0.0),
                    (base.height + 2.0 * dy).max(0.0),
                ),
                radius: self.radius,
                color,
            });
        }
    }
}

/// A shadow under the text (`text-shadow`): its ink, how far it is
/// offset from the glyphs and how far it blurs.
///
/// ```
/// use proseframe::view::look::{Ink, Look, Shadow};
/// use proseframe::view::Color;
///
/// let shade = Ink::pair(Color::rgba(0x00000055), Color::rgba(0x000000cc));
/// let look = Look::drawn().with_shadow(Shadow::new(shade).offset(1.0, 2.0).blur(3.0));
/// assert!(look.draws());
/// ```
#[derive(Clone, Debug)]
pub struct Shadow {
    ink: Ink,
    offset: (f32, f32),
    blur: f32,
}

impl Shadow {
    /// A shadow in `ink`, one pixel right of the glyphs and one below,
    /// with no blur.
    pub fn new(ink: Ink) -> Shadow {
        Shadow {
            ink,
            offset: (1.0, 1.0),
            blur: 0.0,
        }
    }

    /// `x` pixels right of the glyphs and `y` below them (negative: left
    /// and above).
    #[must_use]
    pub fn offset(mut self, x: f32, y: f32) -> Shadow {
        if x.is_finite() && y.is_finite() {
            self.offset = (x, y);
        }
        self
    }

    /// Blurred over `radius` pixels. A front end that cannot blur a glyph
    /// draws soft copies of it around the offset instead
    /// ([`crate::adapter::front_end::paint::TextShadow::copies`]).
    #[must_use]
    pub fn blur(mut self, radius: f32) -> Shadow {
        if radius.is_finite() {
            self.blur = radius.max(0.0);
        }
        self
    }

    pub(crate) fn resolve(&self, inked: &Inked<'_>) -> Shadowed {
        Shadowed {
            offset: self.offset,
            blur: self.blur,
            color: self.ink.resolve(inked),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shadowed {
    pub(crate) offset: (f32, f32),
    pub(crate) blur: f32,
    pub(crate) color: Color,
}

#[derive(Debug, Default)]
pub(crate) struct WashCover {
    lines: HashMap<(String, i64, i64), Vec<(f32, f32)>>,
}

impl WashCover {
    pub(crate) fn clip(&mut self, kind: &str, stroke: Stroke, out: &mut Vec<Stroke>) {
        if stroke.part != StrokePart::Wash {
            out.push(stroke);
            return;
        }
        let rect = stroke.rect;
        let key = (
            kind.to_owned(),
            (rect.y * 4.0).round() as i64,
            (rect.height * 4.0).round() as i64,
        );
        let covered = self.lines.entry(key).or_default();
        let mut pieces = vec![(rect.x, rect.x + rect.width)];
        for &(a, b) in covered.iter() {
            pieces = pieces
                .into_iter()
                .flat_map(|(x0, x1)| {
                    if x1 <= a || x0 >= b {
                        return vec![(x0, x1)];
                    }
                    let mut left = Vec::new();
                    if x0 < a {
                        left.push((x0, a));
                    }
                    if x1 > b {
                        left.push((b, x1));
                    }
                    left
                })
                .filter(|(x0, x1)| x1 - x0 > 0.25)
                .collect();
        }
        for (x0, x1) in pieces {
            covered.push((x0, x1));
            out.push(Stroke {
                rect: Rect::new(x0, rect.y, x1 - x0, rect.height),
                ..stroke
            });
        }
    }
}

/// Which part of a look a [`Stroke`] draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokePart {
    /// The wash, under the text and the selection.
    Wash,
    /// The underline, over the text.
    Underline,
    /// The strikethrough, over the text.
    Strike,
}

/// One rectangle a look draws: a row of a wash, a line, or one dot of a
/// dotted line. A block's are relative to its top-left corner
/// ([`MarkedRun::strokes`]); an annotation's are in document space
/// ([`crate::adapter::front_end::paint::Decorations::strokes`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// What it is part of.
    pub part: StrokePart,
    /// Where.
    pub rect: Rect,
    /// Its corner radius.
    pub radius: f32,
    /// Its color.
    pub color: Color,
    pub(crate) wave: Option<Wave>,
}

impl Stroke {
    /// Whether it is drawn over the text: the lines are, a wash is not.
    pub fn over_text(&self) -> bool {
        self.part != StrokePart::Wash
    }
}

/// One row a marked run covers, relative to its block's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkRow {
    /// The row in the block.
    pub row: usize,
    /// Where the run starts on the row.
    pub x: f32,
    /// How wide it is on the row.
    pub width: f32,
}

/// A run of a block's text under one mark whose look is not plain,
/// measured with the block's layout ([`crate::extension::layout::BlockLayout::marked`]).
#[derive(Clone, Debug, PartialEq)]
pub struct MarkedRun {
    /// The mark.
    pub mark: Mark,
    /// The characters it covers, as offsets in the block's text.
    pub range: Range<usize>,
    /// The rows it covers, in order. A row of hidden text is left out.
    pub rows: Vec<MarkRow>,
    /// What its look draws, relative to the block's top-left corner.
    pub strokes: Vec<Stroke>,
    pub(crate) shadow: Option<(Range<usize>, Shadowed)>,
}

type When = dyn Fn(&Inked<'_>) -> bool;

/// How one mark or annotation kind is drawn.
///
/// [`Look::plain`] draws its text as plain text, on purpose: a mark that
/// only means something, such as a speaker or a code tag.
/// [`Look::painted`] is drawn by the feature's own extension, which the
/// view hands the measured rows of every annotation of the kind
/// ([`crate::extension::Canvas::annotations_of`]) and of every mark
/// ([`crate::extension::Canvas::marks_of`]). Any other look is drawn
/// by the view from its parts ([`Look::drawn`] and the parts after it),
/// and a painted look may have parts too, which the view draws under and
/// over what the extension paints.
#[derive(Clone, Default)]
pub struct Look {
    painted: bool,
    ink: Option<Ink>,
    bold: bool,
    italic: bool,
    letter_spacing: Option<f32>,
    features: Option<FontFeatures>,
    case: Option<TextCase>,
    wash: Option<Wash>,
    underline: Option<Line>,
    strike: Option<Line>,
    shadow: Option<Shadow>,
    when: Option<Rc<When>>,
    rank: i32,
}

impl fmt::Debug for Look {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Look")
            .field("painted", &self.painted)
            .field("ink", &self.ink)
            .field("bold", &self.bold)
            .field("italic", &self.italic)
            .field("letter_spacing", &self.letter_spacing)
            .field("features", &self.features)
            .field("case", &self.case)
            .field("wash", &self.wash)
            .field("underline", &self.underline)
            .field("strike", &self.strike)
            .field("shadow", &self.shadow)
            .field("when", &self.when.is_some())
            .field("rank", &self.rank)
            .finish()
    }
}

impl Look {
    /// Drawn as plain text.
    pub fn plain() -> Look {
        Look::default()
    }

    /// Painted by the feature's extension, which the feature must have.
    pub fn painted() -> Look {
        Look {
            painted: true,
            ..Look::default()
        }
    }

    /// Drawn by the view, from the parts added after it.
    pub fn drawn() -> Look {
        Look::default()
    }

    /// A wash in `ink` behind the text.
    pub fn wash(ink: Ink) -> Look {
        Look::drawn().with_wash(Wash::new(ink))
    }

    /// A solid underline in `ink`.
    pub fn underline(ink: Ink) -> Look {
        Look::drawn().with_underline(Line::solid(ink))
    }

    /// A dotted underline in `ink`.
    pub fn dotted_underline(ink: Ink) -> Look {
        Look::drawn().with_underline(Line::dotted(ink))
    }

    /// A solid strikethrough in `ink`.
    pub fn strike(ink: Ink) -> Look {
        Look::drawn().with_strike(Line::solid(ink))
    }

    /// The glyphs in `ink`. A text color an extension gives
    /// ([`crate::extension::TextColors`]) still wins over it.
    #[must_use]
    pub fn ink(mut self, ink: Ink) -> Look {
        self.ink = Some(ink);
        self
    }

    /// The glyphs bold.
    #[must_use]
    pub fn bold(mut self) -> Look {
        self.bold = true;
        self
    }

    /// The glyphs italic.
    #[must_use]
    pub fn italic(mut self) -> Look {
        self.italic = true;
        self
    }

    /// The glyphs spaced `em` ems apart (of the block's size) in place of
    /// the block's letter spacing
    /// ([`crate::view::typography::TextSpacing::letter`]): looser for a run
    /// in small caps or capitals. A higher [`Look::rank`]'s spacing wins.
    #[must_use]
    pub fn letter_spacing(mut self, em: f32) -> Look {
        self.letter_spacing = em.is_finite().then_some(em);
        self
    }

    /// The glyphs set with these OpenType features: tabular figures for
    /// times that stack, a stylistic set for a kind of text. Each choice
    /// the look makes replaces the block's
    /// ([`crate::view::typography::Typography::body_features`]) and the
    /// rest stay the block's; stylistic sets and character variants add
    /// to the block's. A higher [`Look::rank`]'s choice wins. Code keeps
    /// the face's own.
    #[must_use]
    pub fn features(mut self, features: FontFeatures) -> Look {
        self.features = Some(features);
        self
    }

    /// The glyphs drawn in `case` in place of the block's
    /// ([`crate::view::typography::Typography::body_case`]): capitals for a
    /// label kept as ordinary text underneath. [`TextCase::None`] draws the
    /// run as typed inside a block set in capitals. A higher
    /// [`Look::rank`]'s case wins. Code keeps the case typed.
    #[must_use]
    pub fn case(mut self, case: TextCase) -> Look {
        self.case = Some(case);
        self
    }

    /// `wash` behind the text, in place of any wash before.
    #[must_use]
    pub fn with_wash(mut self, wash: Wash) -> Look {
        self.wash = Some(wash);
        self
    }

    /// `line` under the text, in place of any underline before.
    #[must_use]
    pub fn with_underline(mut self, line: Line) -> Look {
        self.underline = Some(line);
        self
    }

    /// `line` through the text, in place of any strikethrough before.
    #[must_use]
    pub fn with_strike(mut self, line: Line) -> Look {
        self.strike = Some(line);
        self
    }

    /// `shadow` under the text, in place of any shadow before.
    #[must_use]
    pub fn with_shadow(mut self, shadow: Shadow) -> Look {
        self.shadow = Some(shadow);
        self
    }

    /// No shadow.
    #[must_use]
    pub fn without_shadow(mut self) -> Look {
        self.shadow = None;
        self
    }

    /// No wash.
    #[must_use]
    pub fn without_wash(mut self) -> Look {
        self.wash = None;
        self
    }

    /// No underline.
    #[must_use]
    pub fn without_underline(mut self) -> Look {
        self.underline = None;
        self
    }

    /// No strikethrough.
    #[must_use]
    pub fn without_strike(mut self) -> Look {
        self.strike = None;
        self
    }

    /// Which look's glyph parts win where marks with looks overlap: the
    /// higher rank's are applied last, so its ink is the one the letters
    /// take. Looks of equal rank are applied in the order of their marks'
    /// names. Bold and italic add up whatever the ranks. 0 by default.
    #[must_use]
    pub fn rank(mut self, rank: i32) -> Look {
        self.rank = rank;
        self
    }

    /// Drawn only where `shows` answers true; elsewhere the text is plain
    /// and no extension is handed its rows.
    #[must_use]
    pub fn when(mut self, shows: impl Fn(&Inked<'_>) -> bool + 'static) -> Look {
        self.when = Some(Rc::new(shows));
        self
    }

    /// Whether the feature's extension paints it.
    pub fn is_painted(&self) -> bool {
        self.painted
    }

    /// Whether it is drawn as plain text.
    pub fn is_plain(&self) -> bool {
        !self.painted && !self.draws()
    }

    /// Whether the view draws a part of it: a glyph ink or style, a wash,
    /// a line or a shadow.
    pub fn draws(&self) -> bool {
        self.has_glyphs() || self.has_strokes() || self.shadow.is_some()
    }

    pub(crate) fn ranked(&self) -> i32 {
        self.rank
    }

    pub(crate) fn merges_washes(&self) -> bool {
        self.wash.as_ref().is_some_and(|wash| wash.merged)
    }

    pub(crate) fn has_glyphs(&self) -> bool {
        self.ink.is_some()
            || self.bold
            || self.italic
            || self.letter_spacing.is_some()
            || self.features.is_some()
            || self.case.is_some()
    }

    pub(crate) fn text_case(&self) -> Option<TextCase> {
        self.case
    }

    pub(crate) fn has_strokes(&self) -> bool {
        self.wash.is_some() || self.underline.is_some() || self.strike.is_some()
    }

    pub(crate) fn wants_rows(&self) -> bool {
        self.painted || self.has_strokes() || self.shadow.is_some()
    }

    pub(crate) fn shadow(&self, inked: &Inked<'_>) -> Option<Shadowed> {
        self.shadow.as_ref().map(|shadow| shadow.resolve(inked))
    }

    pub(crate) fn shows(&self, inked: &Inked<'_>) -> bool {
        self.when.as_ref().is_none_or(|shows| shows(inked))
    }

    pub(crate) fn style_glyphs(&self, run: &mut StyledRun, inked: &Inked<'_>, font_size: f32) {
        run.bold |= self.bold;
        run.italic |= self.italic;
        if let Some(em) = self.letter_spacing
            && !run.code
        {
            run.letter_spacing = em * font_size;
        }
        if let Some(features) = self.features
            && !run.code
        {
            run.features = features.over(run.features);
        }
        if let Some(ink) = &self.ink {
            run.color = Some(ink.resolve(inked));
        }
    }

    pub(crate) fn strokes(
        &self,
        rows: &[RangeRow],
        inked: &Inked<'_>,
        (typography, gaps): (&Typography, &Gaps<'_>),
        out: &mut Vec<Stroke>,
    ) {
        if let Some(wash) = &self.wash {
            wash.strokes(rows, inked, out);
        }
        if let Some(line) = &self.underline {
            line.strokes(StrokePart::Underline, rows, inked, (typography, gaps), out);
        }
        if let Some(line) = &self.strike {
            line.strokes(StrokePart::Strike, rows, inked, (typography, gaps), out);
        }
    }
}
