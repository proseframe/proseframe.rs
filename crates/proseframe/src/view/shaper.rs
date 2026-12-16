use std::any::Any;
use std::ops::Range;
use std::rc::Rc;

use crate::view::fonts::{FaceMatch, FontDescriptor};
use crate::view::theme::{Color, MarkColors};
use crate::view::typography::FontFeatures;

/// The shaper's own id for a face it resolved. Opaque: it means whatever
/// the shaper that handed it out says it means, and the [`FontFace`]
/// recorded beside it ([`ShapedText::fonts`]) is how anyone else finds out
/// what face it stands for. A backend's ids are its text system's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontId(pub usize);

/// A glyph's index in its font (CoreText's `CGGlyph` on macOS), which is
/// what an outline is built from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GlyphId(pub u32);

/// A font face the shaped text refers to by id: the descriptor the shaper
/// resolved the id from (family, weight, slant), recorded once at shaping
/// time so an extension can find the face's bytes without a window
/// (`fonts::FontRegistry`). Empty for [`MonoShaper`].
#[derive(Clone, Debug)]
pub struct FontFace {
    /// The shaper's id for the face; what a glyph carries.
    pub id: FontId,
    /// The descriptor the id was resolved from.
    pub font: FontDescriptor,
}

/// A run of the block's text with uniform formatting, in UTF-8 bytes.
///
/// One flag per mark the shaper knows how to draw (the built-in six).
/// `code` and `link` change the font and the ink as well as adding a
/// decoration, so the shaper resolves them; the *background* behind a
/// code run is geometry, computed by the layout
/// ([`crate::extension::layout::BlockLayout::decorations`]) so it can be asserted
/// without a window.
///
/// [`StyledRun::color`] is the one field that is not a mark: a color an
/// extension gave the run from outside the document
/// ([`crate::extension::TextColors`]), which wins over every ink the
/// marks would give it ([`StyledRun::ink`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StyledRun {
    /// Length in bytes.
    pub len: usize,
    /// Bold.
    pub bold: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
    /// Struck through.
    pub strikethrough: bool,
    /// Inline code: the monospace family, the code ink and a background
    /// quad behind it.
    pub code: bool,
    /// A hyperlink: the link ink and an underline.
    pub link: bool,
    /// The color an extension gave this text
    /// ([`crate::extension::TextColors`]), computed from outside and
    /// not stored in the document. `None` for the ink the marks give it.
    pub color: Option<Color>,
    /// Where the run sits against the line's baseline: raised for
    /// superscript, lowered for subscript, as the typography sets them.
    pub position: RunPosition,
    /// Small capitals: its lowercase letters drawn as capitals the height
    /// of a lowercase letter. A shaper uses the face's own small capitals
    /// (OpenType `smcp`) when it has them for every lowercase letter of the
    /// run; otherwise it draws each lowercase letter as its capital at this
    /// fraction of the run's size. `None` for ordinary letters.
    pub small_caps: Option<f32>,
    /// Logical pixels added after each character of the run, as CSS's
    /// `letter-spacing` adds them; negative tightens. A shaper wraps with
    /// it, so a row with it still fits its width. The layout gives each
    /// space its own run when the block has word spacing, with the word
    /// spacing added here, and the no-break spaces an inline atom is
    /// shaped as a run of zero.
    pub letter_spacing: f32,
    /// The OpenType features the run is set with: the block's
    /// ([`crate::view::typography::Typography::body_features`]) with a
    /// look's laid over them. A shaper hands
    /// [`FontFeatures::settings`] to its text stack beside any feature it
    /// adds itself (`smcp`, `sups`); one whose stack takes no features
    /// sets the run with the face's defaults.
    pub features: FontFeatures,
}

/// Where a run sits against its line's baseline, as CSS's
/// `vertical-align: super` and `sub` set it.
///
/// A shaper sets a raised or lowered run with the face's own superior or
/// inferior glyphs (OpenType `sups` or `subs`) when the face has one for
/// each of the ten digits and for every character of the run, as CSS's
/// `font-variant-position` does for the run: those glyphs are drawn small
/// and high at the run's full size, on the baseline. The digits are asked
/// of the face, not of the run, so every raised number in one face is set
/// the same way: a face with superiors for some digits only never mixes
/// its own with drawn ones. Otherwise it sets the run at [`Script::scale`] of the size, shifted by
/// [`Script::shift`]. A shaper that can do neither leaves it on the
/// baseline at full size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RunPosition {
    /// On the baseline, at the block's size.
    #[default]
    Baseline,
    /// Superscript.
    Super(Script),
    /// Subscript.
    Sub(Script),
}

impl RunPosition {
    /// The OpenType feature that draws the run's glyphs in place, if any:
    /// `sups` or `subs`.
    pub fn feature(self) -> Option<&'static str> {
        match self {
            RunPosition::Baseline => None,
            RunPosition::Super(_) => Some("sups"),
            RunPosition::Sub(_) => Some("subs"),
        }
    }

    /// How a shaper without the face's own glyphs sets the run, if it is
    /// not on the baseline.
    pub fn script(self) -> Option<Script> {
        match self {
            RunPosition::Baseline => None,
            RunPosition::Super(script) | RunPosition::Sub(script) => Some(script),
        }
    }
}

/// How a raised or lowered run is set when the face has no glyphs of its
/// own for it ([`RunPosition`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Script {
    /// The run's size as a fraction of the block's.
    pub scale: f32,
    /// How far the run's baseline sits above the line's, as a fraction of
    /// the block's size; negative lowers it.
    pub shift: f32,
}

impl Script {
    /// The run's size in a block set at `font_size`.
    pub fn size(self, font_size: f32) -> f32 {
        font_size * self.scale
    }

    /// How far the run's baseline sits above the line's in a block set at
    /// `font_size`, in logical pixels.
    pub fn rise(self, font_size: f32) -> f32 {
        font_size * self.shift
    }
}

impl StyledRun {
    /// The ink the run's glyphs are drawn in, the one rule every front end
    /// follows: an extension's color ([`StyledRun::color`]) if it has one,
    /// else the link ink for a link, else the code ink for text set in the
    /// monospace face (`mono`: inline code, or a code-like block), else
    /// `base`, the block's ink ([`ShapeRequest::ink`]).
    ///
    /// Only the glyphs: the underline and strikethrough the view draws
    /// keep the colors [`crate::extension::layout::BlockLayout::decorations`]
    /// gives them, and the quad behind inline code is the theme's.
    pub fn ink(&self, mono: bool, base: Color, marks: MarkColors) -> Color {
        self.own_ink(mono, marks).unwrap_or(base)
    }

    pub(crate) fn own_ink(&self, mono: bool, marks: MarkColors) -> Option<Color> {
        if let Some(color) = self.color {
            Some(color)
        } else if self.link {
            Some(marks.link)
        } else if mono {
            Some(marks.code)
        } else {
            None
        }
    }

    /// An unformatted run of `len` bytes.
    pub fn plain(len: usize) -> StyledRun {
        StyledRun {
            len,
            ..StyledRun::default()
        }
    }

    /// Whether the run needs a background quad behind it.
    pub fn has_background(&self) -> bool {
        self.code
    }
}

