use crate::view::alignment::{aligned, laid_in, rows_of, spreading_anything, text};
use crate::view::proptest_config as props;
use crate::view::view_rig::docs::document;
use crate::view::view_rig::typography;

use proptest::prelude::*;
use proseframe::model::{Alignment, BlockType, Document, builtin};
use proseframe::view::typography::{TextSpacing, Typography};

const SLACK: f32 = 0.01;

pub(super) fn kinds(kinds: &[u8], texts: &[String]) -> Document {
    let blocks: Vec<(BlockType, &str)> = texts
        .iter()
        .zip(kinds.iter().cycle())
        .map(|(text, &level)| {
            let kind = if level == 0 {
                BlockType::Paragraph
            } else {
                BlockType::heading(level).unwrap()
            };
            (kind, text.as_str())
        })
        .collect();
    document(&blocks)
}

fn spacing() -> impl Strategy<Value = TextSpacing> {
    (-0.05f32..0.3, 0.0f32..1.0).prop_map(|(letter, word)| TextSpacing { letter, word })
}

fn spaced(body: TextSpacing, headings: [TextSpacing; 6]) -> Typography {
    let mut t = typography();
    t.heading_sizes = [20.0, 15.0, 12.0, 11.0, 10.0, 9.0];
    t.heading_line_heights = [30.0, 24.0, 20.0, 20.0, 16.0, 14.0];
    t.body_spacing = body;
    t.heading_spacing = headings;
    t
}

fn spacing_of(t: &Typography, doc: &Document, block: usize) -> (TextSpacing, f32) {
    let info = doc.block(block).unwrap().block;
    if info.type_name == builtin::HEADING {
        let level = info
            .int_attr("level")
            .unwrap_or(1)
            .clamp(1, 6)
            .unsigned_abs() as usize;
        (t.heading_spacing[level - 1], t.heading_sizes[level - 1])
    } else {
        (t.body_spacing, t.body_size)
    }
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn every_row_with_letter_and_word_spacing_fits_its_column(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..7, 1..4),
        width in 40.0f32..400.0,
        body in spacing(),
        headings in prop::array::uniform6(spacing()),
    ) {
        let doc = kinds(&levels, &texts);
        let layout = laid_in(&doc, width, spaced(body, headings));
        for block in 0..doc.block_count() {
            let text_width = layout.block_layout(block).unwrap().text_width;
            for (k, row) in rows_of(&layout, block).iter().enumerate() {
                prop_assert!(row.ink <= text_width + SLACK, "block {} row {} is {} wide in {}", block, k, row.ink, text_width);
            }
        }
    }

    #[test]
    fn each_character_advances_by_its_letter_spacing_and_each_space_by_its_word_spacing_too(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..7, 1..4),
        body in spacing(),
        headings in prop::array::uniform6(spacing()),
    ) {
        let doc = kinds(&levels, &texts);
        let t = spaced(body, headings);
        let wide = 100_000.0;
        let layout = laid_in(&doc, wide, t.clone());
        let plain = laid_in(&doc, wide, spaced(TextSpacing::default(), [TextSpacing::default(); 6]));
        for block in 0..doc.block_count() {
            let (spacing, size) = spacing_of(&t, &doc, block);
            let (laid, flat) = (layout.block_layout(block).unwrap(), plain.block_layout(block).unwrap());
            let chars: Vec<char> = laid.text.chars().collect();
            prop_assert_eq!(laid.fragments.len(), flat.fragments.len());
            for (row, flat_row) in laid.fragments.iter().zip(&flat.fragments) {
                for i in 0..row.char_range.len() {
                    let ch = chars[row.char_range.start + i];
                    let grew = (row.xs[i + 1] - row.xs[i]) - (flat_row.xs[i + 1] - flat_row.xs[i]);
                    let word = if ch == ' ' { spacing.word * size } else { 0.0 };
                    let want = spacing.letter * size + word;
                    prop_assert!((grew - want).abs() < SLACK, "block {} {:?} grew {} not {}", block, ch, grew, want);
                }
            }
        }
    }

    #[test]
    fn a_justified_row_with_word_spacing_still_reaches_both_edges(
        texts in prop::collection::vec(text(), 1..4),
        width in 40.0f32..400.0,
        body in spacing(),
        all in any::<bool>(),
    ) {
        let alignment = if all { Alignment::JustifyAll } else { Alignment::Justify };
        let mut t = spreading_anything();
        t.body_spacing = body;
        let mut flush_t = typography();
        flush_t.body_spacing = body;
        let doc = aligned(&texts, alignment);
        let layout = laid_in(&doc, width, t);
        let start = laid_in(&aligned(&texts, Alignment::Start), width, flush_t);
        for block in 0..doc.block_count() {
            let text_width = layout.block_layout(block).unwrap().text_width;
            for (k, (row, flush)) in rows_of(&layout, block).iter().zip(&rows_of(&start, block)).enumerate() {
                prop_assert!(row.left.abs() < SLACK, "row {} starts at the edge", k);
                if (all || !row.ends_line) && row.spaces > 0 && flush.ink < text_width {
                    prop_assert!((row.ink - text_width).abs() < SLACK, "row {} reaches the end: {} of {}", k, row.ink, text_width);
                }
            }
        }
    }
}
