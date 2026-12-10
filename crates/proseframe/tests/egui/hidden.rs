use crate::egui::common;

use std::rc::Rc;

use common::context;
use proseframe::egui::EditorWidget;
use proseframe::egui::fonts;
use proseframe::egui::shaper::{EguiLine, EguiShaper};
use proseframe::engine::SurfaceConfig;
use proseframe::engine::hidden::{HiddenRange, HiddenText, Placeholder};
use proseframe::model::{Contents, testing};

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

fn laid_out_text(widget: &EditorWidget) -> String {
    let block = widget.layout().block_layout(0).expect("laid out").clone();
    block
        .paint
        .iter()
        .map(|paint| {
            let line = paint.line.downcast::<EguiLine>().expect("egui's own line");
            line.galley.job.text.clone()
        })
        .collect()
}

#[test]
fn hidden_text_is_not_in_egui_s_text_and_a_placeholder_is_no_break_spaces() {
    let mut doc = testing::fresh();
    doc.insert(1, "so um we went").unwrap();
    doc.take_changes();
    let ctx = context();
    let (doc, mut widget) = common::mounted(doc, SurfaceConfig::rich_text(), &ctx);
    let shaper = EguiShaper::new(ctx, fonts::typography());

    common::engine(&doc, |editor| {
        editor.set_hidden_text("um", Rc::new(Fixed(vec![HiddenRange::omitted(4..7)])))
    });
    widget.prepare(&shaper, (600.0, 400.0));
    assert_eq!(laid_out_text(&widget), "so we went");

    common::engine(&doc, |editor| {
        editor.set_hidden_text(
            "um",
            Rc::new(Fixed(vec![
                HiddenRange::omitted(4..7).with_placeholder(Placeholder::inline(30.0, "uh")),
            ])),
        )
    });
    widget.prepare(&shaper, (600.0, 400.0));
    let text = laid_out_text(&widget);
    assert!(
        text.starts_with("so \u{a0}") && text.ends_with("\u{a0}we went"),
        "{text:?}"
    );
}
