use std::cell::RefCell;
use std::rc::Rc;

use cosmic_text::fontdb::{self, Family, Style, Weight};
use cosmic_text::{
    Attrs, AttrsOwned, Buffer, Color, FeatureTag, FontFeatures, FontSystem, LayoutGlyph,
    LayoutLine, Metrics, Shaping, Wrap,
};
use proseframe::adapter::front_end::shaper::{
    BulletShape, DrawnBullet, GlyphIndex, LineGlyph, LineMetrics, LineShape, MarkerInk,
    ShapeRequest, ShapedLineData, ShapedMarker, ShapedText, line_fragments, line_no_break_ranges,
    splits_no_break,
};
use proseframe::extension::shaper::{
    FontFace, FontId, GlyphDetail, GlyphId, LineFragment, PaintGlyphs, PaintLine, Shaper, StyledRun,
};
use proseframe::view::Rect;
use proseframe::view::fonts::{FontDescriptor, FontWeight};
use proseframe::view::theme::{Color as ViewColor, MarkColors};
use proseframe::view::typography::Typography;

use crate::fonts::LoadedFonts;

pub struct CosmicRow {
    pub glyphs: Vec<LayoutGlyph>,
    pub colors: Vec<Color>,
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub bytes: std::ops::Range<usize>,
}

pub struct CosmicLine {
    pub font_size: f32,
    pub rows: Vec<CosmicRow>,
    boundaries: Vec<GlyphIndex>,
    ids: Vec<Vec<FontId>>,
    emoji: Vec<Vec<bool>>,
}

impl CosmicLine {
    pub fn row(&self, row: usize) -> Option<&CosmicRow> {
        self.rows.get(row)
    }
}

impl ShapedLineData for CosmicLine {
    fn font_size(&self) -> f32 {
        self.font_size
    }

    fn wrap_boundaries(&self) -> &[GlyphIndex] {
        &self.boundaries
    }

    fn runs(&self) -> usize {
        self.rows.len()
    }

    fn run_len(&self, run: usize) -> usize {
        self.rows.get(run).map_or(0, |r| r.glyphs.len())
    }

    fn glyph(&self, at: GlyphIndex) -> Option<LineGlyph> {
        let row = self.rows.get(at.run)?;
        let glyph = row.glyphs.get(at.glyph)?;
        Some(LineGlyph {
            id: GlyphId(u32::from(glyph.glyph_id)),
            font: self.ids[at.run][at.glyph],
            x: glyph.x + glyph.x_offset,
            y: glyph.y + glyph.y_offset,
            byte_index: glyph.start,
            is_emoji: self.emoji[at.run][at.glyph],
        })
    }
}

#[derive(Default)]
struct FontIds {
    faces: Vec<(fontdb::ID, FontFace)>,
}

impl FontIds {
    fn intern(&mut self, db: &fontdb::Database, id: fontdb::ID) -> FontId {
        if let Some((_, face)) = self.faces.iter().find(|(k, _)| *k == id) {
            return face.id;
        }
        let next = FontId(self.faces.len());
        let font = db
            .face(id)
            .map(|info| FontDescriptor {
                family: info
                    .families
                    .first()
                    .map(|(name, _)| name.clone())
                    .unwrap_or_default(),
                weight: FontWeight(f32::from(info.weight.0)),
                italic: info.style != Style::Normal,
            })
            .unwrap_or_default();
        self.faces.push((id, FontFace { id: next, font }));
        next
    }

    fn face(&self, id: FontId) -> Option<&FontFace> {
        self.faces.iter().find(|(_, f)| f.id == id).map(|(_, f)| f)
    }
}

pub struct CosmicShaper {
    fonts: RefCell<FontSystem>,
    ids: RefCell<FontIds>,
    registry: proseframe::view::fonts::FontRegistry,
    pub typography: Typography,
}

impl CosmicShaper {
    pub fn new(fonts: LoadedFonts, typography: Typography) -> CosmicShaper {
        CosmicShaper {
            fonts: RefCell::new(fonts.system),
            ids: RefCell::new(FontIds::default()),
            registry: fonts.registry,
            typography,
        }
    }

    pub fn registry(&self) -> &proseframe::view::fonts::FontRegistry {
        &self.registry
    }

    pub fn face(&self, id: FontId) -> Option<FontFace> {
        self.ids.borrow().face(id).cloned()
    }

