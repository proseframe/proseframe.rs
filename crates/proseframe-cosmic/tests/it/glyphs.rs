use crate::common;

#[cfg(feature = "automerge")]
use common::article;
use common::{every_row, layout_for, marks_document, shaper};
use proseframe::adapter::front_end::row_glyphs;
use proseframe::extension::layout::BlockLayout;

const WIDTH: f32 = 700.0;

fn walk(block: &BlockLayout) -> Vec<(usize, proseframe::extension::glyphs::PositionedGlyph)> {
    (0..block.rows())
        .flat_map(|row| row_glyphs(block, 0.0, row).map(move |g| (row, g)))
        .collect()
}

fn check(block: &BlockLayout, what: &str) {
    let text = &block.text;
    let mut seen: Vec<(usize, usize)> = Vec::new();
    for (row, glyph) in walk(block) {
        assert!(
            glyph.byte_index < text.len().max(1),
            "{what}: byte {} is past the {}-byte text",
            glyph.byte_index,
            text.len()
        );
        assert!(
            text.is_char_boundary(glyph.byte_index),
            "{what}: byte {} starts no character of {text:?}",
            glyph.byte_index
        );
        let frag = block
            .fragments
            .iter()
            .find(|f| f.byte_range.contains(&glyph.byte_index));
        if let Some(frag) = frag {
            assert_eq!(
                frag.row, row,
                "{what}: the glyph at byte {} is on row {row} but its \
                 character is on row {}",
                glyph.byte_index, frag.row
            );
        }
        assert!(glyph.font_size > 0.0, "{what}: the glyph has a size");
        seen.push((row, glyph.byte_index));
    }
    let mut sorted = seen.clone();
    sorted.sort();
    let before = sorted.len();
    sorted.dedup();
    assert_eq!(
        before,
        sorted.len(),
        "{what}: a glyph was yielded twice for one byte of one row"
    );
}

fn check_positions(block: &BlockLayout, what: &str) {
    for row in 0..block.rows() {
        let glyphs: Vec<_> = row_glyphs(block, 0.0, row).collect();
        let Some(first) = glyphs.first() else {
            continue;
        };
        let left = block.text_x + block.fragments[row].xs[0];
        assert!(
            (first.x - left).abs() < 2.0,
            "{what}: row {row} starts at {} rather than the row's left \
             edge {left}",
            first.x,
        );
        let baseline = block.baseline_y(0.0, row);
        for glyph in &glyphs {
            assert!(
                (glyph.y - baseline).abs() < block.style.line_height,
                "{what}: a glyph of row {row} is {} from the baseline {baseline}",
                glyph.y - baseline
            );
        }
        for pair in glyphs.windows(2) {
            assert!(
                pair[1].x >= pair[0].x - 0.01 || pair[1].byte_index < pair[0].byte_index,
                "{what}: row {row} goes backwards without reordering"
            );
        }
    }
}

#[test]
fn every_block_enumerates_cleanly() {
    #[allow(unused_mut)]
    let mut rows = vec![("marks", (marks_document(), usize::MAX, 1))];
    #[cfg(feature = "automerge")]
    rows.push(("article", (article(), 80, 2000)));
    let shaper = shaper();
    every_row(rows, |name, (doc, blocks, fewest)| {
        for indent in [0.0, 36.0] {
            let mut typography = shaper.typography.clone();
            typography.first_line_indent = indent;
            let mut layout = layout_for(&doc, WIDTH, typography);
            let mut glyphs = 0;
            for i in 0..doc.block_count().min(blocks) {
                let block = layout.ensure_block(&doc, i, &shaper);
                let what = format!("{name} block {i} indented {indent}");
                check(&block, &what);
                check_positions(&block, &what);
                glyphs += walk(&block).len();
            }
            assert!(glyphs >= fewest, "only {glyphs} glyphs were enumerated");
        }
    });
}

