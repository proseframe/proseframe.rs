use crate::egui::common;

use std::rc::Rc;

use proseframe::adapter::front_end::shaper::ShapeRequest;
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::{Shaper, StyledRun};
use proseframe::extension::{AtomInfo, InlineRenderer, MeasureText};
use proseframe::model::{Document, MarkSpec, Payload, Schema};
use proseframe::view::theme::MarkColors;

use common::shaper;

struct FixedWidth(f32);

impl InlineRenderer for FixedWidth {
    fn measure(&self, _atom: &AtomInfo<'_>, _text: &dyn MeasureText) -> f32 {
        self.0
    }

    fn paint(
        &self,
        _atom: &AtomInfo<'_>,
        _bounds: proseframe::view::Rect,
        _painter: &mut dyn proseframe::extension::Painter,
    ) {
    }
}

const SENTINEL_OFFSET: usize = 20;

fn doc_with_atom() -> Document {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("mention").atomic()).unwrap();
    let mut doc = Document::with_schema(schema);
    doc.insert(1, "Supercalifragilistic and more words after it")
        .unwrap();
    doc.insert_atom(
        1 + SENTINEL_OFFSET,
        "mention",
        &Payload::new().with("text", "cite"),
    )
    .unwrap();
    doc.take_changes();
    doc
}

#[test]
fn the_geometry_around_a_moved_atom_follows_the_chip() {
    let shaper = shaper();
    let doc = doc_with_atom();
    let at = 1 + SENTINEL_OFFSET;
    for width in 20..=600 {
        let width = width as f32;
        let mut layout = DocumentLayout::new(common::typography());
        layout.set_width(width);
        layout.set_inline_renderer("mention", Rc::new(FixedWidth(60.0)));
        layout.sync(&doc);
        let block = layout.ensure_block(&doc, 0, &shaper);
        let (row, x0, x1) = block.atom_box(SENTINEL_OFFSET).expect("the atom has a box");
        let line_height = block.style.line_height;
        let text_x = block.text_x;
        let top = row as f32 * line_height;

        let rects =
            layout.rects_for_range(&doc, proseframe::model::Range::new(at, at + 1), &shaper);
        assert_eq!(rects.len(), 1, "one rectangle at width {width}");
        assert_eq!(rects[0].y, top, "the rectangle is on the chip's row");
        assert!(
            (rects[0].x - (text_x + x0)).abs() < 0.01 && (rects[0].width - (x1 - x0)).abs() < 0.01,
            "the rectangle is not the chip at width {width}: {:?} against {:?}",
            (rects[0].x, rects[0].width),
            (text_x + x0, x1 - x0)
        );

        for pos in [at, at + 1] {
            let caret = layout.bounds_for_position(&doc, pos, &shaper);
            if caret.y == top {
                assert!(
                    (caret.x - (text_x + x0)).abs() < 0.01
                        || (caret.x - (text_x + x1)).abs() < 0.01,
                    "the caret at {pos} is inside the chip at width {width}"
                );
            }
        }

        let hit = layout.position_for_point(
            &doc,
            text_x + (x0 + x1) / 2.0,
            top + line_height / 2.0,
            &shaper,
        );
        assert!(
            hit == at || hit == at + 1,
            "a click on the chip landed at {hit} at width {width}"
        );
    }
}

#[test]
fn a_joined_row_has_the_positions_of_an_unwrapped_one() {
    let shaper = shaper();
    let text = "Supercalifragilistic\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}\u{00A0}expialidocious";
    let runs = [StyledRun::plain(text.len())];
    let glue = [glue_range(text)];
    let request = |wrap_width: f32| ShapeRequest {
        text,
        runs: &runs,
        font_size: 18.0,
        line_height: 31.5,
        bold: false,
        mono: false,
        ink: proseframe::view::theme::Color::rgb(0x11_11_11),
        marks: MarkColors::default(),
        wrap_width,
        scale: common::PIXELS_PER_POINT,
        direction: proseframe::model::TextDirection::Auto,
        no_break: &glue,
    };
    let wide = shaper.shape(&request(10_000.0));
    let joined = shaper.shape(&request(90.0));
    let from = text[..glue[0].start].chars().count();
    let to = text[..glue[0].end].chars().count();
    let row = joined
        .fragments
        .iter()
        .find(|f| f.char_range.contains(&from))
        .expect("a row holds the glue run");
    assert!(
        row.char_range.end >= to,
        "the whole glue run is on one row: {:?}",
        row.char_range
    );
    let reference = &wide.fragments[0].xs;
    let base = row.xs[from - row.char_range.start];
    for i in from..=to {
        let x = row.xs[i - row.char_range.start] - base;
        let want = reference[i] - reference[from];
        assert!(
            (x - want).abs() <= 1.0 / common::PIXELS_PER_POINT + 1e-3,
            "character {i} of the joined row is at {x}, unwrapped it is at {want}"
        );
    }
}

fn glue_range(text: &str) -> std::ops::Range<usize> {
    let start = text.find('\u{00A0}').expect("a run of no-break spaces");
    let end = text.rfind('\u{00A0}').unwrap() + '\u{00A0}'.len_utf8();
    start..end
}
