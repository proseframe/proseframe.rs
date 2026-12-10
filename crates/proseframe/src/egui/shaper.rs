//! [`EguiShaper`]: `crate::extension::shaper::Shaper` over egui's own text
//! layout.
//!
//! # How the two models line up
//!
//! The editor asks for a block's text as **visual rows carrying one x per
//! code point** (`LineFragment`), plus the shaped lines behind
//! `ShapedLineData` so glyphs can be enumerated later without re-shaping.
//!
//! egui lays out a [`LayoutJob`] — text plus [`LayoutSection`]s, which are
//! the editor's styled runs — into a [`Galley`]: rows of glyphs, **one
//! glyph per `char`**, with x relative to the row. egui 0.36 shapes with
//! harfrust, so ligatures and marks are real; where a cluster has fewer
//! glyphs than characters it emits zero-width continuation glyphs so that
//! `row.glyphs.len()` is the row's character count. That invariant is what
//! makes this mapping cheap:
//!
//! | proseframe::view | egui |
//! |---|---|
//! | paint line (`PaintLine`) | one [`Galley`]: the text between two `\n` |
//! | row (`LineFragment`) | one [`egui::epaint::text::PlacedRow`] |
//! | `ShapedLineData` **run** | one `PlacedRow` as well |
//! | wrap boundary | `{ run: r, glyph: 0 }` for each row `r` after the first |
//!
//! Reading the trait's "run" as "row" costs nothing, exactly as it does
//! for the cosmic-text shaper: `crate::extension::glyphs::row_glyphs` walks
//! from `{run: r, glyph: 0}` to `{run: r+1, glyph: 0}`, which is one row,
//! and `glyph()` builds a `LineGlyph` out of egui's `Glyph` in place. No
//! glyph is copied at shaping time.
//!
//! # What egui cannot answer
//!
//! A [`Galley`] is a *rendering* artifact, not a shaping result: its
//! `Glyph` carries the `char`, the position, the advance and the atlas
//! rectangle, and **not the glyph id and not the face** the shaper
//! resolved (both are dropped after tessellation, and `section_index` is
//! deliberately invalidated). So `LineGlyph::id` is always `GlyphId(0)`
//! here and `LineGlyph::font` is the face the *request* named rather than
//! the one that drew it.
//!
//! # Right-to-left text
//!
//! epaint shapes each run of one face in the direction harfrust guesses
//! from its script, so a Hebrew or Arabic word comes back drawn right to
//! left: its glyphs in drawn order, last letter first. Its continuation
//! glyphs assume clusters ascend, so after every such word it adds
//! zero-width echoes of the word's later letters, and a letter's points or
//! dots come as extra zero-width glyphs carrying the letter's `char`. A
//! line with right-to-left letters is named in `name_by_runs`: each word is
//! matched from its last letter back, a letter's mark glyphs go with it,
//! its echoes name nothing, and a row starts at the lowest character it
//! holds. Each character's advance is then its glyph's.
//!
//! What it cannot do: where one face has both the letters and the spaces
//! between them, epaint shapes the whole line as one right-to-left run and
//! wraps it in drawn order, last words on the first row. That line is kept
//! on one row, wider than the column.
//!
//! # Where a row may not break
//!
//! `ShapeRequest::no_break` names the run of glue an inline atom is
//! shaped as: **no row may end inside it**, or the chip is drawn in two
//! pieces on two rows. egui offers no way to say so before the fact — it
//! picks its own break candidates, preferring whitespace and falling back
//! to the last character that fit — so this shaper repairs the rows after
//! the fact, in `join_rows`. A row that starts inside such a run
//! is appended to the row before it, glyphs and tessellated mesh alike
//! translated by the width already on that row, and the joined row runs
//! over the column, which is the one overflow an atom is allowed.
//!
//! It is rarely needed, because the placeholder is U+00A0 and epaint
//! excludes that character by name from the whitespace it would break at:
//! while the row holds any other candidate, egui breaks there of its own
//! accord. The repair is for the row that holds none — an atom after a
//! long unbroken word, or an atom wider than the column. `tests/egui/no_break.rs`
//! sweeps the column widths and `FrameStats::no_break_violations` is what
//! the layout counts if a shaper ever stops doing this. The repair can go
//! once epaint implements UAX #14's rule for glue (LB12: no break inside
//! a run of U+00A0); those tests hold the behavior either way.

