#![cfg(feature = "gpui")]

use crate::support::paragraphs;
use crate::view_common::geometry;
use crate::view_common::right_to_left;

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{
    AppContext, Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId,
    HeadlessAppContext, IntoElement, LineLayout, NoopTextSystem, Pixels, PlatformTextSystem,
    Render, RenderGlyphParams, ShapedGlyph, ShapedRun, Size, TextRenderingMode, Window, div, point,
    px, size,
};
use proseframe::engine::SurfaceConfig;
use proseframe::extension::layout::DocumentLayout;
use proseframe::gpui::shaper::{GpuiLine, GpuiShaper};
use proseframe::view::Theme;
use proseframe::view::clock::ManualClock;
use proseframe::view::typography::Typography;

use right_to_left::{ARABIC, HEBREW, MIXED, MIXED_RTL_BASE, long_hebrew, visual_order};

struct VisualOrderTextSystem(NoopTextSystem);

impl PlatformTextSystem for VisualOrderTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.0.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
        self.0.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.0.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        self.0.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut line = self.0.layout_line(text, font_size, runs);
        let mut runs: Vec<ShapedRun> = std::mem::take(&mut line.runs);
        let template = runs.first().cloned();
        let logical: Vec<ShapedGlyph> = runs.drain(..).flat_map(|run| run.glyphs).collect();
        let advance = |k: usize| {
            let next = logical.get(k + 1).map_or(line.width, |g| g.position.x);
            next - logical[k].position.x
        };
        let mut x = px(0.0);
        let glyphs: Vec<ShapedGlyph> = visual_order(text)
            .into_iter()
            .filter_map(|byte| logical.iter().position(|g| g.index == byte))
            .map(|k| {
                let mut glyph = logical[k].clone();
                glyph.position = point(x, px(0.0));
                x += advance(k);
                glyph
            })
            .collect();
        if let Some(mut run) = template.filter(|_| !glyphs.is_empty()) {
            run.font_id = FontId(0);
            run.glyphs = gpui::ShapedGlyphs::from_vec(glyphs);
            line.runs.push(run);
        }
        line
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }
}

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

fn typography() -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_size = 10.0;
    t.body_line_height = 20.0;
    t.block_gap = 10.0;
    t
}

fn with_shaper(f: impl FnOnce(&GpuiShaper<'_>, &mut gpui::App)) {
    let mut cx = HeadlessAppContext::new(Arc::new(VisualOrderTextSystem(NoopTextSystem)));
    let window = cx
        .open_window(size(px(800.0), px(600.0)), |_, cx| cx.new(|_| Blank))
        .expect("a headless window");
    cx.update_window(window.into(), |_, window, cx| {
        let shaper = GpuiShaper {
            window,
            typography: typography(),
        };
        f(&shaper, cx);
    })
    .expect("the window is there");
}

#[test]
fn right_to_left_paragraphs_shaped_by_gpui_keep_carets_hit_tests_and_selections_consistent() {
    let long = long_hebrew(60);
    let mixed_long = format!("{MIXED} {long} {MIXED_RTL_BASE} done.");
    let doc = paragraphs(&[
        HEBREW,
        ARABIC,
        MIXED,
        MIXED_RTL_BASE,
        &long,
        &mixed_long,
        "",
        "plain",
    ]);
    with_shaper(|shaper, _| {
        for width in [2000.0, 400.0, 250.0, 150.0, 60.0, 7.0] {
            let mut layout = DocumentLayout::new(typography());
            layout.set_width(width);
            layout.sync(&doc);
            geometry::rows_tile(&mut layout, &doc, shaper)
                .unwrap_or_else(|e| panic!("{width}: {e}"));
            geometry::distinct_carets(&mut layout, &doc, shaper)
                .unwrap_or_else(|e| panic!("{width}: {e}"));
            geometry::carets_round_trip(&mut layout, &doc, shaper)
                .unwrap_or_else(|e| panic!("{width}: {e}"));
            for block in 0..doc.block_count() {
                let laid_out = layout.ensure_block(&doc, block, shaper);
                for paint in &laid_out.paint {
                    let line = paint.line.downcast::<GpuiLine>().expect("GPUI's own line");
                    assert_eq!(
                        line.line().wrap_boundaries().len() + 1,
                        paint.rows,
                        "{width}: block {block} paints as many rows as it has"
                    );
                }
            }
        }
    });
}

#[test]
fn a_frame_over_right_to_left_paragraphs_does_not_panic() {
    let long = long_hebrew(60);
    with_shaper(|shaper, cx| {
        for width in [400.0, 250.0, 150.0, 90.0] {
            let doc = crate::mounted::handle(
                paragraphs(&[&long, MIXED, HEBREW]),
                SurfaceConfig::rich_text(),
                &ManualClock::new(0),
            );
            let view = cx.new(|cx| crate::mounted::view(&doc, typography(), cx));
            let bounds = Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(width), px(600.0)),
            };
            view.update(cx, |view, _| {
                let prepaint = view.prepaint_with(bounds, Theme::light(), shaper, true);
                assert!(
                    !prepaint.blocks.is_empty(),
                    "{width}: the paragraphs are on screen"
                );
                let _ = view.execute(proseframe::engine::Command::SelectAll);
                view.prepaint_with(bounds, Theme::light(), shaper, true);
            });
        }
    });
}