#[test]
fn the_placeholders_of_an_inline_atom_are_not_yielded() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    let index = (0..doc.block_count())
        .find(|i| {
            let block = layout.ensure_block(&doc, *i, &shaper);
            block.atoms.len() >= 2
        })
        .expect("a block with two inline atoms");
    let block = layout.ensure_block(&doc, index, &shaper);
    let placeholders: usize = block.atoms.iter().map(|a| a.placeholders).sum();
    assert!(placeholders > 2, "the atoms were shaped as placeholders");

    let glyphs = walk(&block);
    let sentinels = block.atoms.len();
    let chars = block.text.chars().count();
    assert!(
        glyphs.len() + sentinels <= chars + 2,
        "{} glyphs for {chars} characters: the placeholders were yielded",
        glyphs.len()
    );
    check(&block, "the atom block");
    let mut bytes: Vec<usize> = glyphs.iter().map(|(_, g)| g.byte_index).collect();
    bytes.sort();
    let before = bytes.len();
    bytes.dedup();
    assert_eq!(before, bytes.len(), "two glyphs claimed one character");
}

#[test]
fn a_hard_break_beside_an_atom_keeps_its_byte_indices() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    let index = (0..doc.block_count())
        .find(|i| {
            let block = layout.ensure_block(&doc, *i, &shaper);
            !block.atoms.is_empty() && block.text.contains('\n')
        })
        .expect("a block with a hard break beside an atom");
    let block = layout.ensure_block(&doc, index, &shaper);
    assert!(block.rows() >= 2, "the break made a second row");
    check(&block, "the break-beside-an-atom block");

    let break_at = block.text.find('\n').unwrap();
    let after: Vec<_> = (0..block.rows())
        .flat_map(|row| row_glyphs(&block, 0.0, row))
        .filter(|g| g.byte_index > break_at)
        .collect();
    assert!(!after.is_empty(), "there are glyphs after the break");
    for glyph in &after {
        assert!(
            glyph.byte_index < block.text.len(),
            "a glyph after the break ran past the block's text"
        );
    }
}

#[test]
fn a_row_that_does_not_exist_is_empty() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    let block = layout.ensure_block(&doc, 0, &shaper);
    assert_eq!(row_glyphs(&block, 0.0, block.rows() + 5).count(), 0);
}

#[test]
fn every_glyph_names_a_face_the_block_recorded() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    for i in 0..doc.block_count() {
        let block = layout.ensure_block(&doc, i, &shaper);
        for (_, glyph) in walk(&block) {
            let face = block
                .fonts
                .iter()
                .find(|f| f.id == glyph.font)
                .unwrap_or_else(|| panic!("block {i} recorded no face for {:?}", glyph.font));
            assert!(
                !face.font.family.is_empty(),
                "block {i}: the face for {:?} has a family",
                glyph.font
            );
            assert!(
                shaper.registry().find(&face.font).is_some(),
                "block {i}: the registry can cut outlines for {:?}",
                face.font
            );
        }
    }
}

#[test]
fn the_painted_first_line_starts_at_the_indent_and_the_line_after_a_break_does_not() {
    let mut shaper = shaper();
    shaper.typography.first_line_indent = 36.0;
    shaper.typography.indent_openings = true;
    let mut doc = proseframe::model::testing::fresh();
    doc.insert(1, "Wren crossed\nWren crossed").unwrap();
    doc.take_changes();
    let mut surface = proseframe_cosmic::render::Surface::new(
        doc,
        shaper,
        proseframe::view::theme::Theme::light(),
        (400.0, 200.0),
    );
    let pixmap = surface.render();
    let background = pixmap.pixel(0, 0).expect("a pixel");
    let laid = surface.layout.block_layout(0).expect("laid out").clone();
    let top = surface.layout.typography().padding + laid.text_y;
    let scale = pixmap.height() as f32 / 200.0;
    let ink_left = |row: usize| {
        let (y0, y1) = (top + laid.row_top(row), top + laid.row_top(row + 1));
        let (y0, y1) = ((y0 * scale) as u32, (y1 * scale) as u32);
        (0..pixmap.width())
            .find(|&x| (y0..y1).any(|y| pixmap.pixel(x, y) != Some(background)))
            .map(|x| x as f32 / scale)
            .expect("ink on the row")
    };
    assert_eq!(laid.rows(), 2);
    let set_in = ink_left(0) - ink_left(1);
    assert!(
        (set_in - 36.0).abs() <= 1.0,
        "the first line is set in {set_in}"
    );
}