use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use crate::view::Rect;
use crate::view::bullet::{BulletShape, DISC, DrawnBullet};
use crate::view::fonts::{FontDescriptor, FontWeight};
use crate::view::shaper::{
    FontFace, FontId, GlyphId, GlyphIndex, LineFragment, LineGlyph, LineMetrics, LineShape,
    MarkerInk, PaintGlyphs, PaintLine, RunPosition, ShapeRequest, ShapedLineData, ShapedMarker,
    ShapedText, Shaper, StyledRun, line_fragments, line_no_break_ranges, splits_no_break,
};
use crate::view::theme::Color as ViewColor;
use crate::view::typography::Typography;
use egui::epaint::text::{Galley, LayoutJob, LayoutSection, PlacedRow, TextWrapping};
use egui::text::ByteIndex;
use egui::{Align, Color32, FontFamily, Stroke, TextFormat};

use crate::egui::fonts;

#[cfg(feature = "internals")]
/// The five faces this shaper can set a run in. egui has no weight and no
/// slant, so each is a family of its own; the ids below are their indices
/// and never change, which is why this shaper needs no interner.
pub const FACE_COUNT: usize = 5;
pub(crate) const REGULAR: FontId = FontId(0);
pub(crate) const BOLD: FontId = FontId(1);
pub(crate) const ITALIC: FontId = FontId(2);
pub(crate) const BOLD_ITALIC: FontId = FontId(3);
pub(crate) const MONO: FontId = FontId(4);

const ATLAS_GENERATION: &str = "proseframe::egui::atlas_generation";

static NEXT_ATLAS_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Default)]
struct AtlasGeneration {
    probe: Weak<Galley>,
    generation: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Families {
    /// The reading face.
    pub regular: FontFamily,
    /// The bold cut.
    pub bold: FontFamily,
    /// The italic cut.
    pub italic: FontFamily,
    /// The bold italic cut.
    pub bold_italic: FontFamily,
    /// The face code is set in.
    pub mono: FontFamily,
}

impl Default for Families {
    fn default() -> Families {
        Families {
            regular: FontFamily::Name(fonts::READING.into()),
            bold: FontFamily::Name(fonts::READING_BOLD.into()),
            italic: FontFamily::Name(fonts::READING_ITALIC.into()),
            bold_italic: FontFamily::Name(fonts::READING_BOLD_ITALIC.into()),
            mono: FontFamily::Monospace,
        }
    }
}

impl Families {
    pub(crate) fn of(&self, id: FontId) -> FontFamily {
        match id {
            BOLD => self.bold.clone(),
            ITALIC => self.italic.clone(),
            BOLD_ITALIC => self.bold_italic.clone(),
            MONO => self.mono.clone(),
            _ => self.regular.clone(),
        }
    }

    pub(crate) fn faces(&self) -> Vec<FontFace> {
        let face = |id: FontId, bold: bool, italic: bool| FontFace {
            id,
            font: FontDescriptor {
                family: self.of(id).to_string(),
                weight: if bold {
                    FontWeight(700.0)
                } else {
                    FontWeight(400.0)
                },
                italic,
            },
        };
        vec![
            face(REGULAR, false, false),
            face(BOLD, true, false),
            face(ITALIC, false, true),
            face(BOLD_ITALIC, true, true),
            face(MONO, false, false),
        ]
    }
}

crate::model::pub_for_internals_item! {
    /// One shaped paragraph line: egui's galley, kept whole, with the two side
    /// arrays the neutral side needs and egui does not keep.
    ///
    /// This is what a renderer gets back from
    /// `PaintGlyphs::downcast::<EguiLine>()` — and because it is egui's own
    /// [`Galley`], the renderer can hand egui's tessellated row meshes
    /// straight back to egui, which is how the marks, the underlines and the
    /// strikethroughs draw themselves.
    #[derive(Debug)]
    pub struct EguiLine {
        /// egui's laid-out line.
        pub galley: Arc<Galley>,
        /// Font size the line was shaped at.
        pub font_size: f32,
        boundaries: Vec<GlyphIndex>,
        bytes: Vec<Vec<u32>>,
        faces: Vec<(u32, FontId)>,
    }
}

impl EguiLine {
    fn face_at(&self, byte: u32) -> FontId {
        let at = self.faces.partition_point(|(start, _)| *start <= byte);
        self.faces
            .get(at.saturating_sub(1))
            .map_or(REGULAR, |(_, id)| *id)
    }
}

impl ShapedLineData for EguiLine {
    fn font_size(&self) -> f32 {
        self.font_size
    }

    fn wrap_boundaries(&self) -> &[GlyphIndex] {
        &self.boundaries
    }

    fn runs(&self) -> usize {
        self.galley.rows.len()
    }

    fn run_len(&self, run: usize) -> usize {
        self.galley
            .rows
            .get(run)
            .map_or(0, |placed| placed.row.glyphs.len())
    }

