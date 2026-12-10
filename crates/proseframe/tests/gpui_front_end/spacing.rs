#![cfg(feature = "gpui-fork-runs")]

use std::borrow::Cow;
use std::sync::Arc;

use gpui::{
    AppContext, Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId,
    HeadlessAppContext, IntoElement, LineLayout, NoopTextSystem, Pixels, PlatformTextSystem,
    Render, RenderGlyphParams, Size, TextRenderingMode, Window, div, px, size,
};
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::DocumentLayout;
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::model::{Document, testing};
use proseframe::view::typography::{TabSize, TextSpacing, Typography};

struct Kerned(NoopTextSystem);

impl PlatformTextSystem for Kerned {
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
        let mut ends = Vec::new();
        let mut end = 0;
        for run in runs {
            end += run.len;
            ends.push((end, run.letter_spacing));
        }
        let spacing_at = |byte: usize| {
            ends.iter()
                .find(|(end, _)| byte < *end)
                .map_or(px(0.0), |(_, spacing)| *spacing)
        };
        let mut added = px(0.0);
        for glyph in line.runs.iter_mut().flat_map(|run| run.glyphs.iter_mut()) {
            glyph.position.x += added;
            added += spacing_at(glyph.index);
        }
        line.width += added;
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

fn document(text: &str) -> Document {
    let mut doc = testing::fresh();
    doc.insert(doc.len(), text).unwrap();
    doc.take_changes();
    doc
}

fn spaced(spacing: TextSpacing) -> Typography {
    let mut t = Typography::with_family("Mono", None);
    t.body_spacing = spacing;
    t
}

fn advances(t: Typography, doc: &Document) -> (Vec<f32>, Vec<f32>) {
    let mut cx = HeadlessAppContext::new(Arc::new(Kerned(NoopTextSystem)));
    let window = cx
        .open_window(size(px(800.0), px(600.0)), |_, cx| cx.new(|_| Blank))
        .expect("a headless window");
    cx.update_window(window.into(), |_, window, _| {
        let shaper = GpuiShaper {
            window,
            typography: t.clone(),
        };
        let mut layout = DocumentLayout::new(t);
        layout.set_width(800.0);
        layout.sync(doc);
        layout.layout_all(doc, &shaper);
        let laid = layout.block_layout(0).expect("laid out");
        let row = &laid.fragments[0];
        let carets = row.xs.windows(2).map(|w| w[1] - w[0]).collect();
        let glyphs: Vec<f32> = row_glyphs(laid, 0.0, 0)
            .map(|glyph| glyph.x - laid.text_x)
            .collect();
        (carets, glyphs)
    })
    .expect("the window is there")
}

#[test]
fn gpui_sets_each_letter_and_each_space_with_its_own_spacing_and_paints_glyphs_at_their_carets() {
    let text = "ab cd ef";
    let doc = document(text);
    let spacing = TextSpacing {
        letter: 0.1,
        word: 0.5,
    };
    let size = Typography::default().body_size;
    let (plain, _) = advances(spaced(TextSpacing::default()), &doc);
    let (spaced, glyphs) = advances(spaced(spacing), &doc);
    let mut caret = 0.0;
    for (i, ch) in text.chars().enumerate() {
        let word = if ch == ' ' { spacing.word * size } else { 0.0 };
        let want = plain[i] + spacing.letter * size + word;
        assert!(
            (spaced[i] - want).abs() < 0.01,
            "{ch:?} advances {}, not {want}",
            spaced[i]
        );
        assert!(
            (glyphs[i] - caret).abs() < 0.01,
            "{ch:?} is painted at {}, its caret is at {caret}",
            glyphs[i]
        );
        caret += spaced[i];
    }
}

#[test]
fn gpui_ends_each_tab_at_its_stop_and_paints_the_text_after_it_at_its_caret() {
    let text = "ab\tc\tdefgh\ti";
    let (space, _) = advances(spaced(TextSpacing::default()), &document(" "));
    let mut t = spaced(TextSpacing::default());
    t.tab_size = TabSize::Spaces(3.0);
    let interval = 3.0 * space[0];
    let (advance, glyphs) = advances(t, &document(text));
    let mut caret = 0.0;
    for (i, ch) in text.chars().enumerate() {
        assert!(
            (glyphs[i] - caret).abs() < 0.01,
            "{ch:?} is painted at {}, its caret is at {caret}",
            glyphs[i]
        );
        caret += advance[i];
        if ch == '\t' {
            let stops = caret / interval;
            assert!(
                (stops - stops.round()).abs() < 0.001 && stops.round() >= 1.0,
                "the tab at {i} ends at {caret}, not on a stop every {interval}"
            );
        }
    }
}
