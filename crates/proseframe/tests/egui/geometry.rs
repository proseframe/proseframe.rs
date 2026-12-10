use crate::egui::common;

use common::{article, layout_for, marks_document, shaper, table_document};
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::BlockLayout;
use proseframe::extension::{BlockParts, Part, PartsBlock};
use proseframe::model::Range;

const WIDTH: f32 = 700.0;

#[test]
fn caret_rectangles_round_trip_through_hit_testing() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH);
    let mut checked = 0;
    let mut wrong = Vec::new();
    for pos in 1..doc.len() {
        let rect = layout.bounds_for_position(&doc, pos, &shaper);
        if rect.width == 0.0 && rect.height == 0.0 {
            continue;
        }
        let back =
            layout.position_for_point(&doc, rect.x + 0.01, rect.y + rect.height / 2.0, &shaper);
        if back != pos {
            wrong.push((pos, back));
        }
        checked += 1;
    }
    assert!(checked > 200, "the document has positions to check");
    assert!(
        wrong.len() * 20 < checked,
        "hit testing disagreed on {} of {checked} positions: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

#[test]
fn every_point_lands_on_a_row_it_is_inside() {
    let shaper = shaper();
    let doc = article();
    let mut layout = layout_for(&doc, WIDTH);
    let height = layout.total_height();
    let mut y = 4.0;
    let mut checked = 0;
    while y < height.min(4000.0) {
        for x in [1.0f32, WIDTH / 3.0, WIDTH / 2.0, WIDTH - 1.0] {
            let pos = layout.position_for_point(&doc, x, y, &shaper);
            assert!(pos >= 1 && pos <= doc.len(), "{pos} is in the document");
            let rect = layout.bounds_for_position(&doc, pos, &shaper);
            assert!(
                rect.height > 0.0,
                "the caret for the position under ({x}, {y}) has a height"
            );
            checked += 1;
        }
        y += 7.0;
    }
    assert!(checked > 100);
}

#[test]
fn selection_rectangles_stay_inside_the_column() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH);
    let mut any = false;
    for start in (1..doc.len().min(400)).step_by(23) {
        let end = (start + 40).min(doc.len());
        if end <= start {
            continue;
        }
        for rect in layout.rects_for_range(&doc, Range::new(start, end), &shaper) {
            any = true;
            assert!(rect.width >= 0.0 && rect.height > 0.0);
            assert!(
                rect.x >= -0.5 && rect.x + rect.width <= WIDTH + 0.5,
                "a selection rectangle left the column: {rect:?}"
            );
        }
    }
    assert!(any, "some range produced rectangles");
}

#[test]
fn a_table_lays_out() {
    let shaper = shaper();
    let doc = table_document();
    let mut layout = layout_for(&doc, WIDTH);
    layout.layout_all(&doc, &shaper);
    assert!(!layout.tables().is_empty(), "the document has a table");
    for table in layout.tables() {
        assert!(table.height() > 0.0);
    }
}

fn walk(block: &BlockLayout) -> Vec<(usize, proseframe::extension::glyphs::PositionedGlyph)> {
    (0..block.rows())
        .flat_map(|row| row_glyphs(block, 0.0, row).map(move |g| (row, g)))
        .collect()
}

#[test]
fn glyph_enumeration_walks_the_lines_this_shaper_made() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH);
    layout.layout_all(&doc, &shaper);
    let mut blocks = 0;
    for index in 0..doc.block_count() {
        let Some(block) = layout.block_layout(index) else {
            continue;
        };
        if block.text.is_empty() {
            continue;
        }
        blocks += 1;
        let text = &block.text;
        let mut seen: Vec<(usize, usize)> = Vec::new();
        for (row, glyph) in walk(block) {
            assert!(
                glyph.byte_index < text.len().max(1),
                "block {index}: byte {} is past the {}-byte text",
                glyph.byte_index,
                text.len()
            );
            assert!(
                text.is_char_boundary(glyph.byte_index),
                "block {index}: byte {} starts no character of {text:?}",
                glyph.byte_index
            );
            if let Some(frag) = block
                .fragments
                .iter()
                .find(|f| f.byte_range.contains(&glyph.byte_index))
            {
                assert_eq!(
                    frag.row, row,
                    "block {index}: the glyph at byte {} is on row {row} but \
                     its character is on row {}",
                    glyph.byte_index, frag.row
                );
            }
            assert!(glyph.font_size > 0.0);
            seen.push((row, glyph.byte_index));
        }
        let mut sorted = seen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            seen.len(),
            "block {index}: a glyph was yielded twice"
        );
    }
    assert!(blocks > 5, "the document has blocks with text");
}