    fn glyph(&self, at: GlyphIndex) -> Option<LineGlyph> {
        let placed = self.galley.rows.get(at.run)?;
        let glyph = placed.row.glyphs.get(at.glyph)?;
        let byte = *self.bytes.get(at.run)?.get(at.glyph)?;
        Some(LineGlyph {
            id: GlyphId(0),
            font: self.face_at(byte),
            x: glyph.pos.x,
            y: 0.0,
            byte_index: byte as usize,
            is_emoji: is_emoji(glyph.chr),
        })
    }
}

/// A shaper over egui's text layout: a handle on the context that owns the
/// fonts, and the typography that names which family a run is set in.
///
/// [`egui::Context`] is an `Arc` behind a lock, so this is cheap to clone
/// and cheap to rebuild — which is what lets it be made fresh every frame
/// with the theme's ink in it, the way `proseframe::gpui`'s shaper is.
/// `Shaper::shape` taking `&self` therefore costs nothing here: the
/// context is internally mutable and needs no `RefCell`.
#[derive(Debug, Clone)]
pub struct EguiShaper {
    ctx: egui::Context,
    pub(crate) families: Families,
    /// Family and mono family for the blocks this shaper sets.
    pub typography: Typography,
}

impl EguiShaper {
    /// A shaper over the fonts a context holds.
    pub fn new(ctx: egui::Context, typography: Typography) -> EguiShaper {
        EguiShaper {
            ctx,
            families: Families::default(),
            typography,
        }
    }

    /// The context the fonts live in.
    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    /// Which of the five faces a run is set in.
    pub fn face_of(&self, run: &StyledRun, block_bold: bool, block_mono: bool) -> FontId {
        if run.code || block_mono {
            return MONO;
        }
        match (run.bold || block_bold, run.italic) {
            (true, true) => BOLD_ITALIC,
            (true, false) => BOLD,
            (false, true) => ITALIC,
            (false, false) => REGULAR,
        }
    }

    /// The egui format one [`StyledRun`] is laid out with: the family,
    /// the size and the ink ([`StyledRun::ink`]: an extension's color,
    /// the link or code ink, or `color`).
    ///
    /// Not the underline and not the strikethrough, though egui would
    /// draw both from a [`Stroke`] on the format: this shaper answers
    /// `false` to [`Shaper::draws_decorations`], so the view emits the
    /// rules as quads of its own. egui measures them from the row's
    /// *font* box, which put the rule somewhere no other front end put
    /// it; one rule for every front end is worth more than the free
    /// ride.
    pub fn format(
        &self,
        run: &StyledRun,
        request: &ShapeRequest<'_>,
        color: ViewColor,
    ) -> TextFormat {
        let face = self.face_of(run, request.bold, request.mono);
        let ink = run.ink(face == MONO, color, request.marks);
        let size = if face == MONO && !request.mono {
            request.font_size * self.typography.code_size
        } else {
            request.font_size
        };
        let (size, valign) = match run.position {
            RunPosition::Baseline => (size, Align::TOP),
            RunPosition::Super(script) => (script.size(size), Align::TOP),
            RunPosition::Sub(script) => (script.size(size), Align::BOTTOM),
        };
        TextFormat {
            font_id: egui::FontId::new(size, self.families.of(face)),
            line_height: None,
            color: color32(ink),
            background: Color32::TRANSPARENT,
            underline: Stroke::NONE,
            strikethrough: Stroke::NONE,
            valign,
            ..TextFormat::default()
        }
    }

    fn layout(&self, text: String, sections: Vec<LayoutSection>, wrap_width: f32) -> Arc<Galley> {
        let job = LayoutJob {
            text,
            sections,
            wrap: TextWrapping {
                max_width: wrap_width,
                max_rows: usize::MAX,
                break_anywhere: false,
                overflow_character: None,
            },
            first_row_min_height: 0.0,
            break_on_newline: false,
            halign: Align::LEFT,
            justify: false,
            round_output_to_gui: false,
            keep_trailing_whitespace: true,
        };
        self.ctx.fonts_mut(|fonts| fonts.layout_job(job))
    }

    pub(crate) fn atlas_probe(&self) -> Arc<Galley> {
        let format = TextFormat {
            font_id: egui::FontId::new(18.0, self.families.regular.clone()),
            valign: Align::TOP,
            ..TextFormat::default()
        };
        self.layout(
            "M".to_owned(),
            vec![LayoutSection {
                leading_space: 0.0,
                byte_range: ByteIndex::ZERO..ByteIndex(1),
                format,
            }],
            f32::INFINITY,
        )
    }