/// What to shape.
#[derive(Clone, Copy, Debug)]
pub struct ShapeRequest<'a> {
    /// The block's text. May contain `\n`, which starts a new row —
    /// and a new [`PaintLine`]: each paragraph line is shaped on its own.
    ///
    /// An **inline atom** never reaches the shaper as itself: the layout
    /// substitutes its sentinel with a run of U+00A0 NO-BREAK SPACE as
    /// wide as the chip, and computes the chip's rectangle from those
    /// characters' x positions. That only holds if **no row ever ends
    /// inside such a run** — UAX #14's rules for glue, LB12 (no break
    /// after glue) and LB12a (none before it unless the character before
    /// is a space). The same ranges arrive as
    /// [`no_break`](Self::no_break), which is what a shaper acts on.
    ///
    /// The character is chosen so that a text stack's own wrapper can
    /// get this right unasked — epaint's and Zed's GPUI, which follows
    /// UAX #14, both name U+00A0 as a place they will not break — but
    /// "unasked" is not "always": the gpui 0.2.2 release on crates.io
    /// breaks before any U+00A0, and a stack that finds no other break
    /// opportunity on the row cuts the run anyway.
    /// [`no_break`](Self::no_break) is how a shaper is told to put those
    /// rows back together.
    pub text: &'a str,
    /// Runs covering `text` exactly.
    pub runs: &'a [StyledRun],
    /// Font size.
    pub font_size: f32,
    /// Row height.
    pub line_height: f32,
    /// Whether the whole block is bold (headings).
    pub bold: bool,
    /// Whether the whole block is monospace (a code block). Runs marked
    /// `code` inside it add nothing further: they are already mono, and
    /// the panel behind the block is their background.
    pub mono: bool,
    /// The ink ordinary text is set in: [`crate::view::Theme::text`] for this
    /// frame. A run the marks give an ink of their own (a link, inline
    /// code) uses that instead; everything else is this.
    ///
    /// It arrives with the text rather than living on the shaper because
    /// the theme arrives per frame and a shaper may be expensive to
    /// build: a shaper that owns a font system reads and parses its
    /// faces once and then lives as long as the surface, so a light page
    /// and a dark page would otherwise need two of them. A theme change
    /// drops every layout ([`crate::extension::layout::DocumentLayout::set_theme`]),
    /// so the ink is re-baked into every block that is still on screen
    /// anyway.
    pub ink: Color,
    /// The colors the marks bake in.
    pub marks: MarkColors,
    /// Width to wrap at.
    pub wrap_width: f32,
    /// Device pixels per logical pixel, as
    /// [`crate::adapter::front_end::FrontEnd::scale`] gave it for this frame.
    ///
    /// Everything else here, and every number that comes back, is in
    /// **logical** pixels; this is for a text stack that has to know the
    /// device grid while it lays out. A stack that snaps each glyph to a
    /// whole device pixel produces per-character positions quantized to
    /// `1 / scale`, so a line shaped at one scale is wrong at another,
    /// and the layout is the only place that knows the scale changed.
    ///
    /// It arrives with the text for the same reason
    /// [`ink`](Self::ink) does: it is a fact about the frame, not about
    /// the shaper, and a shaper that owns a font system outlives any
    /// one scale. A shaper that rasterizes later — GPUI's does — ignores
    /// the field. A change of scale drops every layout
    /// ([`crate::extension::layout::DocumentLayout::set_scale`]), so nothing
    /// shaped at the old one survives to be painted at the new one.
    pub scale: f32,
    /// Byte ranges of [`text`](Self::text) that **no row may end inside**:
    /// the runs of no-break spaces an inline atom is substituted with, and
    /// nothing else today.
    ///
    /// The ranges are in increasing order and do not overlap. A row that
    /// ends strictly between a range's `start` and its `end` cuts an atom
    /// in half, and the chip is then drawn in two pieces on two rows; a
    /// row may end *at* either edge of a range, which is an ordinary wrap
    /// beside the atom.
    ///
    /// This is the same requirement [`ShapeRequest::text`] states in terms
    /// of UAX #14's character classes, said in a way a shaper can act on
    /// without classifying characters.
    ///
    /// **Honoring it is not optional.** Every shaper in this repository
    /// runs over a text stack whose line breaker can be made to cut a run
    /// of glue. The repair is the same shape in each: after the stack
    /// has wrapped, any row that *starts* strictly inside a range
    /// ([`splits_no_break`]) is joined onto the row before it, so the row
    /// runs over the column rather than cutting the chip — the one
    /// overflow an atom is allowed. A shaper whose stack cuts glue that
    /// had a space before it can do better: GPUI's moves such a row's
    /// start back to the last space before the range and wraps the rest
    /// of the line again, so the row keeps to the column. [`line_no_break_ranges`] puts the
    /// ranges in one paragraph line's own byte coordinates first, which
    /// is what a shaper that shapes a line at a time needs.
    ///
    /// The layout checks what came back either way
    /// ([`no_break_violations`]), so a shaper that gets it wrong is
    /// counted rather than silent.
    pub no_break: &'a [Range<usize>],
    /// Which way to lay the text out.
    ///
    /// The layout orders right-to-left and mixed text itself, by the
    /// Unicode Bidirectional Algorithm (UAX #9), a row at a time after the
    /// paragraph has been wrapped: it asks for each directional run of a
    /// row on its own, with `wrap_width: f32::MAX`, as
    /// [`TextDirection::Rtl`](crate::model::TextDirection::Rtl) or
    /// [`TextDirection::Ltr`](crate::model::TextDirection::Ltr), and paints
    /// the runs where the algorithm puts them.
    ///
    /// - **`Rtl`**: the text is one right-to-left run. Lay it out from the
    ///   right: its first character rightmost, the rest to its left, with
    ///   brackets mirrored and a script's joining forms, as a text stack's
    ///   own bidi does for a right-to-left paragraph. Glyphs go in the
    ///   line's glyph array left to right, as always.
    /// - **`Ltr`**: the text is one left-to-right run. Lay it out left to
    ///   right.
    /// - **`Auto`**: everything else, the wrapping of a whole paragraph line
    ///   among it. The text stack may order it as it would on its own; only
    ///   where each row breaks and each character's advance are read.
    ///
    /// Whatever the direction, a [`LineFragment`]'s `xs` count the
    /// characters' advances in their logical order, from the row's left
    /// edge: the widths are what the layout reads.
    pub direction: crate::model::TextDirection,
}

/// One visual row of a block.
///
/// The fragments of one paragraph line **tile it**: the first begins at
/// the line's first byte, every fragment's `byte_range.end` is the next
/// one's start, and the last ends at the line's end. The only byte ever
/// skipped between two fragments is the `\n` of a hard break, which ends
/// a paragraph line rather than a row of one. In particular a whitespace
/// run that a soft wrap swallowed belongs to the row it **ended**, not to
/// the row that follows: hit testing, `home`/`end` and the layout's
/// `last_drawn_offset` all depend on it.
#[derive(Clone, Debug, PartialEq)]
pub struct LineFragment {
    /// Bytes of the block text on this row (the `\n` ending a row is not
    /// included).
    pub byte_range: Range<usize>,
    /// Code points of the block text on this row.
    pub char_range: Range<usize>,
    /// The x of each character's left edge relative to the row's left edge,
    /// plus one final entry for the right edge of the last character:
    /// `xs.len() == char_range.len() + 1`, never decreasing. A shaper
    /// starts each row at 0. In a laid-out block the first row of a
    /// paragraph with a first-line indent starts at the indent
    /// ([`crate::extension::layout::BlockLayout::first_line_indent`]).
    ///
    /// A row holding right-to-left text is drawn in the order the Unicode
    /// Bidirectional Algorithm gives it, so its characters are not where
    /// `xs` would put them: `xs` still counts their advances in logical
    /// order, from `xs[0]`, the row's left edge as drawn, to the last entry,
    /// and the width of characters `a..b` is `xs[b] - xs[a]`. Where each
    /// character is drawn comes from the layout's geometry
    /// ([`crate::extension::layout::BlockLayout::caret_at`],
    /// [`crate::extension::layout::DocumentLayout::rects_for_range`]).
    pub xs: Vec<f32>,
    /// Row index within the block; the row's top is `row * line_height`.
    pub row: usize,
    /// The row ends at a `\n` (which sits at `char_range.end`).
    pub hard_break: bool,
}

impl LineFragment {
    /// Width of the row's text.
    pub fn width(&self) -> f32 {
        self.xs.last().copied().unwrap_or(0.0)
    }

    /// Whether the row ends at a soft wrap (the next row continues the
    /// same paragraph line).
    pub fn soft_wrapped(&self, total_chars: usize) -> bool {
        !self.hard_break && self.char_range.end < total_chars
    }
}

/// Where one glyph of a shaped line sits in its line's glyph array:
/// which run, and which glyph of that run. Ordered the way the array is
/// walked, so a row is the half-open span between two of them.
///
/// A "run" is the shaper's own grouping and nothing here reads meaning
/// into it: a shaper whose text stack hands back visual rows may call a
/// row a run and index `{run: row, glyph: i}`, which is what
/// `proseframe-cosmic` and `proseframe::egui` do. See [`ShapedLineData`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct GlyphIndex {
    /// The run.
    pub run: usize,
    /// The glyph within the run.
    pub glyph: usize,
}