#[test]
fn a_glyph_names_the_face_its_run_asked_for() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH);
    layout.layout_all(&doc, &shaper);
    for index in 0..doc.block_count() {
        let Some(block) = layout.block_layout(index) else {
            continue;
        };
        assert_eq!(block.fonts.len(), proseframe::egui::shaper::FACE_COUNT);
        for (_, glyph) in walk(block) {
            assert!(
                glyph.font.0 < proseframe::egui::shaper::FACE_COUNT,
                "block {index}: unknown face {:?}",
                glyph.font
            );
        }
    }
}

struct Turns(Vec<Part>);

impl BlockParts for Turns {
    fn parts(&self, _: &PartsBlock<'_>) -> Vec<Part> {
        self.0.clone()
    }
}

#[test]
fn a_parts_rows_are_painted_on_its_rows_below_its_header_room() {
    let first = "the ferry left the pier before the tide turned and the gulls rose ";
    let mut doc = proseframe::model::testing::fresh();
    doc.insert(1, &format!("{first}it waited for the cars"))
        .unwrap();
    doc.take_changes();
    let mut d = common::Driver::new(doc);
    d.widget.layout_mut().set_block_parts(
        "turns",
        std::rc::Rc::new(Turns(vec![Part::at(first.chars().count(), 40.0)])),
    );
    d.pass(Vec::new());
    d.pass(Vec::new());
    let origin = d.widget.origin();
    let layout = d.widget.layout_mut();
    let top = layout.block_top(0);
    let laid = layout.block_layout(0).expect("laid out").clone();
    let line = laid.style.line_height;
    let header = laid.parts[0].header.translated(origin.0, origin.1 + top);
    let tops: Vec<f32> = laid
        .fragments
        .iter()
        .map(|frag| origin.1 + top + laid.text_y + laid.row_top(frag.row))
        .collect();
    let mesh_tops: Vec<f32> = d
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Mesh(mesh) if !mesh.vertices.is_empty() => Some(
                mesh.vertices
                    .iter()
                    .map(|v| v.pos.y)
                    .fold(f32::INFINITY, f32::min),
            ),
            _ => None,
        })
        .collect();
    assert!(laid.parts[0].first_row > 0 && tops.len() > laid.parts[0].first_row);
    for row_top in &tops {
        assert!(
            mesh_tops
                .iter()
                .any(|y| (*row_top..row_top + line).contains(y)),
            "a row at {row_top} is painted: {mesh_tops:?}"
        );
    }
    assert!(
        !mesh_tops
            .iter()
            .any(|y| (header.y..header.bottom()).contains(y)),
        "nothing is painted in the header room {header:?}: {mesh_tops:?}"
    );
}

#[test]
fn a_circle_or_square_marker_is_drawn_to_the_ink_of_the_face_s_own_disc() {
    use proseframe::adapter::front_end::shaper::{BulletShape, DrawnBullet};
    use proseframe::egui::shaper::EguiLine;
    use proseframe::extension::shaper::Shaper;
    use proseframe::view::theme::Color;

    let shaper = shaper();
    let ink = Color::rgb(0x55_55_55);
    let disc = shaper.shape_label("\u{2022}", None, 20.0, ink);
    let line = disc.line.as_ref().expect("the disc has ink");
    assert!(
        line.downcast::<DrawnBullet>().is_none(),
        "the disc is the face's own glyph"
    );
    let glyph = &line
        .downcast::<EguiLine>()
        .expect("an egui line")
        .galley
        .rows[0]
        .row
        .glyphs[0];
    for (label, shape) in [
        ("\u{25E6}", BulletShape::Circle),
        ("\u{25AA}", BulletShape::Square),
    ] {
        let marker = shaper.shape_label(label, None, 20.0, ink);
        let drawn = marker
            .line
            .as_ref()
            .and_then(|line| line.downcast::<DrawnBullet>())
            .unwrap_or_else(|| panic!("{label} is drawn as a shape, not a glyph"));
        assert_eq!(drawn.shape, shape);
        assert_eq!(
            (drawn.disc.width, drawn.disc.height),
            (glyph.uv_rect.size.x, glyph.uv_rect.size.y),
            "{label} is sized to the disc's ink"
        );
        assert_eq!(marker.width, disc.width, "{label} takes the disc's place");
    }
}