    fn one_line(&self, text: &str, face: FontId, font_size: f32, color: ViewColor) -> EguiLine {
        let format = TextFormat {
            font_id: egui::FontId::new(font_size, self.families.of(face)),
            color: color32(color),
            valign: Align::TOP,
            ..TextFormat::default()
        };
        let sections = if text.is_empty() {
            Vec::new()
        } else {
            vec![LayoutSection {
                leading_space: 0.0,
                byte_range: ByteIndex::ZERO..ByteIndex(text.len()),
                format,
            }]
        };
        let galley = self.layout(text.to_owned(), sections, f32::INFINITY);
        let mut fragments = Vec::new();
        let mut row = 0;
        build_line(
            galley,
            (text, false),
            font_size,
            vec![(0, face)],
            0,
            0,
            &mut row,
            false,
            &[],
            &mut fragments,
        )
        .0
    }

    fn face_metrics(&self, font_size: f32, mono: bool) -> LineMetrics {
        let face = if mono { MONO } else { REGULAR };
        let line = self.one_line("M", face, font_size, ViewColor::rgb(0));
        let (ascent, descent) =
            metrics_of(&line.galley).unwrap_or((font_size * 0.8, font_size * 0.2));
        LineMetrics {
            ascent,
            descent,
            cap_height: None,
        }
    }
}

impl Shaper for EguiShaper {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        let mut spans: Vec<(Range<usize>, TextFormat, FontId, f32)> = Vec::new();
        let mut at = 0;
        for run in request.runs {
            let end = (at + run.len).min(request.text.len());
            if at < end {
                spans.push((
                    at..end,
                    self.format(run, request, request.ink),
                    self.face_of(run, request.bold, request.mono),
                    run.letter_spacing,
                ));
            }
            at = end;
        }
        if at < request.text.len() {
            let plain = StyledRun::default();
            spans.push((
                at..request.text.len(),
                self.format(&plain, request, request.ink),
                self.face_of(&plain, request.bold, request.mono),
                0.0,
            ));
        }

        let mut fragments = Vec::new();
        let mut paint = Vec::new();
        let mut ascent = 0.0f32;
        let mut descent = 0.0f32;
        let mut row = 0;
        let mut line_start_byte = 0;
        let mut line_start_char = 0;
        let lines: Vec<&str> = request.text.split('\n').collect();
        let line_count = lines.len();
        for (li, text) in lines.iter().enumerate() {
            let hard_break = li + 1 < line_count;
            let line_end = line_start_byte + text.len();
            let mut sections: Vec<LayoutSection> = Vec::new();
            let mut faces: Vec<(u32, FontId)> = Vec::new();
            let mut spacing_before = 0.0;
            for (range, format, face, spacing) in &spans {
                let end = range.end.min(line_end);
                if range.start.max(line_start_byte) >= end {
                    continue;
                }
                let start = sections
                    .last()
                    .map_or(0, |last: &LayoutSection| last.byte_range.end.0);
                let end = end - line_start_byte;
                if end <= start {
                    continue;
                }
                let first_end = text[start..end]
                    .chars()
                    .next()
                    .map_or(end, |ch| start + ch.len_utf8());
                if spacing_before != *spacing && first_end < end {
                    sections.push(LayoutSection {
                        leading_space: 0.0,
                        byte_range: ByteIndex(start)..ByteIndex(first_end),
                        format: TextFormat {
                            extra_letter_spacing: spacing_before,
                            ..format.clone()
                        },
                    });
                    faces.push((start as u32, *face));
                    sections.push(LayoutSection {
                        leading_space: 0.0,
                        byte_range: ByteIndex(first_end)..ByteIndex(end),
                        format: TextFormat {
                            extra_letter_spacing: *spacing,
                            ..format.clone()
                        },
                    });
                    faces.push((first_end as u32, *face));
                } else {
                    sections.push(LayoutSection {
                        leading_space: 0.0,
                        byte_range: ByteIndex(start)..ByteIndex(end),
                        format: TextFormat {
                            extra_letter_spacing: if first_end < end {
                                *spacing
                            } else {
                                spacing_before
                            },
                            ..format.clone()
                        },
                    });
                    faces.push((start as u32, *face));
                }
                spacing_before = *spacing;
            }
            if let Some(last) = sections.last_mut()
                && last.byte_range.end.0 != text.len()
            {
                last.byte_range.end = ByteIndex(text.len());
            }
            if sections.is_empty() && !text.is_empty() {
                let plain = StyledRun::default();
                sections.push(LayoutSection {
                    leading_space: 0.0,
                    byte_range: ByteIndex::ZERO..ByteIndex(text.len()),
                    format: self.format(&plain, request, request.ink),
                });
                faces.push((0, self.face_of(&plain, request.bold, request.mono)));
            }
            let galley = self.layout(text.to_string(), sections, request.wrap_width);
            let first_row = row;
            let (line, line_metrics) = build_line(
                galley,
                (text, request.direction == crate::model::TextDirection::Rtl),
                request.font_size,
                faces,
                line_start_byte,
                line_start_char,
                &mut row,
                hard_break,
                &line_no_break_ranges(request.no_break, line_start_byte, text.len()),
                &mut fragments,
            );
            if let Some((a, d)) = line_metrics {
                ascent = ascent.max(a);
                descent = descent.max(d);
            }
            paint.push(PaintLine {
                line: PaintGlyphs::new(Rc::new(line)),
                row: first_row,
                rows: row - first_row,
                start_byte: line_start_byte,
            });
            line_start_byte += text.len() + 1;
            line_start_char += text.chars().count() + 1;
        }
        if ascent == 0.0 && descent == 0.0 {
            let metrics = self.line_metrics(request.font_size, request.bold, request.mono);
            ascent = metrics.ascent;
            descent = metrics.descent;
        }
        ShapedText {
            fragments,
            paint,
            ascent,
            descent,
            fonts: self.families.faces(),
        }
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: ViewColor,
    ) -> ShapedMarker {
        let face = match family {
            Some(family) if family == self.typography.mono_family => MONO,
            _ => REGULAR,
        };
        if let Some(shape) = BulletShape::of_label(text) {
            let line = self.one_line(DISC, face, font_size, color);
            if let Some(bullet) = drawn_bullet(&line, shape, color) {
                return ShapedMarker {
                    width: line.galley.rect.width(),
                    line: Some(MarkerInk::new(Rc::new(bullet))),
                };
            }
        }
        let line = self.one_line(text, face, font_size, color);
        ShapedMarker {
            width: line.galley.rect.width(),
            line: Some(MarkerInk::new(Rc::new(line))),
        }
    }

