use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use gpui::{
    AppContext, Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId,
    HeadlessAppContext, IntoElement, LineLayout, NoopTextSystem, Pixels, PlatformTextSystem,
    Render, RenderGlyphParams, Size, TextRenderingMode, Window, div, px, size,
};
use proseframe::extension::layout::DocumentLayout;
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::model::{Document, Mark, Range, builtin, testing};
use proseframe::view::typography::{FigureSpacing, StylisticSets, Typography};

const PARTIAL_SUPERIORS: &str = "1234";
const FULL_SUPERIORS: &str = "0123456789";
const FULL_FAMILY: &str = "Full";
const SMALL_CAPITALS: &str = "abcdefghijklmnopqrstuvwxyz";

struct Superiors {
    inner: NoopTextSystem,
    runs: Mutex<Vec<(String, FontRun)>>,
    fonts: Mutex<Vec<Font>>,
}

impl Superiors {
    fn font(&self, id: FontId) -> Font {
        self.fonts.lock().unwrap()[id.0].clone()
    }

    fn covers(&self, id: FontId, ch: char) -> bool {
        let font = self.font(id);
        let superiors = if font.family.as_ref() == FULL_FAMILY {
            FULL_SUPERIORS
        } else {
            PARTIAL_SUPERIORS
        };
        (has(&font, "sups") && superiors.contains(ch))
            || (has(&font, "smcp") && SMALL_CAPITALS.contains(ch))
    }
}

fn has(font: &Font, feature: &str) -> bool {
    font.features
        .tag_value_list()
        .iter()
        .any(|(tag, on)| tag.as_ref() == feature && *on == 1)
}

impl PlatformTextSystem for Superiors {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.inner.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.inner.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
        let mut fonts = self.fonts.lock().unwrap();
        let at = fonts.iter().position(|font| font == descriptor);
        Ok(FontId(at.unwrap_or_else(|| {
            fonts.push(descriptor.clone());
            fonts.len() - 1
        })))
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.inner.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.inner.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Size<f32>> {
        self.inner.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.inner.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        self.inner.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.inner.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut at = 0;
        for run in runs {
            let piece = text.get(at..at + run.len).unwrap_or_default().to_owned();
            self.runs.lock().unwrap().push((piece, *run));
            at += run.len;
        }
        let mut line = self.inner.layout_line(text, font_size, runs);
        let mut starts = Vec::new();
        let mut end = 0;
        for run in runs {
            starts.push((end, end + run.len, run.font_id));
            end += run.len;
        }
        for run in &mut line.runs {
            let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
            for glyph in &mut glyphs {
                let ch = text[glyph.index..].chars().next();
                let substituted = starts.iter().any(|(start, end, id)| {
                    (*start..*end).contains(&glyph.index)
                        && ch.is_some_and(|ch| self.covers(*id, ch))
                });
                if substituted {
                    glyph.id = GlyphId(glyph.id.0 + 1000);
                }
            }
            run.glyphs = gpui::ShapedGlyphs::from_vec(glyphs);
        }
        line
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.inner.recommended_rendering_mode(font_id, font_size)
    }
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

fn document(text: &str, marked: &[std::ops::Range<usize>], mark: &str) -> Document {
    let mut doc = testing::fresh();
    doc.insert(doc.len(), text).unwrap();
    for range in marked {
        doc.set_mark(
            Range::new(1 + range.start, 1 + range.end),
            &Mark::flag(mark),
            true,
        )
        .unwrap();
    }
    doc.take_changes();
    doc
}

fn shaped(
    doc: &Document,
    t: Typography,
    check: impl FnOnce(&Typography, &DocumentLayout, &[(String, FontRun)], &Superiors),
) {
    let system = Arc::new(Superiors {
        inner: NoopTextSystem,
        runs: Mutex::default(),
        fonts: Mutex::default(),
    });
    let mut cx = HeadlessAppContext::new(system.clone());
    let window = cx
        .open_window(size(px(800.0), px(600.0)), |_, cx| cx.new(|_| Blank))
        .expect("a headless window");
    cx.update_window(window.into(), |_, window, _| {
        let shaper = GpuiShaper {
            window,
            typography: t.clone(),
        };
        let mut layout = DocumentLayout::new(t.clone());
        layout.set_width(800.0);
        layout.sync(doc);
        layout.layout_all(doc, &shaper);
        let runs = system.runs.lock().unwrap().clone();
        check(&t, &layout, &runs, &system);
    })
    .expect("the window is there");
}

fn run_of(shaped: &[(String, FontRun)], piece: &str) -> FontRun {
    shaped
        .iter()
        .rev()
        .find(|(text, _)| text == piece)
        .map(|(_, run)| *run)
        .unwrap_or_else(|| panic!("{piece} was shaped as a run of its own: {shaped:?}"))
}

fn features_of(font: &Font) -> Vec<(&str, u32)> {
    let mut features: Vec<(&str, u32)> = font
        .features
        .tag_value_list()
        .iter()
        .map(|(tag, value)| (tag.as_ref(), *value))
        .collect();
    features.sort_unstable();
    features
}

#[test]
fn a_blocks_features_reach_every_runs_font_beside_the_smcp_and_sups_the_face_draws() {
    let mut doc = document("Smith x12", &[], builtin::SMALL_CAPS);
    for (range, mark) in [
        ((1, 6), builtin::SMALL_CAPS),
        ((8, 10), builtin::SUPERSCRIPT),
    ] {
        doc.set_mark(Range::new(range.0, range.1), &Mark::flag(mark), true)
            .unwrap();
    }
    doc.take_changes();
    let mut t = Typography::with_family(FULL_FAMILY, None);
    t.body_features.figure_spacing = Some(FigureSpacing::Tabular);
    t.body_features.ligatures = Some(false);
    t.body_features.stylistic_sets = StylisticSets::default().with(3);
    shaped(&doc, t, |_, _, shaped, system| {
        let own = [("clig", 0), ("liga", 0), ("ss03", 1), ("tnum", 1)];
        let with = |extra: &'static str| {
            let mut all = own.to_vec();
            all.push((extra, 1));
            all.sort_unstable();
            all
        };
        let font = |piece: &str| system.font(run_of(shaped, piece).font_id);
        assert_eq!(features_of(&font("Smith")), with("smcp"));
        assert_eq!(features_of(&font(" x")), own);
        assert_eq!(features_of(&font("12")), with("sups"));
    });
}