impl GlyphIndex {
    /// Past every glyph of every line: the end of a row that no wrap
    /// boundary closes.
    pub const END: GlyphIndex = GlyphIndex {
        run: usize::MAX,
        glyph: usize::MAX,
    };
}

/// One glyph of a shaped line, built on demand by
/// [`ShapedLineData::glyph`].
///
/// `x` is measured from the left edge of the line, or of the row the
/// glyph is on — whichever the shaper finds natural, since the only
/// reader subtracts the row's first x (see [`ShapedLineData`]).
///
/// `id`, `font` and `is_emoji` are the three fields a shaper may be
/// unable to answer: a rendering-oriented text stack keeps neither glyph
/// ids nor the face a fallback resolved to, and whether a glyph is drawn
/// in color is often known only to the rasterizer. Such a shaper fills
/// them in as best it can and says so once, through
/// [`Shaper::glyph_detail`], so that an extension building outlines can
/// tell an incapable backend from a face it simply does not have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineGlyph {
    /// The glyph's index in its font. Meaningful only when the shaper
    /// reports [`GlyphDetail::Identified`].
    pub id: GlyphId,
    /// The face it is drawn from ([`ShapedText::fonts`]). Under
    /// [`GlyphDetail::PositionsOnly`] this is the face the *run* asked
    /// for, which is wrong exactly where it matters: a fallback.
    pub font: FontId,
    /// x of the glyph origin from the left edge of the line or the row.
    pub x: f32,
    /// Vertical offset of the glyph from its row's baseline.
    pub y: f32,
    /// UTF-8 byte index of the glyph's character within the line's text.
    pub byte_index: usize,
    /// A color glyph; it has no outline worth cutting. A shaper that
    /// cannot tell (the answer belongs to the rasterizer in most stacks)
    /// may guess from the character, or answer `false` and report
    /// [`GlyphDetail::PositionsOnly`].
    pub is_emoji: bool,
}

/// What a shaper's glyphs can be asked, beyond where they sit.
///
/// Every consumer of [`crate::adapter::front_end::row_glyphs`] gets positions; only
/// some shapers can also name the glyph and the face it was drawn from,
/// which is what an outline is cut from. A shaper says which it is once,
/// on the [`Shaper`], rather than per glyph: it is a property of the text
/// stack, and putting it on the glyph would cost the backend that *can*
/// answer a byte and a branch per glyph for nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlyphDetail {
    /// [`LineGlyph::id`] is the glyph's index in the face
    /// [`LineGlyph::font`] names, and that face is the one that drew it.
    /// An outline can be built from the face's bytes. GPUI's shaper and
    /// the cosmic-text shaper are this.
    #[default]
    Identified,
    /// The shaper knows where every glyph goes and not which glyph it is:
    /// `id` is `GlyphId(0)`, `font` is the face the run asked for rather
    /// than the one that drew the character, and `is_emoji` is a guess or
    /// `false`. Everything the editor itself draws still works —
    /// positions, hit testing, selection, the view's own painting — and
    /// only extensions that cut outlines are lost. [`MonoShaper`] and the
    /// egui proof are this.
    PositionsOnly,
}

/// A shaped line as the neutral side reads it: its glyphs in painting
/// order, addressed by [`GlyphIndex`], and the wrap boundaries that cut
/// them into visual rows.
///
/// The shaper's own line type implements this and stays whole behind it —
/// [`PaintGlyphs`] hands the adapter its type back as an [`Any`], which
/// is how the GPUI view paints the very line it shaped.
///
/// # What the neutral side actually does with these methods
///
/// [`crate::adapter::front_end::row_glyphs`] is the only reader, and it:
///
/// - walks row *r* from `wrap_boundaries()[r - 1]` (or `{run: 0, glyph:
///   0}` for the first row) up to `wrap_boundaries()[r]`, stepping
///   `glyph` and moving on to run `run + 1` when `run_len(run)` is
///   reached. So a **"run" is whatever grouping the shaper finds
///   convenient**: GPUI's are style runs, and a row spans as many of them
///   as it has styles; cosmic-text's and egui's are one run per visual
///   row, which satisfies this exactly. The only requirement is that
///   concatenating the runs in order gives the line's glyphs in the order
///   they are painted, left to right.
/// - subtracts the row's first glyph's x from every glyph of the row, so
///   **x may be relative to the unwrapped line or to the row**, as long
///   as it is the same choice for every glyph of a row.
/// - takes a [`LineGlyph`] **by value**, so a shaper may build one on
///   demand out of its own glyph and never store one. Nothing here hands
///   out a `&[LineGlyph]` for that reason: a slice would force every
///   shaper whose native glyph is not already `LineGlyph`-shaped — which
///   is every shaper written so far — to materialize 32 bytes per glyph
///   at shaping time and keep it.
///
/// # What a shaper must guarantee
///
/// - `wrap_boundaries()` names the **first glyph of each visual row after
///   the first**, in strictly increasing order: one entry per
///   [`LineFragment`] the shaper made for this line past the first. A
///   line of one row reports none. A boundary at the line's first glyph,
///   at or past its last, or repeating the one before it starts no row
///   ([`wrap_row_starts`] drops those), and the rows would then disagree
///   with the fragments, so do not report one.
/// - A **hard break never appears inside a line**. The block's text is
///   split at `\n` and each paragraph line is shaped into its own
///   [`PaintLine`], so a `\n` has no glyph and no boundary describes one.
/// - A line with **no glyphs** — an empty paragraph, or an empty
///   paragraph line between two hard breaks — reports no boundaries.
///   `runs()` may be 0 or a single run of 0 glyphs; the walk yields
///   nothing either way. The line still has one [`LineFragment`] (whose
///   `xs` is `[0.0]`) and one [`PaintLine`].
/// - A glyph's `byte_index` is an offset into **the line's own text**,
///   not the block's; the walk adds [`PaintLine::start_byte`]. For a
///   block holding inline atoms that text is the *substituted* string
///   (see [`ShapeRequest::text`]), and the walk maps it back and drops
///   the placeholders.
/// - A shaped line is **cached for the life of the block**: the layout
///   re-reads it every frame and re-shapes only when the document, the
///   width, the typography or the theme changes. A shaper whose lines can
///   go stale for a reason the layout cannot see — a rebuilt glyph atlas
///   — must say so through [`Shaper::generation`], which the layout reads
///   once per frame. A change of device scale is not one of those
///   reasons: it is [`crate::adapter::front_end::FrontEnd::set_scale`], and
///   the frame invalidates every layout on it the way it does on a theme
///   change.
pub trait ShapedLineData: Any {
    /// Font size the line was shaped at, in logical pixels.
    fn font_size(&self) -> f32;
    /// The size a run's glyphs are drawn at: the line's, unless the shaper
    /// set the run at a size of its own (a superscript,
    /// [`StyledRun::position`]). A shaper that never does keeps the
    /// default.
    fn run_font_size(&self, run: usize) -> f32 {
        let _ = run;
        self.font_size()
    }
    /// Where each visual row after the first begins, in order.
    fn wrap_boundaries(&self) -> &[GlyphIndex];
    /// How many runs the line has (whatever the shaper calls a run; see
    /// the trait's docs).
    fn runs(&self) -> usize;
    /// How many glyphs a run has; 0 for a run that does not exist.
    fn run_len(&self, run: usize) -> usize;
    /// One glyph, or `None` past the end of the run or the line. Built on
    /// demand: nothing requires a shaper to store a [`LineGlyph`].
    fn glyph(&self, at: GlyphIndex) -> Option<LineGlyph>;
}

impl std::fmt::Debug for dyn ShapedLineData + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn ShapedLineData").finish_non_exhaustive()
    }
}

/// A paint line's glyphs: an opaque handle over whatever the shaper made,
/// enumerable through [`ShapedLineData`] and downcastable by the adapter
/// that recognizes it ([`PaintGlyphs::downcast`]).
#[derive(Debug, Clone)]
pub struct PaintGlyphs(Rc<dyn ShapedLineData>);

impl PaintGlyphs {
    /// Wrap a shaper's line.
    pub fn new(line: Rc<dyn ShapedLineData>) -> PaintGlyphs {
        PaintGlyphs(line)
    }

    /// The line as the neutral side reads it.
    pub fn data(&self) -> &dyn ShapedLineData {
        &*self.0
    }