    /// The view draws them. egui would tessellate an underline and a
    /// strikethrough into the row's mesh from the format, but it
    /// measures both from the row's *font* box rather than from the
    /// baseline the editor placed, so the rule landed somewhere no other
    /// front end put it. The layout emits them instead, from the same
    /// run, row and positions the inline code background comes from.
    fn draws_decorations(&self) -> bool {
        false
    }

    /// Every glyph of a galley row is four vertices of the row's mesh
    /// (`Glyph::first_vertex`), so one glyph is copied out of the mesh,
    /// moved and faded on its own: the widget's hooks do it while hiding
    /// and showing move the text.
    #[cfg(feature = "reflow")]
    fn paints_glyphs(&self) -> bool {
        true
    }

    /// egui has `Fonts::row_height` and an ascent on every glyph, but
    /// nothing that reports a face's ascent and descent on their own, so
    /// a letter is laid out to read them off — once here rather than
    /// once per empty block. The weight is not part of the question: the
    /// reading family's faces share their vertical metrics. No cap height:
    /// epaint reads the face's OS/2 table and keeps it to itself.
    fn line_metrics(&self, font_size: f32, _bold: bool, mono: bool) -> LineMetrics {
        self.face_metrics(font_size, mono)
    }

    /// Positions and nothing else: a [`Galley`] is what egui is about to
    /// draw, not what it shaped, so the glyph id and the face that drew
    /// each character are gone by the time this shaper can read them (see
    /// the module docs). An extension that cuts outlines asks this rather
    /// than trusting the `GlyphId(0)` it would otherwise get.
    fn glyph_detail(&self) -> crate::view::shaper::GlyphDetail {
        crate::view::shaper::GlyphDetail::PositionsOnly
    }