    pub fn font_system(&self) -> &RefCell<FontSystem> {
        &self.fonts
    }

    pub fn attrs<'a>(
        &'a self,
        run: &StyledRun,
        block_bold: bool,
        block_mono: bool,
        color: ViewColor,
        marks: MarkColors,
        metadata: usize,
    ) -> Attrs<'a> {
        let bold = run.bold || block_bold;
        let mono = run.code || block_mono;
        let family = if mono {
            &self.typography.mono_family
        } else {
            match (&self.typography.bold_family, bold) {
                (Some(bold_family), true) => bold_family,
                _ => &self.typography.family,
            }
        };
        let ink = run.ink(mono, color, marks);
        let mut attrs = Attrs::new()
            .family(Family::Name(family))
            .metadata(metadata)
            .color(cosmic_color(ink));
        if bold && (mono || self.typography.bold_family.is_none()) {
            attrs = attrs.weight(Weight::BOLD);
        }
        if run.italic {
            attrs = attrs.style(Style::Italic);
        }
        let mut settings = run.features.settings().peekable();
        if settings.peek().is_some() {
            let mut features = FontFeatures::new();
            for (tag, value) in settings {
                features.set(FeatureTag::new(&tag), value);
            }
            attrs = attrs.font_features(features);
        }
        attrs
    }

    #[allow(clippy::too_many_arguments)]
    fn shape_line(
        &self,
        text: &str,
        spans: &[(std::ops::Range<usize>, AttrsOwned)],
        default: &AttrsOwned,
        font_size: f32,
        line_height: f32,
        wrap_width: Option<f32>,
        wrap: Wrap,
    ) -> Vec<LayoutLine> {
        let mut fonts = self.fonts.borrow_mut();
        let mut buffer = Buffer::new(&mut fonts, Metrics::new(font_size, line_height.max(1.0)));
        buffer.set_wrap(wrap);
        buffer.set_size(wrap_width.map(|w| w.max(1.0)), None);
        let pieces: Vec<(&str, Attrs<'_>)> = spans
            .iter()
            .map(|(range, attrs)| (&text[range.clone()], attrs.as_attrs()))
            .collect();
        buffer.set_rich_text(
            pieces,
            &default.as_attrs(),
            Shaping::Advanced,
            Some(cosmic_text::Align::Left),
        );
        buffer.shape_until_scroll(&mut fonts, false);
        buffer
            .lines
            .iter()
            .filter_map(|line| line.layout_opt())
            .flat_map(|rows| rows.iter().cloned())
            .collect()
    }

    fn family_metrics(&self, font_size: f32, mono: bool) -> LineMetrics {
        let family = if mono {
            self.typography.mono_family.clone()
        } else {
            self.typography.family.clone()
        };
        let attrs = AttrsOwned::new(&Attrs::new().family(Family::Name(&family)));
        let rows = self.shape_line(
            "M",
            &[(0..1, attrs.clone())],
            &attrs,
            font_size,
            font_size,
            None,
            Wrap::None,
        );
        let Some(row) = rows.first() else {
            return LineMetrics {
                ascent: font_size * 0.8,
                descent: font_size * 0.2,
                cap_height: None,
            };
        };
        let cap_height = row.glyphs.first().and_then(|glyph| {
            let font = self
                .fonts
                .borrow_mut()
                .get_font(glyph.font_id, glyph.font_weight)?;
            let metrics = font.metrics();
            let cap = metrics.cap_height?;
            Some(cap / f32::from(metrics.units_per_em.max(1)) * font_size)
        });
        LineMetrics {
            ascent: row.max_ascent,
            descent: row.max_descent,
            cap_height,
        }
    }
}