    /// The line as the shaper that made it knows it, or `None` when it
    /// came from another shaper (a headless test's, for one).
    pub fn downcast<T: ShapedLineData>(&self) -> Option<&T> {
        (&*self.0 as &dyn Any).downcast_ref::<T>()
    }
}

/// A shaped list marker's ink: opaque, because nothing but the adapter
/// that made it ever looks inside — a marker's glyphs are painted, never
/// enumerated.
#[derive(Debug, Clone)]
pub struct MarkerInk(Rc<dyn Any>);

impl MarkerInk {
    /// Wrap a shaper's marker line.
    pub fn new(line: Rc<dyn Any>) -> MarkerInk {
        MarkerInk(line)
    }

    /// The marker as the shaper that made it knows it.
    pub fn downcast<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }
}

crate::model::pub_for_internals_item! {
    /// A synthetic line: one glyph per character, positioned by
    /// [`MonoShaper::advance`].
    #[derive(Clone, Debug)]
    pub struct MonoLine {
        /// Font size.
        pub font_size: f32,
        /// `(byte index within the line, x from the line's left edge)` per
        /// character, in order — the unwrapped coordinates of one run.
        pub glyphs: Vec<(usize, f32)>,
        /// Where each row after the first starts.
        pub row_starts: Vec<GlyphIndex>,
        /// `(first glyph, size, baseline offset)` of each run set at a size
        /// or baseline of its own ([`StyledRun::position`]), with the runs
        /// between at the line's, in order. Empty for a line all at the
        /// line's size, which is one run.
        pub runs: Vec<(usize, f32, f32)>,
    }
}

impl MonoLine {
    fn run_span(&self, run: usize) -> Option<(usize, usize, f32, f32)> {
        if self.runs.is_empty() {
            return (run == 0).then_some((0, self.glyphs.len(), self.font_size, 0.0));
        }
        let &(start, size, y) = self.runs.get(run)?;
        let end = self
            .runs
            .get(run + 1)
            .map_or(self.glyphs.len(), |next| next.0);
        Some((start, end, size, y))
    }

    fn index_of(&self, glyph: usize) -> GlyphIndex {
        let run = self
            .runs
            .partition_point(|(start, _, _)| *start <= glyph)
            .saturating_sub(1);
        let start = self.runs.get(run).map_or(0, |(start, _, _)| *start);
        GlyphIndex {
            run,
            glyph: glyph - start,
        }
    }
}

impl ShapedLineData for MonoLine {
    fn font_size(&self) -> f32 {
        self.font_size
    }

    fn run_font_size(&self, run: usize) -> f32 {
        self.run_span(run)
            .map_or(self.font_size, |(_, _, size, _)| size)
    }

    fn wrap_boundaries(&self) -> &[GlyphIndex] {
        &self.row_starts
    }

    fn runs(&self) -> usize {
        self.runs.len().max(1)
    }

    fn run_len(&self, run: usize) -> usize {
        self.run_span(run)
            .map_or(0, |(start, end, _, _)| end - start)
    }

    fn glyph(&self, at: GlyphIndex) -> Option<LineGlyph> {
        let (start, end, _, y) = self.run_span(at.run)?;
        if start + at.glyph >= end {
            return None;
        }
        let &(byte_index, x) = self.glyphs.get(start + at.glyph)?;
        Some(LineGlyph {
            id: GlyphId(0),
            font: FontId(0),
            x,
            y,
            byte_index,
            is_emoji: false,
        })
    }
}

/// One shaped line ready to paint, and the row it starts on.
///
/// A block's text is shaped one *paragraph line* at a time (a hard break
/// starts a new one), so a paint line covers `start_byte ..` of the block
/// text and may occupy several rows through soft wraps.
#[derive(Debug, Clone)]
pub struct PaintLine {
    /// The shaped, wrapped line.
    pub line: PaintGlyphs,
    /// The first row it occupies.
    pub row: usize,
    /// How many rows it occupies: the number of fragments made for it.
    pub rows: usize,
    /// Byte offset of the line's text within the block's text: what a
    /// glyph's line-relative byte index has to be shifted by.
    pub start_byte: usize,
}

impl PaintLine {
    /// How many rows the line occupies: one per fragment the shaper made
    /// for it. Not `wrap_boundaries().len() + 1` --- a boundary at the
    /// line's start or its last character, or a repeated one, starts no
    /// row (see [`wrap_row_starts`]), so the raw count runs ahead of the
    /// rows that exist.
    pub fn rows(&self) -> usize {
        self.rows
    }
}

/// The vertical metrics of a family at a size: what a row set in it is
/// tall, whether or not anything was shaped.
///
/// The answer to [`Shaper::line_metrics`], and the two numbers
/// [`ShapedText`] carries for a block. A row's glyph box is
/// `ascent + descent` tall and is centered in the row's line height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LineMetrics {
    /// Distance from the baseline to the top of the glyph box.
    pub ascent: f32,
    /// Distance from the baseline to the bottom of the glyph box.
    pub descent: f32,
    /// Distance from the baseline to the top of the face's capital
    /// letters (the OS/2 table's `sCapHeight`), or `None` when the text
    /// stack cannot say. What [`crate::view::typography::TextBoxTrim`]
    /// trims to; without it the trim stops at the top of the glyph box.
    pub cap_height: Option<f32>,
}

/// The shaped text of one block.
#[derive(Debug, Clone, Default)]
pub struct ShapedText {
    /// Visual rows, in order; one per row index.
    pub fragments: Vec<LineFragment>,
    /// The shaped lines, one per paragraph line: what the view paints,
    /// and what [`crate::extension::glyphs`] enumerates.
    pub paint: Vec<PaintLine>,
    /// Ascent of the block's font at its size: the glyph box of a row is
    /// `ascent + descent` tall, centered in the row's line height, which
    /// is how GPUI places the baseline (`padding_top = (line_height -
    /// ascent - descent) / 2`).
    pub ascent: f32,
    /// Descent of the block's font at its size.
    pub descent: f32,
    /// The faces the paint lines refer to, one per distinct font id.
    pub fonts: Vec<FontFace>,
}

impl ShapedText {
    /// Number of rows (at least 1).
    pub fn rows(&self) -> usize {
        self.fragments.len().max(1)
    }
}

/// A shaped list marker.
#[derive(Debug, Clone, Default)]
pub struct ShapedMarker {
    /// Advance width.
    pub width: f32,
    /// The shaped ink (None for [`MonoShaper`], which draws nothing).
    pub line: Option<MarkerInk>,
}

/// Shapes text into rows with per-character positions.
pub trait Shaper {
    /// Shape a block's text.
    ///
    /// **[`ShapeRequest::no_break`] is a requirement, not a hint.** No row
    /// this returns may end strictly inside one of those ranges: each is
    /// an inline atom's chip, and a row that ends inside one draws the
    /// chip in two pieces on two rows. No text stack in use here keeps
    /// them whole on its own in every case, so every shaper repairs what
    /// its stack did — see [`splits_no_break`] for the rule and
    /// [`line_no_break_ranges`] for the coordinates, and
    /// `proseframe_cosmic::shaper::join_no_break_rows` for a worked example.
    /// The layout checks the rows that come back ([`no_break_violations`])
    /// and counts what a shaper got wrong.
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText;
    /// Shape one plain line in a named family: a list marker, the
    /// fallback text inside an inline atom's chip, the alt text of an
    /// image placeholder — anything the view has to put on the page that
    /// is not a block of the document.
    ///
    /// `family` is the family to set it in, or `None` for the shaper's
    /// own reading family at regular weight, which is what a list marker
    /// wants. `color` is the ink; nothing about a label is the shaper's
    /// own state.
    ///
    /// The result is opaque ([`ShapedMarker`]): a label's glyphs are
    /// painted by the adapter that made them and never enumerated, so
    /// the adapter takes its own line back out with
    /// [`MarkerInk::downcast`].
    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker;

    /// Whether the shaper draws the underline and the strikethrough
    /// itself.
    ///
    /// `true` (the default) means a run marked `underline`, `link` or
    /// `strikethrough` comes back with its rule already in the shaped
    /// line, because the text system that shaped it is also the one that
    /// paints it: GPUI's `TextRun` carries both, and so does egui's
    /// `TextFormat`. Such a shaper needs nothing from the view.
    ///
    /// `false` means the marks reach the shaper as ink and family only,
    /// and the **view** draws the rules: the layout computes them from
    /// the run, the row, the per-character positions and the block's
    /// ascent and descent, exactly as it computes the quad behind inline
    /// code, and they arrive as [`crate::extension::layout::RunDecoration`]s in the
    /// step list. Answer `false` from any shaper whose renderer is not
    /// its text system's own — a rasterizer is the usual case — rather
    /// than inventing a rule from the face's metrics, so that the same
    /// document is underlined in the same place under every front end.
    fn draws_decorations(&self) -> bool {
        true
    }

