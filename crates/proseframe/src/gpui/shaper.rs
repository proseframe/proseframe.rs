//! The GPUI half of the shaper: the [`Shaper`] implementation that runs on
//! a window's text system, and the shaped line it hands back.
//!
//! Everything that does not need a window --- the trait, the request and
//! result types, [`MonoShaper`](crate::view::MonoShaper), the UAX #14
//! helpers, [`wrap_row_starts`](crate::adapter::front_end::shaper::wrap_row_starts) and the neutral half of the row split
//! ([`line_fragments`]) --- lives in [`crate::extension::shaper`], which names
//! no GPUI type.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Font, FontFeatures, Hsla, LineLayout, Pixels, ShapedGlyphs, SharedString, TextRun, Window,
    WindowTextSystem, WrapBoundary, WrappedLine, WrappedLineLayout, font, px,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::gpui::compat::{scaled_run, set_run_size, spaced, text_run};
use crate::gpui::convert::{font_descriptor, font_id, glyph_id, hsla};
use crate::gpui::fonts::text_font;
use crate::view::Rect;
use crate::view::bullet::{BulletShape, DISC, DrawnBullet};
use crate::view::shaper::{
    FontFace, GlyphDetail, GlyphIndex, LineFragment, LineGlyph, LineMetrics, LineShape, MarkerInk,
    PaintGlyphs, PaintLine, RunPosition, ShapeRequest, ShapedLineData, ShapedMarker, ShapedText,
    Shaper, StyledRun, line_fragments, line_no_break_ranges, splits_no_break,
};
use crate::view::theme::Color;
use crate::view::theme::MarkColors;
use crate::view::typography::Typography;

/// GPUI's shaped, wrapped line: the one thing that paints. The wrapper
/// exists so the neutral side can enumerate the glyphs and the
/// [`EditorView`](crate::gpui::EditorView) can take the line back out to
/// paint it
/// ([`PaintGlyphs::downcast`](crate::extension::shaper::PaintGlyphs::downcast)).
#[derive(Debug)]
pub struct GpuiLine {
    line: WrappedLine,
    boundaries: Vec<GlyphIndex>,
    marked: usize,
}

impl GpuiLine {
    /// Wrap a shaped line, copying its wrap boundaries (one per visual
    /// row, so the copy is a handful of words) into the neutral shape.
    pub fn new(line: WrappedLine) -> GpuiLine {
        let boundaries = line
            .wrap_boundaries()
            .iter()
            .map(|b| GlyphIndex {
                run: b.run_ix,
                glyph: b.glyph_ix,
            })
            .collect();
        GpuiLine {
            line,
            boundaries,
            marked: 0,
        }
    }

    fn marked(mut line: WrappedLine) -> GpuiLine {
        let shaped = &line.unwrapped_layout;
        let mut runs = shaped.runs.clone();
        for run in &mut runs {
            let glyphs = std::mem::take(&mut run.glyphs).into_vec();
            run.glyphs = ShapedGlyphs::from_vec(
                glyphs
                    .into_iter()
                    .filter(|glyph| glyph.index >= RTL_MARK.len_utf8())
                    .collect(),
            );
        }
        runs.retain(|run| !run.glyphs.is_empty());
        let layout = LineLayout {
            font_size: shaped.font_size,
            width: shaped.width,
            ascent: shaped.ascent,
            descent: shaped.descent,
            runs,
            len: shaped.len,
        };
        let wrap_width = line.wrap_width;
        *std::ops::DerefMut::deref_mut(&mut line) = Arc::new(WrappedLineLayout {
            unwrapped_layout: Arc::new(layout),
            wrap_boundaries: Default::default(),
            wrap_width,
        });
        GpuiLine {
            line,
            boundaries: Vec::new(),
            marked: RTL_MARK.len_utf8(),
        }
    }

    /// The line itself, to paint.
    pub fn line(&self) -> &WrappedLine {
        &self.line
    }
}