    /// A number for the memoized probe galley, which is the only thing
    /// egui offers that changes when the atlas is rebuilt: a new number
    /// each time the context lays out a new one.
    ///
    /// This is the shaper that the default answer of "my lines never go
    /// stale" is wrong for, and wrong in the loudest way: a galley made
    /// before a rebuild keeps texture coordinates into an atlas that is
    /// gone and draws nothing at all, on a page that still has its
    /// quads, its selection and its caret. egui rebuilds on its second
    /// pass, where the renderer first reports the real maximum texture
    /// size, and again whenever the atlas passes 80% full; the galley
    /// cache is keyed by the scale too, so a scale change also shows up
    /// here.
    ///
    /// The context keeps the galley it last saw and its number
    /// (`AtlasGeneration`); a different galley takes the next number of
    /// a process-wide count. So the number only goes up, and none comes
    /// back: not when egui allocates the new galley where the old one
    /// was (the old one's allocation is held for exactly that), not for
    /// a layout moved to another context, and not after the context's
    /// temporary data is cleared. It costs one memoized layout of `M`
    /// and one lookup in the context's data.
    fn generation(&self) -> u64 {
        let probe = self.atlas_probe();
        self.ctx.data_mut(|data| {
            let seen =
                data.get_temp_mut_or_default::<AtlasGeneration>(egui::Id::new(ATLAS_GENERATION));
            if !std::ptr::eq(seen.probe.as_ptr(), Arc::as_ptr(&probe)) {
                seen.probe = Arc::downgrade(&probe);
                seen.generation = NEXT_ATLAS_GENERATION.fetch_add(1, Ordering::Relaxed);
            }
            seen.generation
        })
    }

    fn measure_run_text(
        &self,
        text: &str,
        font_size: f32,
        run: &StyledRun,
        bold: bool,
        mono: bool,
    ) -> f32 {
        let face = self.face_of(run, bold, mono);
        let size = if face == MONO && !mono {
            font_size * self.typography.code_size
        } else {
            font_size
        };
        self.one_line(text, face, size, ViewColor::rgb(0))
            .galley
            .rect
            .width()
    }
}

fn metrics_of(galley: &Galley) -> Option<(f32, f32)> {
    let mut ascent = 0.0f32;
    let mut descent = 0.0f32;
    let mut any = false;
    for placed in &galley.rows {
        for glyph in &placed.row.glyphs {
            ascent = ascent.max(glyph.font_ascent);
            descent = descent.max(glyph.font_height - glyph.font_ascent);
            any = true;
        }
    }
    any.then_some((ascent, descent))
}

#[expect(
    clippy::too_many_arguments,
    reason = "a line, its place in the block and the row state it advances"
)]
fn build_line(
    galley: Arc<Galley>,
    (text, rtl): (&str, bool),
    font_size: f32,
    faces: Vec<(u32, FontId)>,
    line_start_byte: usize,
    line_start_char: usize,
    row: &mut usize,
    hard_break: bool,
    no_break: &[Range<usize>],
    fragments: &mut Vec<LineFragment>,
) -> (EguiLine, Option<(f32, f32)>) {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let bytes: Vec<Vec<u32>> = if rtl || text.chars().any(is_right_to_left) {
        name_by_runs(text, &chars, &galley)
    } else {
        name_forward(text, &chars, &galley)
    };

    let (galley, bytes) = join_rows(galley, bytes, no_break, text.len());

    let mut starts: Vec<usize> = Vec::with_capacity(galley.rows.len().max(1));
    for (i, row_bytes) in bytes.iter().enumerate() {
        let start = if i == 0 {
            0
        } else {
            row_bytes
                .iter()
                .min()
                .map_or_else(|| starts.last().copied().unwrap_or(0), |b| *b as usize)
        };
        starts.push(start.max(starts.last().copied().unwrap_or(0)));
    }
    if starts.is_empty() {
        starts.push(0);
    }

    let mut boundaries: Vec<GlyphIndex> = Vec::with_capacity(galley.rows.len().saturating_sub(1));
    let mut chars_before = 0;
    for (i, placed) in galley.rows.iter().enumerate() {
        let start = starts[i];
        let end = starts.get(i + 1).copied().unwrap_or(text.len());
        let row_text = text.get(start..end).unwrap_or("");
        let width = placed
            .row
            .glyphs
            .last()
            .map_or(placed.row.size.x, |g| placed.row.size.x.max(g.max_x()));
        let glyph_xs: Vec<(usize, f32)> = placed
            .row
            .glyphs
            .iter()
            .zip(&bytes[i])
            .filter(|(_, b)| (**b as usize) >= start && (**b as usize) < end)
            .map(|(g, b)| (*b as usize - start, g.pos.x))
            .collect();
        fragments.extend(line_fragments(
            LineShape {
                text: row_text,
                glyphs: glyph_xs,
                width,
                boundaries: Vec::new(),
            },
            line_start_byte + start,
            line_start_char + chars_before,
            row,
            hard_break && i + 1 == galley.rows.len(),
        ));
        chars_before += row_text.chars().count();
        if i > 0 {
            boundaries.push(GlyphIndex { run: i, glyph: 0 });
        }
    }
    if galley.rows.is_empty() {
        fragments.extend(line_fragments(
            LineShape {
                text: "",
                glyphs: Vec::new(),
                width: 0.0,
                boundaries: Vec::new(),
            },
            line_start_byte,
            line_start_char,
            row,
            hard_break,
        ));
    }

    let metrics = metrics_of(&galley);
    (
        EguiLine {
            galley,
            font_size,
            boundaries,
            bytes,
            faces,
        },
        metrics,
    )
}