    /// Whether the front end this shaper serves can paint one glyph of a
    /// line it shaped on its own, at any place and opacity
    /// ([`crate::adapter::front_end::Glyphs::Moving`]): what animating
    /// hiding and showing needs ([`crate::view::reflow`]).
    ///
    /// The default answers `false`, and then hiding and showing snap even
    /// with the motion turned on: a front end that knows nothing of the
    /// motion keeps working as it did. Answer `true` from a shaper whose
    /// front end implements the hook.
    #[cfg(feature = "reflow")]
    #[cfg_attr(docsrs, doc(cfg(feature = "reflow")))]
    fn paints_glyphs(&self) -> bool {
        false
    }

    /// Whether this shaper's glyphs name themselves
    /// ([`GlyphDetail::Identified`]) or only say where they go
    /// ([`GlyphDetail::PositionsOnly`]).
    ///
    /// Required, with no default, because the only default worth having
    /// would be the optimistic one and a shaper that has not thought
    /// about the question is exactly the one that cannot answer it: a
    /// text stack whose output is a rendering artifact drops the glyph
    /// id and the resolved face on the way out, and the shaper then
    /// reports `GlyphId(0)` in the reading face for every character. Two
    /// of the four shapers in this repository are in that position.
    ///
    /// Answer honestly. An extension that builds glyph outlines
    /// ([`crate::adapter::front_end::row_glyphs`] plus [`crate::view::fonts::FontRegistry`])
    /// asks this before it walks, so that a backend which cannot name its
    /// glyphs reports itself unsupported instead of silently cutting
    /// glyph 0 out of the reading face.
    fn glyph_detail(&self) -> GlyphDetail;

    /// The face this shaper draws `font` from, with its bytes: what an
    /// underline that skips ink
    /// ([`crate::view::typography::DecorationStyle::skip_ink`],
    /// [`crate::view::look::Line::skip_ink`]) reads its glyphs' outlines
    /// from. The view asks once per glyph, size and line position, when
    /// the line is first laid out, and keeps the answer with the layout.
    ///
    /// The default answers `None`, and such an underline is drawn whole.
    /// Without the `skip-ink` feature the view never asks.
    /// A shaper whose glyphs name themselves ([`GlyphDetail::Identified`])
    /// and whose text system was handed the face's bytes answers it from
    /// those bytes ([`crate::view::fonts::FontRegistry::find`]).
    fn face(&self, font: &FontDescriptor) -> Option<FaceMatch> {
        let _ = font;
        None
    }

    /// A number that changes whenever lines this shaper handed out
    /// earlier can no longer be painted.
    ///
    /// The layout keeps a block's shaped line for the life of the block
    /// and drops it only for reasons of its own — the document, the
    /// width, the typography, the theme, the scale. A text stack can
    /// have reasons of its own too: an immediate mode framework rebuilds
    /// its glyph atlas when it fills up or when the renderer first
    /// reports the real maximum texture size, and every line made before
    /// that keeps coordinates into the atlas that is gone. It does not
    /// fail; it draws **nothing at all**, on a page that still has its
    /// quads, its selection and its caret. Change the number and the
    /// layout shapes everything again.
    ///
    /// The number is opaque and only ever compared with itself. It is
    /// read once per frame, so it must be cheap.
    ///
    /// # Why the default is the optimistic one
    ///
    /// [`glyph_detail`](Self::glyph_detail) has no default for the
    /// opposite reason, and the line between them is worth stating:
    /// **is the wrong answer silent?** A shaper that wrongly claims to
    /// name its glyphs produces output that looks like text — glyph 0
    /// of the reading face, in the right place — and no test catches it,
    /// so the question has to be asked of every implementor. A shaper
    /// that wrongly claims its lines never go stale produces a blank
    /// page on the frame it happens, which is the loudest symptom a
    /// renderer has and is seen by the first person who runs the front
    /// end. There is also no safe alternative: a default that changed
    /// every frame would be correct and would silently cost every other
    /// shaper a complete reshape per frame. So the default is "my lines
    /// never go stale", which is the truth for a shaper whose output is
    /// plain geometry, and a stack with an atlas overrides it.
    fn generation(&self) -> u64 {
        0
    }

    /// The vertical metrics of the family a block would be set in, at
    /// `font_size` and with the block's weight (`bold`) and family
    /// (`mono`).
    ///
    /// These are the metrics of a **family at a size**, not of any shaped
    /// text, so they are the answer for a block with nothing to measure:
    /// an empty paragraph, which every document has. Answer it from the
    /// text stack directly wherever the stack can be asked — every one
    /// can — because the default has to invent text to find out.
    ///
    /// The default shapes the letter `M` and reports what came back,
    /// which is what a front end with no such call writes for itself. It
    /// is one extra shaping pass per empty block and it cannot recurse:
    /// `M` is not empty, so a shaper that fills [`ShapedText::ascent`]
    /// from here for empty text never reaches this path again.
    fn line_metrics(&self, font_size: f32, bold: bool, mono: bool) -> LineMetrics {
        let shaped = self.shape(&ShapeRequest {
            text: "M",
            runs: &[StyledRun::plain(1)],
            font_size,
            line_height: font_size,
            bold,
            mono,
            ink: Color::rgb(0),
            marks: MarkColors::default(),
            wrap_width: f32::MAX,
            scale: 1.0,
            no_break: &[],
            direction: crate::model::TextDirection::Auto,
        });
        LineMetrics {
            ascent: shaped.ascent,
            descent: shaped.descent,
            cap_height: None,
        }
    }

    /// The advance of `text` in the font **a run would be shaped in**:
    /// the block's family and weight (`bold`, `mono`) with the run's own
    /// on top of them.
    ///
    /// What the no-break spaces an inline atom is shaped as are measured
    /// with: a sentinel inside a heading, a code block or a bold run is
    /// shaped in that font, so measuring the unit in the reading family
    /// at regular weight gave the wrong number of placeholders.
    ///
    /// The default ignores the style, which is right for a shaper whose
    /// every character is the same width ([`MonoShaper`]).
    fn measure_run_text(
        &self,
        text: &str,
        font_size: f32,
        run: &StyledRun,
        bold: bool,
        mono: bool,
    ) -> f32 {
        let _ = (run, bold, mono);
        self.shape_label(text, None, font_size, Color::rgb(0)).width
    }
}

impl std::fmt::Debug for dyn Shaper + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("dyn Shaper").finish_non_exhaustive()
    }
}

/// A monospace shaper for tests: every character is `advance` wide, plus
/// its run's [`StyledRun::letter_spacing`], and rows wrap after the last
/// space that fits (or mid-word when a word is wider
/// than the row). Its glyph box is [`MonoShaper::ASCENT_RATIO`] +
/// [`MonoShaper::DESCENT_RATIO`] of the font size (a 10 px font gives an
/// 8 + 2 = 10 px box, centered in the row).
#[derive(Clone, Copy, Debug)]
pub struct MonoShaper {
    /// Width of every character.
    pub advance: f32,
}

impl MonoShaper {
    /// Ascent as a fraction of the font size.
    pub const ASCENT_RATIO: f32 = 0.8;
    /// Descent as a fraction of the font size.
    pub const DESCENT_RATIO: f32 = 0.2;
    /// Cap height as a fraction of the font size.
    pub const CAP_HEIGHT_RATIO: f32 = 0.7;
}

