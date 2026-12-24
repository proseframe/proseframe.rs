use crate::common;

#[cfg(feature = "automerge")]
use common::article;
use common::{layout_for, marks_document, shaper};
use proseframe::extension::layout::Affinity;
use proseframe::extension::shaper::{Shaper, StyledRun};
use proseframe::model::{Mark, Range, builtin, testing};

const WIDTH: f32 = 700.0;

#[test]
fn caret_rectangles_round_trip_through_hit_testing() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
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
    for (pos, back) in &wrong {
        let up = layout.bounds_for_position(&doc, *pos, &shaper);
        let down = layout.bounds_for_position(&doc, *back, &shaper);
        assert!(
            (up.y - down.y).abs() > 1.0 || (up.x - down.x).abs() < 1.0,
            "hit testing moved position {pos} to {back} within one row"
        );
    }
    assert!(
        wrong.len() * 20 < checked,
        "hit testing disagreed on {} of {checked} positions: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

#[test]
#[cfg(feature = "automerge")]
fn every_point_of_the_article_lands_on_a_row_it_is_inside() {
    let shaper = shaper();
    let doc = article();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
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
fn selection_rectangles_cover_the_characters_they_span() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    let mut checked = 0;
    for start in (1..doc.len().min(400)).step_by(17) {
        let end = (start + 9).min(doc.len());
        if end <= start {
            continue;
        }
        let rects = layout.rects_for_range(&doc, Range::new(start, end), &shaper);
        if rects.is_empty() {
            continue;
        }
        for pos in start..end {
            let left = layout.bounds_for_position(&doc, pos, &shaper);
            let right = layout.bounds_for_position(&doc, pos + 1, &shaper);
            if left.height == 0.0 || (left.y - right.y).abs() > 0.01 {
                continue;
            }
            let x = (left.x + right.x) / 2.0;
            let y = left.y + left.height / 2.0;
            let covered = rects.iter().any(|r| {
                y >= r.y - 0.5
                    && y <= r.y + r.height + 0.5
                    && x >= r.x - 0.5
                    && x <= r.x + r.width + 0.5
            });
            assert!(
                covered,
                "the character at {pos} (middle {x}, {y}) is outside the \
                 rectangles for {start}..{end}: {rects:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 100, "there were characters to check");
}

#[test]
#[cfg(feature = "automerge")]
fn carets_advance_along_a_row() {
    let shaper = shaper();
    let doc = article();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    let mut previous: Option<(f32, f32)> = None;
    for pos in 1..600.min(doc.len()) {
        let rect = layout.bounds_for_position(&doc, pos, &shaper);
        if let Some((px, py)) = previous
            && (rect.y - py).abs() < 0.01
        {
            assert!(
                rect.x >= px - 0.01,
                "the caret went backwards on one row at {pos}: {px} then {}",
                rect.x
            );
        }
        previous = Some((rect.x, rect.y));
    }
}

#[test]
fn affinity_chooses_between_the_two_rows_of_a_soft_wrap() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, 260.0, shaper.typography.clone());
    let block = layout.ensure_block(&doc, 1, &shaper);
    assert!(block.fragments.len() > 2, "the paragraph wrapped");
    let frag = &block.fragments[0];
    let at = frag.char_range.end;
    let (up_row, up_x) = block.caret_at(at, Affinity::Upstream);
    let (down_row, down_x) = block.caret_at(at, Affinity::Downstream);
    assert_eq!(up_row, 0, "upstream keeps the caret on the row that ended");
    assert_eq!(down_row, 1, "downstream moves it to the row that begins");
    assert!(
        up_x > down_x,
        "{up_x} is at the row's end, {down_x} at its start"
    );
}

#[test]
#[cfg(feature = "automerge")]
fn two_layouts_of_one_document_agree() {
    let shaper = shaper();
    let doc = article();
    let mut a = layout_for(&doc, WIDTH, shaper.typography.clone());
    let mut b = layout_for(&doc, WIDTH, shaper.typography.clone());
    for i in 0..doc.block_count().min(60) {
        let la = a.ensure_block(&doc, i, &shaper);
        let lb = b.ensure_block(&doc, i, &shaper);
        assert_eq!(la.fragments, lb.fragments, "block {i} shaped the same way");
        assert_eq!(la.height, lb.height, "block {i} is the same height");
    }
    assert_eq!(a.total_height(), b.total_height());
}

#[test]
fn an_inline_atom_reserves_room_on_its_row() {
    let shaper = shaper();
    let doc = marks_document();
    let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
    let with_atoms = (0..doc.block_count())
        .find(|i| {
            let block = layout.ensure_block(&doc, *i, &shaper);
            !block.atoms.is_empty()
        })
        .expect("the document has a block with inline atoms");
    let block = layout.ensure_block(&doc, with_atoms, &shaper);
    for atom in &block.atoms {
        assert!(
            atom.default_width > 0.0,
            "the chip measured to something: {atom:?}"
        );
        assert!(
            atom.placeholders > 0,
            "the sentinel was shaped as placeholders: {atom:?}"
        );
        let placeholder = shaper.measure_run_text(
            "\u{00A0}",
            block.style.font_size,
            &StyledRun::plain(2),
            block.style.bold,
            block.style.mono,
        );
        let reserved = atom.placeholders as f32 * placeholder;
        assert!(
            reserved >= atom.requested_width - placeholder - 0.01
                && reserved <= atom.requested_width + placeholder + 0.01,
            "{reserved} placeholders' worth of room for a {} wide chip",
            atom.requested_width
        );
    }
}

#[test]
fn inline_code_is_set_at_its_fraction_of_the_size_around_it() {
    let mut doc = testing::fresh();
    doc.insert(1, "x123 y").unwrap();
    doc.set_mark(2..5, &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.take_changes();
    let widths = |code_size| {
        let mut shaper = shaper();
        shaper.typography.code_size = code_size;
        let mut layout = layout_for(&doc, WIDTH, shaper.typography.clone());
        layout.layout_all(&doc, &shaper);
        let xs = &layout.block_layout(0).expect("laid out").fragments[0].xs;
        (xs[1], xs[4] - xs[1])
    };
    let ((before, whole), (still, half)) = (widths(1.0), widths(0.5));
    assert_eq!(before, still, "the text around it keeps its size");
    assert!(
        (half - whole / 2.0).abs() < 0.1,
        "{half} is half of {whole}"
    );
}