impl ShapedLineData for GpuiLine {
    fn font_size(&self) -> f32 {
        f32::from(self.line.font_size())
    }

    fn run_font_size(&self, run: usize) -> f32 {
        let line = self.line.font_size();
        let size = self
            .line
            .runs()
            .get(run)
            .and_then(crate::gpui::compat::run_size)
            .unwrap_or(line);
        f32::from(size)
    }

    fn wrap_boundaries(&self) -> &[GlyphIndex] {
        &self.boundaries
    }

    fn runs(&self) -> usize {
        self.line.runs().len()
    }

    fn run_len(&self, run: usize) -> usize {
        self.line.runs().get(run).map_or(0, |r| r.glyphs.len())
    }

    fn glyph(&self, at: GlyphIndex) -> Option<LineGlyph> {
        let run = self.line.runs().get(at.run)?;
        let glyph = run.glyphs.get(at.glyph)?;
        Some(LineGlyph {
            id: glyph_id(glyph.id),
            font: font_id(run.font_id),
            x: f32::from(glyph.position.x),
            y: f32::from(glyph.position.y),
            byte_index: glyph.index - self.marked,
            is_emoji: glyph.is_emoji,
        })
    }
}

/// The real shaper: GPUI's text system with the configured typography.
///
/// It holds no ink. The base text color arrives with the text
/// ([`ShapeRequest::ink`]) and a label's with the label
/// ([`Shaper::shape_label`]), because the theme is the frame's and this
/// struct is rebuilt from the window every frame anyway.
pub struct GpuiShaper<'a> {
    /// The window whose text system shapes the text.
    pub window: &'a Window,
    /// Family and bold family.
    pub typography: Typography,
}

impl std::fmt::Debug for GpuiShaper<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuiShaper")
            .field("typography", &self.typography)
            .finish_non_exhaustive()
    }
}

pub(crate) trait TextSource {
    fn text_system(&self) -> &WindowTextSystem;
    fn typography(&self) -> &Typography;

    fn plain_run(&self, len: usize, bold: bool, italic: bool, color: Hsla) -> TextRun {
        self.run_for(
            &StyledRun {
                len,
                bold,
                italic,
                ..StyledRun::default()
            },
            false,
            false,
            color,
            MarkColors::default(),
        )
    }

    fn run_for(
        &self,
        run: &StyledRun,
        block_bold: bool,
        block_mono: bool,
        color: Hsla,
        marks: MarkColors,
    ) -> TextRun {
        let bold = run.bold || block_bold;
        let mono = run.code || block_mono;
        let f = with_features(
            text_font(self.typography(), mono, bold, run.italic),
            run.features,
        );
        let color = match run.color {
            Some(own) => hsla(own),
            None if run.link => hsla(marks.link),
            None if mono => hsla(marks.code),
            None => color,
        };
        spaced(text_run(run.len, f, color), run.letter_spacing)
    }

    fn place(&self, run: &mut TextRun, position: RunPosition, text: &str, font_size: f32) {
        let (Some(feature), Some(script)) = (position.feature(), position.script()) else {
            return;
        };
        let featured = with_feature(&run.font, feature);
        if self.face_draws(&run.font, &featured, DIGITS, font_size)
            && self.face_draws(&run.font, &featured, text, font_size)
        {
            run.font = featured;
        } else {
            set_run_size(run, px(script.size(font_size)), px(script.rise(font_size)));
        }
    }

    fn styled_runs(&self, request: &ShapeRequest<'_>) -> (String, Vec<TextRun>) {
        let mut text = String::with_capacity(request.text.len());
        let mut runs = Vec::with_capacity(request.runs.len());
        let mut start = 0;
        for styled in request.runs {
            let piece = request
                .text
                .get(start..start + styled.len)
                .unwrap_or_default();
            start += styled.len;
            let mut run = self.run_for(
                styled,
                request.bold,
                request.mono,
                hsla(request.ink),
                request.marks,
            );
            self.place(&mut run, styled.position, piece, request.font_size);
            match styled.small_caps {
                Some(scale) => {
                    self.small_capitals(
                        run,
                        piece,
                        (scale, request.font_size),
                        &mut text,
                        &mut runs,
                    );
                }
                None => {
                    text.push_str(piece);
                    runs.push(run);
                }
            }
        }
        (text, runs)
    }