impl Shaper for MonoShaper {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        let spacing_at = letter_spacing_by_byte(request);
        let mut out = ShapedLines::default();
        let placed = request
            .runs
            .iter()
            .any(|run| run.position != RunPosition::Baseline || run.small_caps.is_some());
        for HardLine {
            text: line,
            start_byte: line_start_byte,
            start_char: line_start_char,
            hard_break,
        } in hard_lines(request.text)
        {
            let chars: Vec<(usize, char)> = line.char_indices().collect();
            let scripts: Vec<Option<Script>> = if placed {
                chars
                    .iter()
                    .map(|(b, ch)| char_script(&run_at(request.runs, line_start_byte + b), *ch))
                    .collect()
            } else {
                Vec::new()
            };
            let advance = |i: usize| match scripts.get(i) {
                Some(Some(script)) => self.advance * script.scale,
                _ => self.advance,
            };
            let x_of: Vec<f32> = if placed {
                std::iter::once(0.0)
                    .chain((0..chars.len()).scan(0.0, |x, i| {
                        *x += advance(i);
                        Some(*x)
                    }))
                    .collect()
            } else {
                Vec::new()
            };
            let base_at = |i: usize| {
                if placed {
                    x_of[i]
                } else {
                    i as f32 * self.advance
                }
            };
            let mut spacing = vec![0.0f32; chars.len() + 1];
            for (i, (byte, _)) in chars.iter().enumerate() {
                spacing[i + 1] = spacing[i] + spacing_at(line_start_byte + byte);
            }
            let x_at = |i: usize| base_at(i) + spacing[i];
            let first_row = out.row;
            let mut row_starts: Vec<GlyphIndex> = Vec::new();
            let mut start = 0;
            loop {
                let fits = |end: usize| x_at(end) - x_at(start) <= request.wrap_width;
                let limit = (start + 1..=chars.len())
                    .take_while(|&end| fits(end))
                    .last()
                    .unwrap_or(start + 1)
                    .min(chars.len());
                let mut end = if limit == chars.len() {
                    chars.len()
                } else {
                    let allowed = |i: usize| {
                        if i <= start || i >= chars.len() {
                            return false;
                        }
                        glue_break_allowed(
                            request.no_break,
                            line_start_byte + chars[i].0,
                            chars[i - 1].1 == ' ',
                        )
                    };
                    (start + 1..=limit)
                        .rev()
                        .find(|&i| chars[i - 1].1 == ' ' && allowed(i))
                        .or_else(|| (start + 1..=limit).rev().find(|&i| allowed(i)))
                        .or_else(|| (limit + 1..chars.len()).find(|&i| allowed(i)))
                        .unwrap_or(chars.len())
                };
                if end <= start {
                    end = (start + 1).min(chars.len());
                }
                let byte_start = chars.get(start).map(|c| c.0).unwrap_or(line.len());
                let byte_end = chars.get(end).map(|c| c.0).unwrap_or(line.len());
                let xs: Vec<f32> = (start..=end).map(|i| x_at(i) - x_at(start)).collect();
                let last = end == chars.len();
                out.fragments.push(LineFragment {
                    byte_range: line_start_byte + byte_start..line_start_byte + byte_end,
                    char_range: line_start_char + start..line_start_char + end,
                    xs,
                    row: out.row,
                    hard_break: hard_break && last,
                });
                out.row += 1;
                if last {
                    break;
                }
                start = end;
                row_starts.push(GlyphIndex {
                    run: 0,
                    glyph: start,
                });
            }
            let order: Vec<(usize, f32)> = if request.direction == crate::model::TextDirection::Rtl
            {
                let mut bounds: Vec<usize> = row_starts.iter().map(|at| at.glyph).collect();
                bounds.insert(0, 0);
                bounds.push(chars.len());
                bounds
                    .windows(2)
                    .flat_map(|pair| {
                        let (s, e) = (pair[0], pair[1]);
                        (s..e)
                            .rev()
                            .map(move |c| (c, x_at(s) + x_at(e) - x_at(c + 1)))
                    })
                    .collect()
            } else {
                (0..chars.len()).map(|c| (c, x_at(c))).collect()
            };
            let scripts: Vec<Option<Script>> = if scripts.is_empty() {
                scripts
            } else {
                order.iter().map(|&(c, _)| scripts[c]).collect()
            };
            let runs = mono_runs(&scripts, request.font_size);
            let line_glyphs = MonoLine {
                font_size: request.font_size,
                glyphs: order.iter().map(|&(c, x)| (chars[c].0, x)).collect(),
                row_starts: Vec::new(),
                runs,
            };
            let row_starts = row_starts
                .iter()
                .map(|at| line_glyphs.index_of(at.glyph))
                .collect();
            out.paint(
                PaintGlyphs::new(Rc::new(MonoLine {
                    row_starts,
                    ..line_glyphs
                })),
                first_row,
                line_start_byte,
            );
        }
        out.finish(
            || self.line_metrics(request.font_size, request.bold, request.mono),
            Vec::new(),
        )
    }

    /// The three ratios, which are the same whatever is shaped and
    /// whatever family is asked for.
    fn line_metrics(&self, font_size: f32, _bold: bool, _mono: bool) -> LineMetrics {
        LineMetrics {
            ascent: font_size * Self::ASCENT_RATIO,
            descent: font_size * Self::DESCENT_RATIO,
            cap_height: Some(font_size * Self::CAP_HEIGHT_RATIO),
        }
    }

    fn shape_label(
        &self,
        text: &str,
        _family: Option<&str>,
        _font_size: f32,
        _color: Color,
    ) -> ShapedMarker {
        ShapedMarker {
            width: text.chars().count() as f32 * self.advance,
            line: None,
        }
    }

    /// Synthetic: one glyph per character, id 0, no face
    /// ([`ShapedText::fonts`] is empty). Positions are all it has.
    fn glyph_detail(&self) -> GlyphDetail {
        GlyphDetail::PositionsOnly
    }
}

fn letter_spacing_by_byte<'a>(request: &ShapeRequest<'a>) -> impl Fn(usize) -> f32 + 'a {
    let mut ends: Vec<(usize, f32)> = Vec::with_capacity(request.runs.len());
    let mut at = 0;
    for run in request.runs {
        at += run.len;
        ends.push((at, run.letter_spacing));
    }
    move |byte| {
        let i = ends.partition_point(|(end, _)| *end <= byte);
        ends.get(i).map_or(0.0, |(_, spacing)| *spacing)
    }
}

fn run_at(runs: &[StyledRun], byte: usize) -> StyledRun {
    let mut at = 0;
    for run in runs {
        at += run.len;
        if byte < at {
            return *run;
        }
    }
    StyledRun::default()
}

fn char_script(run: &StyledRun, ch: char) -> Option<Script> {
    let script = run.position.script();
    let small = run.small_caps.filter(|_| ch.is_lowercase());
    match (script, small) {
        (None, None) => None,
        (script, small) => {
            let (scale, shift) = script.map_or((1.0, 0.0), |s| (s.scale, s.shift));
            Some(Script {
                scale: scale * small.unwrap_or(1.0),
                shift,
            })
        }
    }
}

fn mono_runs(scripts: &[Option<Script>], font_size: f32) -> Vec<(usize, f32, f32)> {
    if scripts.iter().all(Option::is_none) {
        return Vec::new();
    }
    let place = |script: Option<Script>| match script {
        Some(script) => (script.size(font_size), -script.rise(font_size)),
        None => (font_size, 0.0),
    };
    let mut runs: Vec<(usize, f32, f32)> = Vec::new();
    for (i, script) in scripts.iter().enumerate() {
        let (size, y) = place(*script);
        if runs.last().is_none_or(|run| run.1 != size || run.2 != y) {
            runs.push((i, size, y));
        }
    }
    runs
}

/// How many rows of a shaped block end inside a range that
/// [`ShapeRequest::no_break`] asked to be kept whole.
///
/// Neutral: it reads only the fragments a shaper handed back, so it
/// answers for any shaper over any text stack, and the layout calls it
/// once per block it shapes. Zero is the contract being kept; anything
/// else is one inline atom's chip drawn in two pieces per count, and the
/// layout adds it to [`crate::adapter::front_end::FrameStats::no_break_violations`] so
/// a front end can see the defect without a golden image.
///
/// `spans` are in the coordinates the block was **shaped** in (a block
/// holding inline atoms is shaped from a substituted string), in
/// increasing order and non-overlapping, exactly as they were passed to
/// the shaper. A row ending at either edge of a span is not a violation:
/// the rule is that nothing ends *inside* one.
pub fn no_break_violations(shaped: &ShapedText, spans: &[Range<usize>]) -> usize {
    if spans.is_empty() {
        return 0;
    }
    shaped
        .fragments
        .iter()
        .filter(|fragment| {
            let end = fragment.byte_range.end;
            let at = spans.partition_point(|span| span.end <= end);
            spans
                .get(at)
                .is_some_and(|span| end > span.start && end < span.end)
        })
        .count()
}

