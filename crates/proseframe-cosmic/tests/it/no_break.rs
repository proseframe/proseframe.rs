use crate::common;

use std::rc::Rc;

use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::{AtomInfo, InlineRenderer, MeasureText, Painter};
use proseframe::model::{Document, MarkSpec, Payload, Range, Schema, testing};
use proseframe::view::Rect;

use common::shaper;

struct FixedWidth(f32);

impl InlineRenderer for FixedWidth {
    fn measure(&self, _atom: &AtomInfo<'_>, _text: &dyn MeasureText) -> f32 {
        self.0
    }

    fn paint(&self, _atom: &AtomInfo<'_>, _bounds: Rect, _painter: &mut dyn Painter) {}
}

const SENTINEL_OFFSET: usize = 20;

fn doc_with_atom() -> Document {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("tag").atomic()).unwrap();
    let mut doc = testing::fresh_with_schema(schema);
    doc.insert(1, "Supercalifragilistic and more words after it")
        .unwrap();
    doc.insert_atom(
        1 + SENTINEL_OFFSET,
        "tag",
        &Payload::new().with("text", "cite"),
    )
    .unwrap();
    doc.take_changes();
    doc
}

#[test]
fn an_inline_atom_is_whole_on_one_row_at_every_width() {
    let shaper = shaper();
    let doc = doc_with_atom();
    for width in 20..=600 {
        let width = width as f32;
        let mut layout = DocumentLayout::new(shaper.typography.clone());
        layout.set_width(width);
        layout.set_inline_renderer("tag", Rc::new(FixedWidth(60.0)));
        layout.sync(&doc);
        let block = layout.ensure_block(&doc, 0, &shaper);
        assert_eq!(
            layout.no_break_violations(),
            0,
            "a row ended inside the atom at width {width}: {:?}",
            block
                .fragments
                .iter()
                .map(|f| f.byte_range.clone())
                .collect::<Vec<_>>()
        );
        let rows: Vec<usize> = (0..block.fragments.len())
            .filter(|row| block.fragments[*row].char_range.contains(&SENTINEL_OFFSET))
            .collect();
        assert_eq!(rows.len(), 1, "the chip is on one row at width {width}");
        let (row, x0, x1) = block.atom_box(SENTINEL_OFFSET).expect("the atom has a box");
        assert_eq!(row, rows[0], "the box is on the sentinel's row");
        assert!(x1 - x0 > 0.0, "the chip has no width at width {width}");

        let at = 1 + SENTINEL_OFFSET;
        let rects = layout.rects_for_range(&doc, Range::new(at, at + 1), &shaper);
        assert_eq!(rects.len(), 1, "one rectangle at width {width}");
        assert_eq!(rects[0].y, row as f32 * block.style.line_height);
        assert!(
            (rects[0].x - (block.text_x + x0)).abs() < 0.01
                && (rects[0].width - (x1 - x0)).abs() < 0.01,
            "the rectangle is not the chip at width {width}"
        );

        let hit = layout.position_for_point(
            &doc,
            block.text_x + (x0 + x1) / 2.0,
            (row as f32 + 0.5) * block.style.line_height,
            &shaper,
        );
        assert!(
            hit == at || hit == at + 1,
            "a click on the chip landed at {hit} at width {width}"
        );
    }
}