    fn small_capitals(
        &self,
        mut run: TextRun,
        piece: &str,
        (scale, font_size): (f32, f32),
        text: &mut String,
        runs: &mut Vec<TextRun>,
    ) {
        let featured = with_feature(&run.font, "smcp");
        let lower = |ch: char| ch.is_lowercase();
        let sized = scaled_run(&run, px(font_size), scale);
        if self.face_draws_where(&run.font, &featured, piece, font_size, &lower) {
            run.font = featured;
        } else if let Some(sized) = sized {
            for (capital, chunk) in small_capital_chunks(piece) {
                let len = chunk.len();
                if capital {
                    text.extend(chunk.chars().flat_map(char::to_uppercase));
                    runs.push(TextRun {
                        len,
                        ..sized.clone()
                    });
                } else {
                    text.push_str(chunk);
                    runs.push(TextRun { len, ..run.clone() });
                }
            }
            return;
        }
        text.push_str(piece);
        runs.push(run);
    }

    fn face_draws(&self, plain: &Font, featured: &Font, text: &str, font_size: f32) -> bool {
        self.face_draws_where(plain, featured, text, font_size, &|_| true)
    }

    fn face_draws_where(
        &self,
        plain: &Font,
        featured: &Font,
        text: &str,
        font_size: f32,
        asked: &dyn Fn(char) -> bool,
    ) -> bool {
        let glyphs = |font: &Font| {
            let line = self.text_system().shape_line(
                SharedString::from(text.to_owned()),
                px(font_size),
                &[text_run(text.len(), font.clone(), Hsla::default())],
                None,
            );
            line.runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| (glyph.index, glyph.id)))
                .collect::<Vec<_>>()
        };
        let asked_at = |index: usize| text[index..].chars().next().is_some_and(asked);
        let (before, after) = (glyphs(plain), glyphs(featured));
        before.iter().any(|glyph| asked_at(glyph.0))
            && before.len() == after.len()
            && before
                .iter()
                .zip(&after)
                .all(|(a, b)| a.0 == b.0 && (a.1 != b.1 || !asked_at(a.0)))
    }

    fn label_line(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> gpui::ShapedLine {
        let mut run = self.plain_run(text.len(), false, false, hsla(color));
        if let Some(family) = family {
            run.font = font(SharedString::from(family.to_owned()));
        }
        self.text_system().shape_line(
            SharedString::from(text.to_owned()),
            px(font_size),
            &[run],
            None,
        )
    }

    fn drawn_bullet(
        &self,
        shape: BulletShape,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> Option<ShapedMarker> {
        let line = self.label_line(DISC, family, font_size, color);
        let run = line.runs.first()?;
        let glyph = run.glyphs.first()?;
        let disc_char = DISC.chars().next()?;
        let ink = self
            .text_system()
            .typographic_bounds(run.font_id, px(font_size), disc_char)
            .ok()?;
        let (width, height) = (f32::from(ink.size.width), f32::from(ink.size.height));
        if !(width > 0.0 && height > 0.0) {
            return None;
        }
        let ascent = f32::from(line.ascent);
        let top = f32::from(ink.origin.y) + height;
        let bullet = DrawnBullet {
            shape,
            disc: Rect::new(
                f32::from(glyph.position.x) + f32::from(ink.origin.x),
                ascent - top,
                width,
                height,
            ),
            glyph_box: ascent + f32::from(line.descent),
            color,
        };
        Some(ShapedMarker {
            width: f32::from(line.width),
            line: Some(MarkerInk::new(Rc::new(bullet))),
        })
    }
}

fn small_capital_chunks(piece: &str) -> Vec<(bool, &str)> {
    let capital = |ch: char| {
        let mut upper = ch.to_uppercase();
        ch.is_lowercase()
            && matches!((upper.next(), upper.next()), (Some(up), None) if up.len_utf8() == ch.len_utf8())
    };
    let mut chunks: Vec<(bool, &str)> = Vec::new();
    let mut start = 0;
    let mut kind = None;
    for (at, ch) in piece.char_indices() {
        let this = capital(ch);
        if kind.is_some_and(|k| k != this) {
            chunks.push((kind.unwrap_or(false), &piece[start..at]));
            start = at;
        }
        kind = Some(this);
    }
    if let Some(kind) = kind {
        chunks.push((kind, &piece[start..]));
    }
    chunks
}

fn with_features(font: Font, features: crate::view::typography::FontFeatures) -> Font {
    let mut settings = features.settings().peekable();
    if settings.peek().is_none() {
        return font;
    }
    let settings: Vec<(String, u32)> = settings
        .filter_map(|(tag, value)| Some((std::str::from_utf8(&tag).ok()?.to_owned(), value)))
        .collect();
    let mut merged: Vec<(String, u32)> = font
        .features
        .0
        .iter()
        .filter(|(tag, _)| !settings.iter().any(|(own, _)| own == tag))
        .cloned()
        .collect();
    merged.extend(settings);
    Font {
        features: FontFeatures(Arc::new(merged)),
        ..font
    }
}

fn with_feature(font: &Font, feature: &str) -> Font {
    let mut features: Vec<(String, u32)> = font
        .features
        .0
        .iter()
        .filter(|(tag, _)| tag != feature)
        .cloned()
        .collect();
    features.push((feature.to_owned(), 1));
    Font {
        features: FontFeatures(Arc::new(features)),
        ..font.clone()
    }
}

impl GpuiShaper<'_> {
    /// One [`StyledRun`] as a GPUI [`TextRun`]: the family (mono for code,
    /// else the reading family at the requested weight and slant) and the
    /// ink ([`StyledRun::ink`]: an extension's color, the link or code
    /// ink, or `color`). What [`Shaper::shape`] hands GPUI for each run. No underline and no
    /// strikethrough: the view draws those ([`Shaper::draws_decorations`]
    /// is `false` here), so they are placed by the typography's
    /// `DecorationStyle` as they are under every other front end.
    pub fn styled_text_run(
        &self,
        run: &StyledRun,
        block_bold: bool,
        block_mono: bool,
        color: Hsla,
        marks: MarkColors,
    ) -> TextRun {
        self.run_for(run, block_bold, block_mono, color, marks)
    }
}