/// Whether a row that **begins** at `byte` cuts one of the ranges
/// [`ShapeRequest::no_break`] asked to be kept whole — so whether the
/// shaper has to join it onto the row before it.
///
/// This is the one decision every shaper needs, in the form every shaper
/// has it in: a text stack hands back rows, and the row's first glyph
/// says where it starts. A row starting *at* either edge of a range is an
/// ordinary wrap beside the atom and is left alone; only strictly inside
/// is a cut.
///
/// `spans` are the ranges in the same byte coordinates as `byte` — one
/// paragraph line's own, from [`line_no_break_ranges`], for a shaper that
/// shapes a line at a time. They must be in increasing order and must not
/// overlap, which is what [`ShapeRequest::no_break`] promises.
pub fn splits_no_break(byte: usize, spans: &[Range<usize>]) -> bool {
    let at = spans.partition_point(|span| span.end <= byte);
    spans
        .get(at)
        .is_some_and(|span| byte > span.start && byte < span.end)
}

/// The ranges of [`ShapeRequest::no_break`] that fall in one paragraph
/// line, in that line's own byte coordinates.
///
/// A block's text is shaped one paragraph line at a time (see
/// [`PaintLine`]), and a range is a run of glue standing in for one
/// inline atom, so it never spans a `\n` and lands in exactly one line.
/// The result keeps the order and the non-overlap
/// [`splits_no_break`] relies on.
pub fn line_no_break_ranges(
    no_break: &[Range<usize>],
    line_start_byte: usize,
    line_len: usize,
) -> Vec<Range<usize>> {
    if no_break.is_empty() {
        return Vec::new();
    }
    no_break
        .iter()
        .filter(|range| range.start >= line_start_byte && range.end <= line_start_byte + line_len)
        .map(|range| range.start - line_start_byte..range.end - line_start_byte)
        .collect()
}

/// One paragraph line of a request's text, between hard breaks (`\n`),
/// as a shaper shapes it on its own.
#[derive(Clone, Copy, Debug)]
pub struct HardLine<'t> {
    /// The line's text, without its `\n`.
    pub text: &'t str,
    /// Where the line starts in the request's text, in bytes.
    pub start_byte: usize,
    /// Where the line starts in the request's text, in characters.
    pub start_char: usize,
    /// True when a `\n` ends the line (every line but the last).
    pub hard_break: bool,
}

impl HardLine<'_> {
    /// `range`, in the request's bytes, clipped to this line and made
    /// relative to its start; `None` when the two do not overlap.
    pub fn clip(&self, range: &Range<usize>) -> Option<Range<usize>> {
        let start = range.start.max(self.start_byte);
        let end = range.end.min(self.start_byte + self.text.len());
        (start < end).then(|| start - self.start_byte..end - self.start_byte)
    }

    /// The request's no-break ranges in this line ([`line_no_break_ranges`]).
    pub fn no_break(&self, no_break: &[Range<usize>]) -> Vec<Range<usize>> {
        line_no_break_ranges(no_break, self.start_byte, self.text.len())
    }
}

/// The paragraph lines of `text`, split at every `\n`: always at least
/// one, an empty line for empty text.
pub fn hard_lines(text: &str) -> impl Iterator<Item = HardLine<'_>> {
    let last = text.matches('\n').count();
    let (mut start_byte, mut start_char) = (0, 0);
    text.split('\n').enumerate().map(move |(i, line)| {
        let out = HardLine {
            text: line,
            start_byte,
            start_char,
            hard_break: i < last,
        };
        start_byte += line.len() + 1;
        start_char += line.chars().count() + 1;
        out
    })
}

/// What a shaper gathers while it shapes a request line by line: the
/// fragments and the paint lines, the row the next fragment goes on, and
/// the tallest ascent and descent seen.
#[derive(Debug, Default)]
pub struct ShapedLines {
    /// The fragments so far, one per visual row.
    pub fragments: Vec<LineFragment>,
    /// The row the next fragment is on.
    pub row: usize,
    paint: Vec<PaintLine>,
    ascent: f32,
    descent: f32,
}

impl ShapedLines {
    /// Raises the text's ascent and descent to at least these.
    pub fn reach(&mut self, ascent: f32, descent: f32) {
        self.ascent = self.ascent.max(ascent);
        self.descent = self.descent.max(descent);
    }

    /// Records the glyphs of the paragraph line starting at `start_byte`,
    /// whose fragments run from `first_row` to [`ShapedLines::row`].
    pub fn paint(&mut self, line: PaintGlyphs, first_row: usize, start_byte: usize) {
        self.paint.push(PaintLine {
            line,
            row: first_row,
            rows: self.row - first_row,
            start_byte,
        });
    }

    /// The shaped text, its ascent and descent from `metrics` when no
    /// line reached any (nothing was shaped).
    pub fn finish(self, metrics: impl FnOnce() -> LineMetrics, fonts: Vec<FontFace>) -> ShapedText {
        let (ascent, descent) = if self.ascent == 0.0 && self.descent == 0.0 {
            let metrics = metrics();
            (metrics.ascent, metrics.descent)
        } else {
            (self.ascent, self.descent)
        };
        ShapedText {
            fragments: self.fragments,
            paint: self.paint,
            ascent,
            descent,
            fonts,
        }
    }
}

/// The mark put before a right-to-left line that holds no strong
/// right-to-left character, so a shaper that finds a paragraph's
/// direction from its text sets it right to left.
pub const RTL_MARK: char = '\u{200F}';

/// True when a line of `text` set in `direction` needs [`RTL_MARK`]: it is
/// right to left, not empty, and nothing in it says so.
pub fn needs_rtl_mark(direction: crate::model::TextDirection, text: &str) -> bool {
    direction == crate::model::TextDirection::Rtl
        && !text.is_empty()
        && !text.chars().any(|c| {
            matches!(
                unicode_bidi::bidi_class(c),
                unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
            )
        })
}

/// True for a character a shaper draws from a color emoji face, as far as
/// its code point tells: the emoji and symbol blocks, and the emoji
/// presentation selector.
pub fn is_emoji(c: char) -> bool {
    matches!(u32::from(c),
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F)
}

/// The byte each row of a wrapped line starts at, from the first byte
/// each row's glyphs hold (`firsts`, one per row): the first row starts
/// at 0, and no row starts before the one above it. Never empty.
pub fn rising_row_starts(firsts: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut starts = vec![0];
    for first in firsts.into_iter().skip(1) {
        let last = starts.last().copied().unwrap_or(0);
        starts.push(first.max(last));
    }
    starts
}

fn glue_break_allowed(spans: &[Range<usize>], byte: usize, prev_is_space: bool) -> bool {
    let at = spans.partition_point(|span| span.end < byte);
    let Some(span) = spans.get(at) else {
        return true;
    };
    if span.is_empty() {
        return true;
    }
    if byte == span.end || (byte > span.start && byte < span.end) {
        return false;
    }
    byte != span.start || prev_is_space
}

/// One shaped paragraph line as [`line_fragments`] reads it, in terms no
/// shaper's own types appear in: what the line says, where its glyphs sit,
/// how wide it is unwrapped, and where it wraps.
#[derive(Debug)]
pub struct LineShape<'a> {
    /// The line's text.
    pub text: &'a str,
    /// `(byte index within the line, x from the line's left edge)` per
    /// glyph, in whatever order the shaper stores them.
    pub glyphs: Vec<(usize, f32)>,
    /// The line's width unwrapped.
    pub width: f32,
    /// The byte index of the glyph each wrap boundary names, in the
    /// shaper's order. A text stack that stores a right-to-left run's
    /// glyphs in visual order (CoreText, so GPUI on macOS) names them in
    /// descending byte order; [`wrap_row_starts`] sorts them.
    pub boundaries: Vec<usize>,
}