fn name_forward(text: &str, chars: &[(usize, char)], galley: &Galley) -> Vec<Vec<u32>> {
    let mut at = 0usize;
    let mut bytes: Vec<Vec<u32>> = Vec::with_capacity(galley.rows.len());
    for placed in &galley.rows {
        let mut row_bytes: Vec<u32> = Vec::with_capacity(placed.row.glyphs.len());
        for glyph in &placed.row.glyphs {
            if chars.get(at).is_some_and(|(_, c)| *c != glyph.chr)
                && let Some(k) =
                    (at + 1..(at + 4).min(chars.len())).find(|&k| chars[k].1 == glyph.chr)
            {
                at = k;
            }
            row_bytes.push(chars.get(at).map_or(text.len(), |(b, _)| *b) as u32);
            at = (at + 1).min(chars.len());
        }
        bytes.push(row_bytes);
    }
    bytes
}

const LONGEST_REVERSED: usize = 1024;

fn name_by_runs(text: &str, chars: &[(usize, char)], galley: &Galley) -> Vec<Vec<u32>> {
    let glyphs: Vec<(char, bool)> = galley
        .rows
        .iter()
        .flat_map(|placed| {
            placed
                .row
                .glyphs
                .iter()
                .map(|glyph| (glyph.chr, glyph.advance_width > 0.0))
        })
        .collect();
    let mut reads_back = vec![false; chars.len() + 1];
    for k in (0..chars.len()).rev() {
        let c = chars[k].1;
        reads_back[k] = if c.is_alphabetic() {
            is_right_to_left(c)
        } else {
            reads_back[k + 1]
        };
    }
    let mut named: Vec<u32> = Vec::with_capacity(glyphs.len());
    let mut at = 0usize;
    while named.len() < glyphs.len() {
        let i = named.len();
        let room = chars.len().saturating_sub(at).min(LONGEST_REVERSED);
        let backward = reads_back[at]
            .then(|| {
                (2..=room)
                    .rev()
                    .find_map(|n| read_back(&glyphs[i..], &chars[at..at + n]).map(|read| (read, n)))
            })
            .flatten();
        if let Some(((names, first_cluster), n)) = backward {
            named.extend(names.iter().map(|&k| chars[at + k].0 as u32));
            let echoes = (first_cluster..n)
                .zip(i + names.len()..glyphs.len())
                .take_while(|&(k, g)| !glyphs[g].1 && glyphs[g].0 == chars[at + k].1)
                .count();
            named.extend((0..echoes).map(|_| text.len() as u32));
            at += n;
            continue;
        }
        let glyph = glyphs[i].0;
        if chars.get(at).is_some_and(|(_, c)| *c != glyph)
            && let Some(k) = (at + 1..(at + 4).min(chars.len())).find(|&k| chars[k].1 == glyph)
        {
            at = k;
        }
        named.push(chars.get(at).map_or(text.len(), |(b, _)| *b) as u32);
        at = (at + 1).min(chars.len());
    }
    let mut named = named.into_iter();
    galley
        .rows
        .iter()
        .map(|placed| named.by_ref().take(placed.row.glyphs.len()).collect())
        .collect()
}

fn read_back(glyphs: &[(char, bool)], run: &[(usize, char)]) -> Option<(Vec<usize>, usize)> {
    let marks = |c: char| unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::NSM;
    let mut names = Vec::new();
    let mut end = run.len();
    let mut first_cluster = 0;
    while end > 0 {
        let mut base = end;
        while base > 0 && marks(run[base - 1].1) {
            base -= 1;
        }
        let base = base.checked_sub(1)?;
        let g = names.len();
        let (chr, _) = *glyphs.get(g)?;
        let named = if chr == run[base].1 {
            base
        } else if base > 0
            && chr == run[base - 1].1
            && is_right_to_left(run[base - 1].1)
            && is_right_to_left(run[base].1)
        {
            base - 1
        } else {
            return None;
        };
        let size = glyphs[g..]
            .iter()
            .position(|&(c, inked)| c != chr || inked)
            .filter(|&k| glyphs[g + k].0 == chr)
            .map_or(1, |k| k + 1);
        names.extend(std::iter::repeat_n(named, size));
        first_cluster = size;
        end = named;
    }
    Some((names, first_cluster))
}