impl TextSource for GpuiShaper<'_> {
    fn text_system(&self) -> &WindowTextSystem {
        self.window.text_system()
    }

    fn typography(&self) -> &Typography {
        &self.typography
    }
}

pub(crate) struct PaintShaper {
    text: Box<dyn std::ops::Deref<Target = WindowTextSystem>>,
    typography: Typography,
}

fn held<T>(text: &T) -> Box<dyn std::ops::Deref<Target = WindowTextSystem>>
where
    T: std::ops::Deref<Target = WindowTextSystem> + Clone + 'static,
{
    Box::new(text.clone())
}

impl PaintShaper {
    pub(crate) fn of(window: &Window, typography: Typography) -> PaintShaper {
        PaintShaper {
            text: held(window.text_system()),
            typography,
        }
    }
}

impl TextSource for PaintShaper {
    fn text_system(&self) -> &WindowTextSystem {
        &self.text
    }

    fn typography(&self) -> &Typography {
        &self.typography
    }
}

const DIGITS: &str = "0123456789";

const RTL_MARK: char = '\u{200F}';

fn holds_strong_rtl(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            unicode_bidi::bidi_class(c),
            unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
        )
    })
}

fn needs_rtl_mark(request: &ShapeRequest<'_>) -> bool {
    request.direction == crate::model::TextDirection::Rtl
        && !request.text.is_empty()
        && !request.text.contains('\n')
        && !holds_strong_rtl(request.text)
}

