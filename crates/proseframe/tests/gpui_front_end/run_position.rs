#![cfg(feature = "gpui-fork-runs")]

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use gpui::{
    AppContext, Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId,
    HeadlessAppContext, IntoElement, LineLayout, NoopTextSystem, Pixels, PlatformTextSystem,
    Render, RenderGlyphParams, Size, TextRenderingMode, Window, div, px, size,
};
use proseframe::adapter::front_end::row_glyphs;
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
        .0
        .iter()
        .any(|(tag, on)| tag == feature && *on == 1)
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
        for glyph in line.runs.iter_mut().flat_map(|run| run.glyphs.iter_mut()) {
            let ch = text[glyph.index..].chars().next();
            let substituted = starts.iter().any(|(start, end, id)| {
                (*start..*end).contains(&glyph.index) && ch.is_some_and(|ch| self.covers(*id, ch))
            });
            if substituted {
                glyph.id = GlyphId(glyph.id.0 + 1000);
            }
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

fn stand_in_family() -> Typography {
    Typography::with_family("Mono", None)
}

fn run_of(shaped: &[(String, FontRun)], piece: &str) -> FontRun {
    shaped
        .iter()
        .rev()
        .find(|(text, _)| text == piece)
        .map(|(_, run)| *run)
        .unwrap_or_else(|| panic!("{piece} was shaped as a run of its own: {shaped:?}"))
}

#[test]
fn small_capitals_take_the_face_s_own_only_when_it_has_one_for_every_lowercase_letter() {
    let doc = document("Smith and Søren", &[0..5, 10..15], builtin::SMALL_CAPS);
    shaped(&doc, stand_in_family(), |t, _, shaped, system| {
        let smcp = |run: FontRun| has(&system.font(run.font_id), "smcp");
        let own = run_of(shaped, "Smith");
        assert!(smcp(own), "the face's smcp glyphs");
        assert_eq!(own.font_size, None);
        let capital = run_of(shaped, " and S");
        assert!(!smcp(capital));
        assert_eq!(capital.font_size, None, "a capital keeps its size");
        let drawn = run_of(shaped, "ØREN");
        assert!(!smcp(drawn), "no smcp: the face has no small ø");
        assert_eq!(drawn.font_size, Some(px(t.body_size * t.small_caps)));
        assert_eq!(drawn.baseline_shift, px(0.0));
    });
}

#[test]
fn a_face_with_superiors_for_some_digits_only_draws_every_superscript_digit() {
    let text = "x0 x1 x2 x3 x4 x5 x6 x7 x8 x9";
    let digits: Vec<std::ops::Range<usize>> = (0..10).map(|k| 3 * k + 1..3 * k + 2).collect();
    let doc = document(text, &digits, builtin::SUPERSCRIPT);
    shaped(&doc, stand_in_family(), |t, layout, shaped, system| {
        for digit in FULL_SUPERIORS.chars() {
            let run = run_of(shaped, &digit.to_string());
            assert!(
                !has(&system.font(run.font_id), "sups"),
                "{digit} took the face's superior though the face has superiors for 1 to 4 only"
            );
            assert_eq!(run.font_size, Some(px(t.superscript.size(t.body_size))));
            assert_eq!(run.baseline_shift, px(t.superscript.rise(t.body_size)));
        }
        let laid = layout.block_layout(0).expect("laid out");
        let baseline = laid.baseline_y(0.0, 0);
        let rise = -t.superscript.rise(t.body_size);
        let wrong: Vec<(usize, f32)> = row_glyphs(laid, 0.0, 0)
            .enumerate()
            .filter(|(k, _)| k % 3 == 1)
            .map(|(k, glyph)| (k, glyph.y - baseline))
            .filter(|(_, y)| (y - rise).abs() >= 0.01)
            .collect();
        assert!(wrong.is_empty(), "digits not raised by {rise}: {wrong:?}");
    });
}

#[test]
fn a_face_with_superiors_for_every_digit_sets_a_run_it_covers_with_its_own() {
    let text = "x12 y15 z1a";
    let doc = document(text, &[1..3, 5..7, 9..11], builtin::SUPERSCRIPT);
    shaped(
        &doc,
        Typography::with_family(FULL_FAMILY, None),
        |t, _, shaped, system| {
            let sups = |run: FontRun| has(&system.font(run.font_id), "sups");
            for piece in ["12", "15"] {
                let own = run_of(shaped, piece);
                assert!(sups(own), "{piece}: the face's sups glyphs");
                assert_eq!((own.font_size, own.baseline_shift), (None, px(0.0)));
            }
            let mixed = run_of(shaped, "1a");
            assert!(!sups(mixed), "no sups: the face has no superior a");
            assert_eq!(mixed.font_size, Some(px(t.superscript.size(t.body_size))));
        },
    );
}

fn features_of(font: &Font) -> Vec<(&str, u32)> {
    let mut features: Vec<(&str, u32)> = font
        .features
        .0
        .iter()
        .map(|(tag, value)| (tag.as_str(), *value))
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