fn join_rows(
    galley: Arc<Galley>,
    bytes: Vec<Vec<u32>>,
    no_break: &[Range<usize>],
    text_len: usize,
) -> (Arc<Galley>, Vec<Vec<u32>>) {
    let mut reached: Option<u32> = None;
    let joins: Vec<bool> = bytes
        .iter()
        .enumerate()
        .map(|(row, row_bytes)| {
            let Some(&first) = row_bytes.iter().min() else {
                return false;
            };
            let stalls = reached.is_some_and(|r| first <= r) || first as usize >= text_len;
            reached = Some(reached.map_or(first, |r| r.max(first)));
            row > 0 && (stalls || splits_no_break(first as usize, no_break))
        })
        .collect();
    let cuts = |row: usize| joins.get(row).copied().unwrap_or(false);
    if galley.rows.len() < 2 || !(1..galley.rows.len()).any(cuts) {
        return (galley, bytes);
    }
    let mut rows: Vec<PlacedRow> = Vec::with_capacity(galley.rows.len());
    let mut joined: Vec<Vec<u32>> = Vec::with_capacity(bytes.len());
    for (i, placed) in galley.rows.iter().enumerate() {
        match rows.last_mut() {
            Some(previous) if cuts(i) => {
                append_row(previous, placed);
                if let Some(last) = joined.last_mut() {
                    last.extend_from_slice(&bytes[i]);
                }
            }
            _ => {
                rows.push(placed.clone());
                joined.push(bytes[i].clone());
            }
        }
    }
    let mut top = 0.0;
    let mut mesh_bounds = egui::Rect::NOTHING;
    for placed in &mut rows {
        placed.pos.y = top;
        top += placed.row.size.y;
        mesh_bounds = mesh_bounds.union(
            placed
                .row
                .visuals
                .mesh_bounds
                .translate(placed.pos.to_vec2()),
        );
    }
    let mut galley = (*galley).clone();
    galley.rect = egui::Rect::from_min_size(
        egui::pos2(0.0, 0.0),
        egui::vec2(rows.iter().map(|r| r.row.size.x).fold(0.0, f32::max), top),
    );
    galley.mesh_bounds = mesh_bounds;
    galley.rows = rows;
    (Arc::new(galley), joined)
}

fn append_row(into: &mut PlacedRow, row: &PlacedRow) {
    let merged = Arc::make_mut(&mut into.row);
    let dx = merged
        .glyphs
        .last()
        .map_or(merged.size.x, egui::epaint::text::Glyph::max_x);
    let shift = egui::vec2(dx, 0.0);
    merged.glyphs.extend(row.row.glyphs.iter().map(|glyph| {
        let mut glyph = *glyph;
        glyph.pos.x += dx;
        glyph
    }));
    let vertices_before = merged.visuals.mesh.vertices.len();
    let mut mesh = row.row.visuals.mesh.clone();
    mesh.translate(shift);
    merged.visuals.mesh.append(mesh);
    merged.visuals.mesh_bounds = merged
        .visuals
        .mesh_bounds
        .union(row.row.visuals.mesh_bounds.translate(shift));
    merged.visuals.glyph_vertex_range = merged.visuals.glyph_vertex_range.start
        ..vertices_before + row.row.visuals.glyph_vertex_range.end;
    merged.size = egui::vec2(dx + row.row.size.x, merged.size.y.max(row.row.size.y));
    into.ends_with_newline = row.ends_with_newline;
}

crate::model::pub_for_internals_item! {
    /// An `proseframe::view` color as egui's.
    pub fn color32(color: ViewColor) -> Color32 {
        #[expect(clippy::cast_sign_loss, reason = "clamped to be non-negative first")]
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color32::from_rgba_unmultiplied(byte(color.r), byte(color.g), byte(color.b), byte(color.a))
    }
}

fn is_right_to_left(c: char) -> bool {
    matches!(u32::from(c),
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

fn is_emoji(chr: char) -> bool {
    matches!(u32::from(chr),
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0xFE0F)
}

fn drawn_bullet(line: &EguiLine, shape: BulletShape, color: ViewColor) -> Option<DrawnBullet> {
    let placed = line.galley.rows.first()?;
    let glyph = placed.row.glyphs.first()?;
    let size = glyph.uv_rect.size;
    if !(size.x > 0.0 && size.y > 0.0) {
        return None;
    }
    let ascent = glyph.font_ascent;
    let left = placed.pos.x + glyph.pos.x + glyph.uv_rect.offset.x;
    let top = ascent + glyph.uv_rect.offset.y;
    Some(DrawnBullet {
        shape,
        disc: Rect::new(left, top, size.x, size.y),
        glyph_box: glyph.font_height,
        color,
    })
}