impl<S: TextSource> Shaper for S {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        if needs_rtl_mark(request) {
            return self.shape_marked(request);
        }
        let (text, runs) = self.styled_runs(request);
        let wrapped = self
            .text_system()
            .shape_text(
                SharedString::from(text),
                px(request.font_size),
                &runs,
                Some(px(request.wrap_width.max(1.0))),
                None,
            )
            .unwrap_or_default();

        let mut fragments = Vec::new();
        let mut paint = Vec::new();
        let mut fonts: Vec<FontFace> = Vec::new();
        let mut ascent = 0.0f32;
        let mut descent = 0.0f32;
        let mut row = 0;
        let mut line_start_byte = 0;
        let mut line_start_char = 0;
        let line_count = wrapped.len();
        for (li, mut line) in wrapped.into_iter().enumerate() {
            let hard_break = li + 1 < line_count;
            let line_ranges =
                line_no_break_ranges(request.no_break, line_start_byte, line.text.len());
            self.keep_no_break_whole(
                &mut line,
                &line_ranges,
                &LineRuns {
                    runs: &runs,
                    start_byte: line_start_byte,
                    font_size: request.font_size,
                },
            );
            let text = line.text.clone();
            let text: &str = &text;
            ascent = ascent.max(f32::from(line.ascent()));
            descent = descent.max(f32::from(line.descent()));
            for run in line.runs() {
                let id = font_id(run.font_id);
                if !fonts.iter().any(|f| f.id == id)
                    && let Some(font) = self.text_system().get_font_for_id(run.font_id)
                {
                    fonts.push(FontFace {
                        id,
                        font: font_descriptor(&font),
                    });
                }
            }
            let first_row = row;
            fragments.extend(fragments_for_line(
                &mut line,
                (text, &line_ranges),
                line_start_byte,
                line_start_char,
                &mut row,
                hard_break,
            ));
            let (text_bytes, text_chars) = (text.len(), text.chars().count());
            paint.push(PaintLine {
                line: PaintGlyphs::new(Rc::new(GpuiLine::new(line))),
                row: first_row,
                rows: row - first_row,
                start_byte: line_start_byte,
            });
            line_start_byte += text_bytes + 1;
            line_start_char += text_chars + 1;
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
            fonts,
        }
    }

    /// GPUI shapes and rasterizes through the same text system, so a
    /// glyph keeps the id it was shaped as and the face it was resolved
    /// to, and an extension can cut its outline.
    fn glyph_detail(&self) -> GlyphDetail {
        GlyphDetail::Identified
    }

    /// The faces handed to [`crate::gpui::fonts::register_fonts`].
    fn face(
        &self,
        font: &crate::view::fonts::FontDescriptor,
    ) -> Option<crate::view::fonts::FaceMatch> {
        crate::gpui::fonts::registered_face(font)
    }

    /// The view draws the underline and the strikethrough, from the
    /// typography's `DecorationStyle`, as it does for every other front
    /// end: GPUI's own rules would sit where GPUI's text system puts them
    /// and could not be styled.
    fn draws_decorations(&self) -> bool {
        false
    }

    /// GPUI paints a single glyph from the font and glyph ids it shaped
    /// (`Window::paint_glyph`), at any place and in any color: the view's
    /// hooks do it while hiding and showing move the text.
    #[cfg(feature = "reflow")]
    fn paints_glyphs(&self) -> bool {
        true
    }

    /// GPUI's text system answers this directly, so no letter is shaped
    /// to find out. Bold is not asked for: the reading family's faces
    /// share their vertical metrics, so its regular face is asked, as the
    /// text is set (its weight and axes).
    fn line_metrics(&self, font_size: f32, _bold: bool, mono: bool) -> LineMetrics {
        let text_system = self.text_system();
        let font_id = text_system.resolve_font(&text_font(self.typography(), mono, false, false));
        LineMetrics {
            ascent: f32::from(text_system.ascent(font_id, px(font_size))),
            descent: f32::from(text_system.descent(font_id, px(font_size))),
            cap_height: Some(f32::from(text_system.cap_height(font_id, px(font_size)))),
        }
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: Color,
    ) -> ShapedMarker {
        if let Some(bullet) = BulletShape::of_label(text)
            .and_then(|shape| self.drawn_bullet(shape, family, font_size, color))
        {
            return bullet;
        }
        let line = self.label_line(text, family, font_size, color);
        ShapedMarker {
            width: f32::from(line.width),
            line: Some(MarkerInk::new(Rc::new(line))),
        }
    }

    fn measure_run_text(
        &self,
        text: &str,
        font_size: f32,
        run: &StyledRun,
        bold: bool,
        mono: bool,
    ) -> f32 {
        let styled = [StyledRun {
            len: text.len(),
            ..*run
        }];
        let (text, runs) = self.styled_runs(&ShapeRequest {
            text,
            runs: &styled,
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
        let line =
            self.text_system()
                .shape_line(SharedString::from(text), px(font_size), &runs, None);
        f32::from(line.width)
    }
}

trait Marked: TextSource {
    fn shape_marked(&self, request: &ShapeRequest<'_>) -> ShapedText {
        let (text, mut runs) = self.styled_runs(request);
        let mark = RTL_MARK.len_utf8();
        if let Some(first) = runs.first_mut() {
            first.len += mark;
        }
        let mut marked = String::with_capacity(text.len() + mark);
        marked.push(RTL_MARK);
        marked.push_str(&text);
        let mut lines = self
            .text_system()
            .shape_text(
                SharedString::from(marked),
                px(request.font_size),
                &runs,
                None,
                None,
            )
            .unwrap_or_default();
        let Some(line) = lines.drain(..).next() else {
            return ShapedText::default();
        };
        let mut fonts: Vec<FontFace> = Vec::new();
        for run in line.runs() {
            let id = font_id(run.font_id);
            if !fonts.iter().any(|f| f.id == id)
                && let Some(font) = self.text_system().get_font_for_id(run.font_id)
            {
                fonts.push(FontFace {
                    id,
                    font: font_descriptor(&font),
                });
            }
        }
        let (ascent, descent) = (f32::from(line.ascent()), f32::from(line.descent()));
        let line = GpuiLine::marked(line);
        let glyphs: Vec<(usize, f32)> = line
            .line
            .unwrapped_layout
            .runs
            .iter()
            .flat_map(|r| {
                r.glyphs
                    .iter()
                    .map(|g| (g.index - mark, f32::from(g.position.x)))
            })
            .collect();
        let mut row = 0;
        let fragments = line_fragments(
            LineShape {
                text: request.text,
                glyphs,
                width: f32::from(line.line.unwrapped_layout.width),
                boundaries: Vec::new(),
            },
            0,
            0,
            &mut row,
            false,
        );
        ShapedText {
            fragments,
            paint: vec![PaintLine {
                line: PaintGlyphs::new(Rc::new(line)),
                row: 0,
                rows: 1,
                start_byte: 0,
            }],
            ascent,
            descent,
            fonts,
        }
    }
}

impl<S: TextSource> Marked for S {}

struct LineRuns<'a> {
    runs: &'a [TextRun],
    start_byte: usize,
    font_size: f32,
}

