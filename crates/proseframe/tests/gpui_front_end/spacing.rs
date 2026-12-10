use std::sync::Arc;

use gpui::{
    AppContext, HeadlessAppContext, IntoElement, NoopTextSystem, Render, Window, div, px, size,
};
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::DocumentLayout;
use proseframe::gpui::shaper::GpuiShaper;
use proseframe::model::{Document, testing};
use proseframe::view::typography::{TabSize, TextSpacing, Typography};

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
    let mut cx = HeadlessAppContext::new(Arc::new(NoopTextSystem));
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