fn spaced(attrs: Attrs<'_>, letter_spacing: f32, font_size: f32) -> Attrs<'_> {
    if letter_spacing == 0.0 || font_size <= 0.0 {
        attrs
    } else {
        attrs.letter_spacing(letter_spacing / font_size)
    }
}

impl CosmicShaper {
    fn label_line(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: ViewColor,
    ) -> (CosmicLine, f32) {
        let family = family.unwrap_or(&self.typography.family);
        let attrs = AttrsOwned::new(
            &Attrs::new()
                .family(Family::Name(family))
                .color(cosmic_color(color)),
        );
        let rows = self.shape_line(
            text,
            &[(0..text.len(), attrs.clone())],
            &attrs,
            font_size,
            font_size,
            None,
            Wrap::None,
        );
        let width = rows.first().map_or(0.0, |r| r.w);
        let mut fragments = Vec::new();
        let mut row = 0;
        let line = self.build_line(text, rows, font_size, 0, 0, &mut row, false, &mut fragments);
        (line, width)
    }

    fn drawn_bullet(
        &self,
        shape: BulletShape,
        family: Option<&str>,
        font_size: f32,
        color: ViewColor,
    ) -> Option<ShapedMarker> {
        let (line, width) = self.label_line(BulletShape::disc(), family, font_size, color);
        let row = line.rows.first()?;
        let glyph = row.glyphs.first()?;
        let font = self
            .fonts
            .borrow_mut()
            .get_font(glyph.font_id, glyph.font_weight)?;
        let mut context = swash::scale::ScaleContext::new();
        let mut scaler = context
            .builder(font.as_swash())
            .size(glyph.font_size)
            .hint(false)
            .build();
        let ink = scaler.scale_outline(glyph.glyph_id)?.bounds();
        let (ink_width, ink_height) = (ink.max.x - ink.min.x, ink.max.y - ink.min.y);
        if !(ink_width > 0.0 && ink_height > 0.0) {
            return None;
        }
        let bullet = DrawnBullet {
            shape,
            disc: Rect::new(
                glyph.x + ink.min.x,
                row.ascent - ink.max.y,
                ink_width,
                ink_height,
            ),
            glyph_box: row.ascent + row.descent,
            color,
        };
        Some(ShapedMarker {
            width,
            line: Some(MarkerInk::new(Rc::new(bullet))),
        })
    }
}

impl Shaper for CosmicShaper {
    fn shape(&self, request: &ShapeRequest<'_>) -> ShapedText {
        let mut spans: Vec<(std::ops::Range<usize>, AttrsOwned)> = Vec::new();
        let mut at = 0;
        for (i, run) in request.runs.iter().enumerate() {
            let end = (at + run.len).min(request.text.len());
            if at < end {
                let mut attrs = self.attrs(
                    run,
                    request.bold,
                    request.mono,
                    request.ink,
                    request.marks,
                    i,
                );
                let mut size = request.font_size;
                if let Some(script) = run.position.script() {
                    size = script.size(request.font_size);
                    attrs = attrs.metrics(Metrics::new(size, request.line_height.max(1.0)));
                }
                spans.push((
                    at..end,
                    AttrsOwned::new(&spaced(attrs, run.letter_spacing, size)),
                ));
            }
            at = end;
        }
        if at < request.text.len() {
            spans.push((
                at..request.text.len(),
                AttrsOwned::new(&self.attrs(
                    &StyledRun::default(),
                    request.bold,
                    request.mono,
                    request.ink,
                    request.marks,
                    request.runs.len(),
                )),
            ));
        }
        let default = AttrsOwned::new(&self.attrs(
            &StyledRun::default(),
            request.bold,
            request.mono,
            request.ink,
            request.marks,
            usize::MAX,
        ));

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
            let line_spans: Vec<(std::ops::Range<usize>, AttrsOwned)> = spans
                .iter()
                .filter_map(|(range, attrs)| {
                    let start = range.start.max(line_start_byte);
                    let end = range.end.min(line_start_byte + text.len());
                    (start < end).then(|| {
                        (
                            start - line_start_byte..end - line_start_byte,
                            attrs.clone(),
                        )
                    })
                })
                .collect();
            let line_spans = if line_spans.is_empty() && !text.is_empty() {
                vec![(0..text.len(), default.clone())]
            } else {
                line_spans
            };
            let marked = needs_rtl_mark(request, text);
            let rows = if marked {
                let mark = RTL_MARK.len_utf8();
                let shaped = format!("{RTL_MARK}{text}");
                let spans: Vec<(std::ops::Range<usize>, AttrsOwned)> = line_spans
                    .iter()
                    .enumerate()
                    .map(|(k, (range, attrs))| {
                        let start = if k == 0 { 0 } else { range.start + mark };
                        (start..range.end + mark, attrs.clone())
                    })
                    .collect();
                let mut rows = self.shape_line(
                    &shaped,
                    &spans,
                    &default,
                    request.font_size,
                    request.line_height,
                    Some(request.wrap_width),
                    Wrap::WordOrGlyph,
                );
                for row in &mut rows {
                    row.glyphs.retain(|glyph| glyph.start >= mark);
                    for glyph in &mut row.glyphs {
                        glyph.start -= mark;
                        glyph.end -= mark;
                    }
                }
                rows
            } else {
                self.shape_line(
                    text,
                    &line_spans,
                    &default,
                    request.font_size,
                    request.line_height,
                    Some(request.wrap_width),
                    Wrap::WordOrGlyph,
                )
            };
            let mut rows = join_no_break_rows(
                text,
                rows,
                &line_no_break_ranges(request.no_break, line_start_byte, text.len()),
            );
            for glyph in rows.iter_mut().flat_map(|row| row.glyphs.iter_mut()) {
                let script = request
                    .runs
                    .get(glyph.metadata)
                    .and_then(|run| run.position.script());
                if let Some(script) = script {
                    glyph.y_offset -= script.rise(request.font_size);
                }
            }
            let first_row = row;
            let line = self.build_line(
                text,
                rows,
                request.font_size,
                line_start_byte,
                line_start_char,
                &mut row,
                hard_break,
                &mut fragments,
            );
            for r in &line.rows {
                ascent = ascent.max(r.ascent);
                descent = descent.max(r.descent);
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
        let fonts: Vec<FontFace> = self
            .ids
            .borrow()
            .faces
            .iter()
            .map(|(_, face)| face.clone())
            .collect();
        ShapedText {
            fragments,
            paint,
            ascent,
            descent,
            fonts,
        }
    }

    fn draws_decorations(&self) -> bool {
        false
    }

    fn glyph_detail(&self) -> GlyphDetail {
        GlyphDetail::Identified
    }

    fn face(&self, font: &FontDescriptor) -> Option<proseframe::view::fonts::FaceMatch> {
        self.registry.find(font)
    }

    fn line_metrics(&self, font_size: f32, _bold: bool, mono: bool) -> LineMetrics {
        self.family_metrics(font_size, mono)
    }

    fn shape_label(
        &self,
        text: &str,
        family: Option<&str>,
        font_size: f32,
        color: ViewColor,
    ) -> ShapedMarker {
        if let Some(bullet) = BulletShape::of_label(text)
            .and_then(|shape| self.drawn_bullet(shape, family, font_size, color))
        {
            return bullet;
        }
        let (line, width) = self.label_line(text, family, font_size, color);
        ShapedMarker {
            width,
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
        let attrs = AttrsOwned::new(&self.attrs(
            &StyledRun {
                len: text.len(),
                ..*run
            },
            bold,
            mono,
            ViewColor::rgb(0),
            MarkColors::default(),
            0,
        ));
        let rows = self.shape_line(
            text,
            &[(0..text.len(), attrs.clone())],
            &attrs,
            font_size,
            font_size,
            None,
            Wrap::None,
        );
        rows.first().map_or(0.0, |r| r.w)
    }
}

impl CosmicShaper {
    #[allow(clippy::too_many_arguments)]
    fn build_line(
        &self,
        text: &str,
        rows: Vec<LayoutLine>,
        font_size: f32,
        line_start_byte: usize,
        line_start_char: usize,
        row: &mut usize,
        hard_break: bool,
        fragments: &mut Vec<LineFragment>,
    ) -> CosmicLine {
        let starts = row_starts(text, &rows);
        let mut ids = self.ids.borrow_mut();
        let fonts = self.fonts.borrow();
        let db = fonts.db();
        let mut out_rows: Vec<CosmicRow> = Vec::with_capacity(rows.len());
        let mut font_ids: Vec<Vec<FontId>> = Vec::with_capacity(rows.len());
        let mut emoji: Vec<Vec<bool>> = Vec::with_capacity(rows.len());
        let mut boundaries: Vec<GlyphIndex> = Vec::with_capacity(rows.len().saturating_sub(1));

        let mut chars_before = 0;
        for (i, layout) in rows.into_iter().enumerate() {
            let start = starts[i];
            let end = starts.get(i + 1).copied().unwrap_or(text.len());
            let row_text = &text[start..end];
            let glyph_xs: Vec<(usize, f32)> = layout
                .glyphs
                .iter()
                .filter(|g| g.start >= start && g.start < end)
                .map(|g| (g.start - start, g.x))
                .collect();
            let width = layout
                .glyphs
                .iter()
                .map(|g| g.x + g.w)
                .fold(layout.w, f32::max);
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
                hard_break && end == text.len(),
            ));
            chars_before += row_text.chars().count();
            if i > 0 {
                boundaries.push(GlyphIndex { run: i, glyph: 0 });
            }
            font_ids.push(
                layout
                    .glyphs
                    .iter()
                    .map(|g| ids.intern(db, g.font_id))
                    .collect(),
            );
            emoji.push(layout.glyphs.iter().map(|g| is_emoji(text, g)).collect());
            out_rows.push(CosmicRow {
                colors: layout
                    .glyphs
                    .iter()
                    .map(|g| g.color_opt.unwrap_or(Color::rgb(0, 0, 0)))
                    .collect(),
                glyphs: layout.glyphs,
                width,
                ascent: layout.max_ascent,
                descent: layout.max_descent,
                bytes: start..end,
            });
        }
        CosmicLine {
            font_size,
            rows: out_rows,
            boundaries,
            ids: font_ids,
            emoji,
        }
    }
}

pub(crate) fn join_no_break_rows(
    text: &str,
    rows: Vec<LayoutLine>,
    no_break: &[std::ops::Range<usize>],
) -> Vec<LayoutLine> {
    if no_break.is_empty() || rows.len() < 2 {
        return rows;
    }
    let mut out: Vec<LayoutLine> = Vec::with_capacity(rows.len());
    for row in rows {
        let start = row.glyphs.iter().map(|g| g.start).min();
        let cut_inside = start.is_some_and(|start| splits_no_break(start, no_break));
        match out.last_mut() {
            Some(previous) if cut_inside => append_row(text, previous, row),
            _ => out.push(row),
        }
    }
    out
}

fn append_row(text: &str, into: &mut LayoutLine, row: LayoutLine) {
    let mut offset = into.glyphs.iter().map(|g| g.x + g.w).fold(into.w, f32::max);
    if let Some(template) = into.glyphs.last().cloned()
        && let Some(resume) = row.glyphs.first().map(|g| g.start)
        && let Some(dropped) = text.get(template.end..resume)
    {
        let glue = text.get(template.start..template.end).unwrap_or("");
        for (at, ch) in dropped.char_indices() {
            if ch.len_utf8() != glue.len() || glue != ch.to_string() {
                break;
            }
            let start = template.end + at;
            into.glyphs.push(LayoutGlyph {
                start,
                end: start + ch.len_utf8(),
                x: offset,
                ..template.clone()
            });
            offset += template.w;
        }
    }
    into.w = offset + row.w;
    into.max_ascent = into.max_ascent.max(row.max_ascent);
    into.max_descent = into.max_descent.max(row.max_descent);
    into.line_height_opt = match (into.line_height_opt, row.line_height_opt) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    into.glyphs.extend(row.glyphs.into_iter().map(|mut glyph| {
        glyph.x += offset;
        glyph
    }));
}

fn row_starts(text: &str, rows: &[LayoutLine]) -> Vec<usize> {
    let mut starts: Vec<usize> = Vec::with_capacity(rows.len().max(1));
    for (i, layout) in rows.iter().enumerate() {
        let start = if i == 0 {
            0
        } else {
            layout
                .glyphs
                .iter()
                .map(|g| g.start)
                .min()
                .unwrap_or(text.len())
        };
        starts.push(start.max(starts.last().copied().unwrap_or(0)));
    }
    if starts.is_empty() {
        starts.push(0);
    }
    starts
}

pub fn cosmic_color(color: ViewColor) -> Color {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::rgba(byte(color.r), byte(color.g), byte(color.b), byte(color.a))
}

fn is_emoji(text: &str, glyph: &LayoutGlyph) -> bool {
    let cluster = text.get(glyph.start..glyph.end).unwrap_or("");
    let mut chars = cluster.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if chars.clone().any(|c| c == '\u{FE0F}') {
        return true;
    }
    matches!(u32::from(first),
        0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF)
}

const RTL_MARK: char = '\u{200F}';

fn needs_rtl_mark(request: &ShapeRequest<'_>, text: &str) -> bool {
    request.direction == proseframe::model::TextDirection::Rtl
        && !text.is_empty()
        && !text.chars().any(|c| {
            matches!(
                unicode_bidi::bidi_class(c),
                unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL
            )
        })
}