impl<S: TextSource> KeepWhole for S {}

trait KeepWhole: TextSource {
    fn keep_no_break_whole(
        &self,
        line: &mut WrappedLine,
        no_break: &[Range<usize>],
        runs: &LineRuns<'_>,
    ) {
        if no_break.is_empty() || line.wrap_boundaries().is_empty() {
            return;
        }
        let layout = line.unwrapped_layout.clone();
        let mut glyph_at: Vec<(usize, WrapBoundary)> = layout
            .runs
            .iter()
            .enumerate()
            .flat_map(|(run_ix, run)| {
                run.glyphs
                    .iter()
                    .enumerate()
                    .map(move |(glyph_ix, glyph)| (glyph.index, WrapBoundary { run_ix, glyph_ix }))
            })
            .collect();
        glyph_at.sort_by_key(|(byte, b)| (*byte, b.run_ix, b.glyph_ix));
        let boundary_at = |byte: usize| {
            let at = glyph_at.partition_point(|(b, _)| *b < byte);
            glyph_at
                .get(at)
                .filter(|(b, _)| *b == byte)
                .map(|(_, boundary)| *boundary)
        };
        let mut rest: Vec<usize> = line
            .wrap_boundaries()
            .iter()
            .filter_map(|b| {
                layout
                    .runs
                    .get(b.run_ix)
                    .and_then(|run| run.glyphs.get(b.glyph_ix))
                    .map(|glyph| glyph.index)
            })
            .collect();
        if !rest.iter().any(|byte| splits_no_break(*byte, no_break)) {
            return;
        }
        rest.sort_unstable();
        let text = line.text.clone();
        let wrap_width = line.wrap_width;
        let mut kept: Vec<usize> = Vec::new();
        let mut next = 0;
        while let Some(&byte) = rest.get(next) {
            next += 1;
            let row_start = kept.last().copied().unwrap_or(0);
            if byte <= row_start {
                continue;
            }
            if !splits_no_break(byte, no_break) {
                kept.push(byte);
                continue;
            }
            let Some(start) = break_before_glue(&text, no_break, row_start, byte, |q| {
                boundary_at(q).is_some()
            }) else {
                continue;
            };
            kept.push(start);
            rest = self.wrap_from(&text, start, runs, wrap_width);
            next = 0;
        }
        let mut boundaries: Vec<WrapBoundary> = kept.into_iter().filter_map(boundary_at).collect();
        boundaries.sort_by_key(|b| (b.run_ix, b.glyph_ix));
        *std::ops::DerefMut::deref_mut(line) = Arc::new(WrappedLineLayout {
            unwrapped_layout: layout,
            wrap_boundaries: boundaries.into_iter().collect(),
            wrap_width,
        });
    }

