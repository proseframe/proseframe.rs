use crate::view::alignment::{laid_in, text};
use crate::view::proptest_config as props;
use crate::view::spacing::kinds;
use crate::view::view_rig::{SHAPER, typography};

use proptest::prelude::*;
use proseframe::extension::layout::DocumentLayout;
use proseframe::extension::shaper::Shaper;
use proseframe::model::{BlockType, Document, testing};
use proseframe::view::typography::{TextBoxTrim, Typography};

const PIXEL: f32 = 1.0;
const SLACK: f32 = 0.01;
const TRIMS: [TextBoxTrim; 4] = [
    TextBoxTrim::None,
    TextBoxTrim::Start,
    TextBoxTrim::End,
    TextBoxTrim::Both,
];

fn trimmed(trim: TextBoxTrim, line: f32) -> Typography {
    let mut t = typography();
    t.body_line_height = line;
    t.heading_line_heights = [line * 1.5; 6];
    t.text_box_trim = trim;
    t
}

fn baselines(layout: &mut DocumentLayout, doc: &Document) -> Vec<Vec<f32>> {
    (0..doc.block_count())
        .map(|block| {
            let top = layout.block_top(block);
            let laid = layout.ensure_block(doc, block, &SHAPER);
            (0..laid.rows())
                .map(|row| laid.baseline_y(top, row))
                .collect()
        })
        .collect()
}

fn cap_height(layout: &DocumentLayout, block: usize) -> f32 {
    let style = layout.block_layout(block).unwrap().style;
    SHAPER
        .line_metrics(style.font_size, style.bold, style.mono)
        .cap_height
        .unwrap()
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn a_trimmed_page_sets_its_first_cap_height_and_its_last_baseline_on_the_content_edges_and_moves_nothing_else(
        texts in prop::collection::vec(text(), 1..4),
        levels in prop::collection::vec(0u8..7, 1..4),
        width in 40.0f32..400.0,
        line in 8.0f32..40.0,
        trim in 0usize..4,
    ) {
        let trim = TRIMS[trim];
        let doc = kinds(&levels, &texts);
        let mut plain = laid_in(&doc, width, trimmed(TextBoxTrim::None, line));
        let mut layout = laid_in(&doc, width, trimmed(trim, line));
        let (start, end) = (
            matches!(trim, TextBoxTrim::Start | TextBoxTrim::Both),
            matches!(trim, TextBoxTrim::End | TextBoxTrim::Both),
        );
        let (laid, flat) = (baselines(&mut layout, &doc), baselines(&mut plain, &doc));
        let first = layout.block_layout(0).unwrap().clone();
        let cap = laid[0][0] - cap_height(&layout, 0);
        let content_top = layout.block_top(0) + first.style.gap_before;
        if start {
            prop_assert!((cap - content_top).abs() <= PIXEL, "the first cap height is at {} not {}", cap, content_top);
        } else {
            let row_top = layout.block_top(0) + first.text_y;
            prop_assert!((row_top - content_top).abs() <= SLACK, "the first row's top is at {} not {}", row_top, content_top);
        }
        let shift = flat[0][0] - laid[0][0];
        let last = *laid.last().unwrap().last().unwrap();
        let bottom = layout.content_height();
        if end {
            prop_assert!((last - bottom).abs() <= PIXEL, "the last baseline is at {} not {}", last, bottom);
        } else {
            let plain_bottom = plain.content_height();
            prop_assert!((bottom - (plain_bottom - shift)).abs() <= SLACK, "the content ends at {} not {}", bottom, plain_bottom - shift);
        }
        for block in 0..doc.block_count() {
            let (rows, flat_rows) = (&layout.block_layout(block).unwrap().fragments, &plain.block_layout(block).unwrap().fragments);
            prop_assert_eq!(rows, flat_rows, "block {} wraps as it does untrimmed", block);
            for (row, (y, flat_y)) in laid[block].iter().zip(&flat[block]).enumerate() {
                prop_assert!((flat_y - shift - y).abs() <= SLACK, "block {} row {} is at {} not {}", block, row, y, flat_y - shift);
            }
        }
    }

    #[test]
    fn a_block_made_or_unmade_at_either_end_leaves_the_trim_of_a_fresh_layout(
        texts in prop::collection::vec(text(), 1..5),
        levels in prop::collection::vec(0u8..7, 1..5),
        edits in prop::collection::vec(0usize..8, 1..6),
    ) {
        let typography = trimmed(TextBoxTrim::Both, 30.0);
        let mut doc = kinds(&levels, &texts);
        let mut layout = laid_in(&doc, 200.0, typography.clone());
        for edit in edits {
            let blocks = doc.block_count();
            match edit {
                0 => doc.split_block(doc.len(), BlockType::Paragraph).map(drop).unwrap(),
                1 => doc.split_block(1, BlockType::Paragraph).map(drop).unwrap(),
                2 if blocks > 1 => {
                    let last = doc.block(blocks - 1).unwrap().range.start;
                    doc.delete(last..doc.len()).map(drop).unwrap();
                }
                3 if blocks > 1 => {
                    let second = doc.block(1).unwrap().range.start;
                    doc.delete(1..second + 1).map(drop).unwrap();
                }
                4 if blocks > 1 => doc.delete_block(0).unwrap(),
                5 if blocks > 1 => doc.delete_block(blocks - 1).unwrap(),
                6 | 7 if testing::capabilities().merge => {
                    let mut peer = doc.fork().unwrap();
                    if edit == 6 {
                        peer.split_block(peer.len(), BlockType::Paragraph).unwrap();
                        peer.insert(peer.len(), "peer").unwrap();
                    } else {
                        peer.split_block(1, BlockType::Paragraph).unwrap();
                        peer.insert(1, "peer").unwrap();
                    }
                    doc.merge(&mut peer).unwrap();
                }
                _ => {}
            }
            layout.sync(&doc);
            layout.layout_all(&doc, &SHAPER);
            let mut fresh = laid_in(&doc, 200.0, typography.clone());
            prop_assert_eq!(baselines(&mut layout, &doc), baselines(&mut fresh, &doc));
            prop_assert_eq!(layout.content_height(), fresh.content_height());
        }
    }
}
