use crate::egui::common;

use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::egui::shaper::EguiShaper;
use proseframe::extension::MeasureText;
use proseframe::extension::inline::{InlineNodeInfo, InlineNodeView};
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Document, InlineSpec, Schema, TokenRole, testing};

struct Asks(f32);

impl InlineNodeView for Asks {
    fn token_width(&self, _: &InlineNodeInfo<'_>, _: TokenRole, _: &dyn MeasureText) -> f32 {
        self.0
    }
}

fn doc_with(text: &str, wrap: &[(usize, usize)]) -> Document {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("footnote"))
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, text).unwrap();
    for &(start, end) in wrap.iter().rev() {
        doc.wrap_inline(start..end, "footnote", &BTreeMap::new())
            .unwrap();
    }
    doc.take_changes();
    doc
}

#[test]
fn the_slack_is_under_one_placeholder_at_the_default_body_size() {
    let typography = common::typography();
    assert_eq!(typography.body_size, 16.0, "the default body size");
    let doc = doc_with("See the note here.", &[(5, 13)]);
    for scale in [1.0, 2.0] {
        let shaper = EguiShaper::new(common::context_at(scale), typography.clone());
        let mut worst: f32 = 0.0;
        let mut least: f32 = f32::MAX;
        let mut unit = 0.0;
        for k in 1..=400 {
            let asked = k as f32 * 0.1;
            let mut layout = DocumentLayout::new(typography.clone());
            layout.set_width(800.0);
            layout.set_inline_view("footnote", Rc::new(Asks(asked)));
            layout.sync(&doc);
            let block = layout.ensure_block(&doc, 0, &shaper);
            for token in &block.tokens {
                let (_, x0, x1) = block.token_room(token.offset).unwrap();
                let room = x1 - x0;
                let slack = room - asked;
                unit = token.unit;
                let pixel = 1.0 / scale + 1e-3;
                assert!(
                    slack > -pixel,
                    "{asked} px got {room} at {scale}x, {} of {}",
                    token.placeholders,
                    token.unit
                );
                assert!(
                    slack < token.unit + pixel,
                    "{asked} px got {room} at {scale}x, {} of {}",
                    token.placeholders,
                    token.unit
                );
                assert!((room - token.placeholders as f32 * token.unit).abs() < pixel);
                worst = worst.max(slack);
                least = least.min(slack);
            }
        }
        println!(
            "{scale}x: placeholder {unit:.3} px, slack {least:.3}..{worst:.3} px over 0.1..40 px asked"
        );
    }
}