    fn wrap_from(
        &self,
        text: &str,
        from: usize,
        runs: &LineRuns<'_>,
        wrap_width: Option<Pixels>,
    ) -> Vec<usize> {
        let start = runs.start_byte + from;
        let tail_runs = runs_in(runs.runs, start..runs.start_byte + text.len());
        let Some(tail) = self
            .text_system()
            .shape_text(
                SharedString::from(text[from..].to_owned()),
                px(runs.font_size),
                &tail_runs,
                wrap_width,
                None,
            )
            .ok()
            .and_then(|lines| lines.into_iter().next())
        else {
            return Vec::new();
        };
        let mut bytes: Vec<usize> = tail
            .wrap_boundaries()
            .iter()
            .filter_map(|b| {
                tail.unwrapped_layout
                    .runs
                    .get(b.run_ix)
                    .and_then(|run| run.glyphs.get(b.glyph_ix))
                    .map(|glyph| from + glyph.index)
            })
            .collect();
        bytes.sort_unstable();
        bytes
    }
}

fn runs_in(runs: &[TextRun], range: Range<usize>) -> Vec<TextRun> {
    let mut at = 0;
    runs.iter()
        .filter_map(|run| {
            let (start, end) = (at, at + run.len);
            at = end;
            let len = end.min(range.end).saturating_sub(start.max(range.start));
            (len > 0).then(|| TextRun { len, ..run.clone() })
        })
        .collect()
}

fn breaking_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}')
}

fn break_before_glue(
    text: &str,
    no_break: &[Range<usize>],
    row_start: usize,
    cut: usize,
    starts_glyph: impl Fn(usize) -> bool,
) -> Option<usize> {
    let glue = no_break
        .get(no_break.partition_point(|range| range.end <= cut))?
        .start;
    let mut found = None;
    let mut prev = None;
    for (q, c) in text.char_indices() {
        if q > glue {
            break;
        }
        if q > row_start
            && prev.is_some_and(breaking_space)
            && !breaking_space(c)
            && !splits_no_break(q, no_break)
            && starts_glyph(q)
        {
            found = Some(q);
        }
        prev = Some(c);
    }
    found
}

