use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{BlockType, testing};

use super::{Case, Driver, DriverExt, SIZE};
use crate::view_common::geometry;
use crate::view_common::right_to_left::{ARABIC, HEBREW, MIXED, MIXED_RTL_BASE, long_hebrew};

pub(super) const CASES: &[(&str, Case)] = &[(
    "right_to_left_paragraphs_keep_carets_hit_tests_and_selections_consistent",
    right_to_left_paragraphs_keep_carets_hit_tests_and_selections_consistent,
)];

pub fn right_to_left_paragraphs_keep_carets_hit_tests_and_selections_consistent(
    d: &mut dyn Driver,
) {
    let long = long_hebrew(40);
    let mixed_long = format!("{MIXED} {long} {MIXED_RTL_BASE} done.");
    let texts = [
        HEBREW,
        ARABIC,
        MIXED,
        MIXED_RTL_BASE,
        &long,
        &mixed_long,
        "",
        "plain",
    ];
    let mut doc = testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        if !text.is_empty() {
            doc.insert(doc.len(), text).unwrap();
        }
    }
    doc.take_changes();
    d.open(super::typing::paragraph(""), SIZE);
    d.with_layout(|layout, _, shaper| {
        let typography = layout.typography().clone();
        for width in [900.0, 300.0, 120.0, 60.0, 8.0] {
            let mut layout = DocumentLayout::new(typography.clone());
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
                assert!(
                    laid_out
                        .fragments
                        .iter()
                        .skip(1)
                        .all(|f| !f.char_range.is_empty()),
                    "{width}: block {block} has an empty row: {:?}",
                    laid_out.fragments
                );
            }
        }
    });
}