/// Split one shaped line into rows with per-character positions, knowing
/// nothing of the shaper that made it.
///
/// Glyph positions are read in ascending byte order (left-to-right text).
/// A character without a glyph of its own (the `i` of an `fi` ligature, a
/// combining mark) gets a position interpolated between the neighboring
/// glyphs, so every character keeps a distinct caret slot inside the
/// cluster, as CoreText's caret offsets do.
///
/// # Right-to-left text
///
/// A line whose glyphs do not sit in byte order (right-to-left or
/// mixed-direction text, which a text stack hands back in visual order) is
/// given positions from each glyph's **advance**, accumulated in logical
/// order, which is what [`LineFragment::xs`] holds: the layout orders the
/// row itself. Its rows are the wrap boundaries sorted into logical order.
/// Nothing about the input can make this panic: glyphs past the end of the
/// text are ignored and a position that is not finite counts as no
/// advance.
pub fn line_fragments(
    line: LineShape<'_>,
    line_start_byte: usize,
    line_start_char: usize,
    row: &mut usize,
    hard_break: bool,
) -> Vec<LineFragment> {
    let LineShape {
        text,
        glyphs,
        width,
        boundaries,
    } = line;
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    let char_bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    let chars = char_bytes.len() - 1;
    let glyphs: Vec<(usize, f32)> = glyphs
        .into_iter()
        .filter(|(b, _)| *b < text.len())
        .map(|(b, x)| (char_bytes.partition_point(|&cb| cb <= b) - 1, x))
        .collect();
    let line_xs = if in_logical_order(&glyphs) {
        logical_xs(&glyphs, chars, width)
    } else {
        advance_xs(&glyphs, chars, width)
    };

    let byte_to_char = |b: usize| char_bytes.partition_point(|&cb| cb < b);
    let starts = wrap_row_starts(boundaries.into_iter().map(byte_to_char), chars);

    let mut fragments = Vec::new();
    let mut ends: Vec<usize> = starts[1..].to_vec();
    ends.push(chars);
    for (cs, ce) in starts.iter().copied().zip(ends) {
        let x0 = line_xs[cs];
        let xs: Vec<f32> = line_xs[cs..=ce].iter().map(|x| x - x0).collect();
        fragments.push(LineFragment {
            byte_range: line_start_byte + char_bytes[cs]..line_start_byte + char_bytes[ce],
            char_range: line_start_char + cs..line_start_char + ce,
            xs,
            row: *row,
            hard_break: hard_break && ce == chars,
        });
        *row += 1;
    }
    fragments
}

const ORDER_SLACK: f32 = 0.5;

#[allow(dead_code, reason = "the GPUI shaper calls it")]
pub(crate) fn out_of_order(text: &str, glyphs: &[(usize, f32)]) -> bool {
    let char_bytes: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let glyphs: Vec<(usize, f32)> = glyphs
        .iter()
        .filter(|(b, _)| *b < text.len())
        .map(|&(b, x)| (char_bytes.partition_point(|&cb| cb <= b) - 1, x))
        .collect();
    !in_logical_order(&glyphs)
}

#[allow(dead_code, reason = "the GPUI shaper calls it")]
pub(crate) fn logical_row_starts(
    text: &str,
    glyphs: &[(usize, f32)],
    width: f32,
    wrap_width: f32,
    (no_break, breaks): (&[Range<usize>], Option<&[usize]>),
) -> Vec<usize> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let count = chars.len();
    let char_bytes: Vec<usize> = chars.iter().map(|(b, _)| *b).collect();
    let glyphs: Vec<(usize, f32)> = glyphs
        .iter()
        .filter(|(b, _)| *b < text.len())
        .map(|&(b, x)| (char_bytes.partition_point(|&cb| cb <= b) - 1, x))
        .collect();
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    let xs = advance_xs(&glyphs, count, width);
    let breaking = |c: char| c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}');
    let opens = |i: usize| {
        i > 0
            && i < count
            && match breaks {
                Some(breaks) => breaks.binary_search(&chars[i].0).is_ok(),
                None => breaking(chars[i - 1].1) && !breaking(chars[i].1),
            }
            && !splits_no_break(chars[i].0, no_break)
    };
    let ink_end = |start: usize, end: usize| {
        let mut e = end;
        while e > start && breaking(chars[e - 1].1) {
            e -= 1;
        }
        xs[e] - xs[start]
    };
    let mut starts = Vec::new();
    let mut start = 0;
    while start < count {
        if ink_end(start, count) <= wrap_width {
            break;
        }
        let fitting = (start + 1..count)
            .rev()
            .find(|&i| opens(i) && ink_end(start, i) <= wrap_width);
        let next = fitting.or_else(|| {
            (start + 1..count)
                .take_while(|&i| xs[i] - xs[start] <= wrap_width)
                .filter(|&i| !splits_no_break(chars[i].0, no_break))
                .last()
                .or_else(|| (start + 1..count).find(|&i| opens(i)))
        });
        let Some(next) = next.filter(|&next| next > start) else {
            break;
        };
        starts.push(chars[next].0);
        start = next;
    }
    starts
}

fn in_logical_order(glyphs: &[(usize, f32)]) -> bool {
    let mut sorted: Vec<(usize, f32)> = glyphs.to_vec();
    sorted.sort_by_key(|(c, _)| *c);
    sorted
        .iter()
        .filter(|(_, x)| x.is_finite())
        .try_fold(f32::MIN, |max, &(_, x)| {
            (x >= max - ORDER_SLACK).then_some(max.max(x))
        })
        .is_some()
}

fn logical_xs(glyphs: &[(usize, f32)], chars: usize, width: f32) -> Vec<f32> {
    let mut line_xs: Vec<Option<f32>> = vec![None; chars + 1];
    for &(c, x) in glyphs {
        if line_xs[c].is_none() && x.is_finite() {
            line_xs[c] = Some(x);
        }
    }
    line_xs[chars] = Some(width);
    if line_xs[0].is_none() {
        line_xs[0] = Some(0.0);
    }
    let mut i = 0;
    while i < line_xs.len() {
        if line_xs[i].is_some() {
            i += 1;
            continue;
        }
        let prev = i - 1;
        let mut next = i;
        while line_xs[next].is_none() {
            next += 1;
        }
        let (x0, x1) = (line_xs[prev].unwrap_or(0.0), line_xs[next].unwrap_or(0.0));
        for (n, slot) in line_xs[prev + 1..next].iter_mut().enumerate() {
            *slot = Some(x0 + (x1 - x0) * (n + 1) as f32 / (next - prev) as f32);
        }
        i = next;
    }
    line_xs
        .into_iter()
        .scan(f32::MIN, |acc, x| {
            *acc = acc.max(x.unwrap_or(0.0));
            Some(*acc)
        })
        .collect()
}

fn advance_xs(glyphs: &[(usize, f32)], chars: usize, width: f32) -> Vec<f32> {
    let mut visual: Vec<(usize, f32)> = glyphs
        .iter()
        .map(|&(c, x)| (c, if x.is_finite() { x } else { 0.0 }))
        .collect();
    visual.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut advance = vec![0.0f32; chars];
    let mut has_glyph = vec![false; chars];
    for (k, &(c, x)) in visual.iter().enumerate() {
        let next = visual.get(k + 1).map_or(width, |g| g.1);
        advance[c] += (next - x).max(0.0);
        has_glyph[c] = true;
    }
    let mut xs = Vec::with_capacity(chars + 1);
    xs.push(0.0f32);
    let mut c = 0;
    while c < chars {
        let mut seen = has_glyph[c];
        let mut end = c + 1;
        while end < chars && !(seen && has_glyph[end]) {
            seen |= has_glyph[end];
            end += 1;
        }
        let total: f32 = advance[c..end].iter().sum();
        let share = total / (end - c) as f32;
        for _ in c..end {
            let last = *xs.last().unwrap_or(&0.0);
            xs.push(last + share);
        }
        c = end;
    }
    xs
}

/// The character index each row of a wrapped line starts at, from the
/// wrap boundaries the shaper reports (as character indices into a line of
/// `chars` characters), in whatever order it reports them.
///
/// A boundary at the line's first character has no row before it, one at
/// or past its last character has no row after it, and two boundaries at
/// the same character describe one break; none of those start a row, so
/// they are dropped. The result always begins with 0, is strictly
/// increasing, and its length is the number of rows --- and so the number
/// of fragments --- the line occupies.
pub fn wrap_row_starts(boundaries: impl IntoIterator<Item = usize>, chars: usize) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(boundaries.into_iter().filter(|c| *c > 0 && *c < chars));
    starts.sort_unstable();
    starts.dedup();
    starts
}