fn fragments_for_line(
    line: &mut WrappedLine,
    (text, no_break): (&str, &[Range<usize>]),
    line_start_byte: usize,
    line_start_char: usize,
    row: &mut usize,
    hard_break: bool,
) -> Vec<LineFragment> {
    let layout = line.unwrapped_layout.clone();
    let glyphs: Vec<(usize, f32)> = layout
        .runs
        .iter()
        .flat_map(|r| r.glyphs.iter().map(|g| (g.index, f32::from(g.position.x))))
        .collect();
    let byte_of = |b: &WrapBoundary| {
        layout
            .runs
            .get(b.run_ix)
            .and_then(|run| run.glyphs.get(b.glyph_ix))
            .map_or(text.len(), |glyph| glyph.index)
    };
    if let Some(wrap_width) = line.wrap_width
        && crate::view::shaper::out_of_order(text, &glyphs)
    {
        let starts = crate::view::shaper::logical_row_starts(
            text,
            &glyphs,
            f32::from(layout.width),
            f32::from(wrap_width),
            (no_break, super::compat::line_breaks(text).as_deref()),
        );
        let mut kept: Vec<WrapBoundary> = starts
            .iter()
            .filter_map(|&byte| {
                let cluster_end = text[byte..]
                    .graphemes(true)
                    .next()
                    .map_or(text.len(), |cluster| byte + cluster.len());
                let in_cluster = |index: usize| byte < index && index < cluster_end;
                layout.runs.iter().enumerate().find_map(|(run_ix, run)| {
                    let at = run.glyphs.iter().position(|glyph| glyph.index == byte)?;
                    let glyph_ix = run.glyphs[..at]
                        .iter()
                        .rposition(|glyph| !in_cluster(glyph.index))
                        .map_or(0, |before| before + 1);
                    Some(WrapBoundary { run_ix, glyph_ix })
                })
            })
            .collect();
        kept.sort_by_key(|b| (b.run_ix, b.glyph_ix));
        kept.dedup();
        let fragments = line_fragments(
            LineShape {
                text,
                glyphs,
                width: f32::from(layout.width),
                boundaries: starts,
            },
            line_start_byte,
            line_start_char,
            row,
            hard_break,
        );
        *std::ops::DerefMut::deref_mut(line) = Arc::new(WrappedLineLayout {
            unwrapped_layout: layout,
            wrap_boundaries: kept.into_iter().collect(),
            wrap_width: Some(wrap_width),
        });
        return fragments;
    }
    let boundaries: Vec<usize> = line.wrap_boundaries().iter().map(byte_of).collect();
    let fragments = line_fragments(
        LineShape {
            text,
            glyphs,
            width: f32::from(layout.width),
            boundaries: boundaries.clone(),
        },
        line_start_byte,
        line_start_char,
        row,
        hard_break,
    );
    if fragments.len() != boundaries.len() + 1 {
        let mut starts: Vec<usize> = fragments
            .iter()
            .skip(1)
            .map(|f| f.char_range.start - line_start_char)
            .collect();
        let char_of = |byte: usize| text.char_indices().take_while(|(b, _)| *b < byte).count();
        let mut kept = line.wrap_boundaries.clone();
        let mut names = boundaries.into_iter();
        kept.retain(|_| {
            let c = names.next().map_or(usize::MAX, char_of);
            let at = starts.iter().position(|s| *s == c);
            at.map(|at| starts.remove(at)).is_some()
        });
        let wrap_width = line.wrap_width;
        *std::ops::DerefMut::deref_mut(line) = Arc::new(WrappedLineLayout {
            unwrapped_layout: layout,
            wrap_boundaries: kept,
            wrap_width,
        });
    }
    fragments
}
