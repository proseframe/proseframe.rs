use crate::view::proptest_config as props;
use crate::view::spacing::spacing;
use crate::view::view_rig::docs::paragraphs;
use crate::view::view_rig::{SHAPER, typography};

use proptest::prelude::*;
use proseframe::extension::layout::DocumentLayout;
use proseframe::model::{Alignment, Document, builtin};
use proseframe::view::typography::Typography;

const SLACK: f32 = 0.01;

pub(super) const ALIGNMENTS: [Alignment; 5] = [
    Alignment::Start,
    Alignment::Center,
    Alignment::End,
    Alignment::Justify,
    Alignment::JustifyAll,
];

pub(super) fn aligned(texts: &[String], alignment: Alignment) -> Document {
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let mut doc = paragraphs(&texts);
    for block in 0..doc.block_count() {
        let info = doc.block(block).unwrap().block;
        doc.set_block_type(block, info.with_attr(builtin::ALIGN, alignment))
            .unwrap();
    }
    doc
}

pub(super) fn laid_in(doc: &Document, width: f32, typography: Typography) -> DocumentLayout {
    let mut layout = DocumentLayout::new(typography);
    layout.set_width(width);
    layout.sync(doc);
    layout.layout_all(doc, &SHAPER);
    layout
}

pub(super) fn spreading_anything() -> Typography {
    let mut t = typography();
    t.justify_stretch_limit = f32::INFINITY;
    t
}

pub(super) fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            6 => "[a-z]{1,12}",
            1 => Just("\n".to_owned()),
        ],
        0..24,
    )
    .prop_map(|words| {
        let mut out = String::new();
        for word in words {
            if !out.is_empty() && !out.ends_with('\n') && word != "\n" {
                out.push(' ');
            }
            out.push_str(&word);
        }
        out
    })
}

pub(super) struct Row {
    pub(super) left: f32,
    pub(super) ink: f32,
    pub(super) spaces: usize,
    pub(super) ends_line: bool,
}

pub(super) fn rows_of(layout: &DocumentLayout, block: usize) -> Vec<Row> {
    let laid = layout.block_layout(block).unwrap();
    let chars: Vec<char> = laid.text.chars().collect();
    let count = laid.fragments.len();
    laid.fragments
        .iter()
        .enumerate()
        .map(|(k, f)| {
            let row = &chars[f.char_range.clone()];
            let start = row.iter().position(|c| !c.is_whitespace());
            let end = row.iter().rposition(|c| !c.is_whitespace()).map(|i| i + 1);
            let (start, end) = (start.unwrap_or(0), end.unwrap_or(0));
            Row {
                left: f.xs[0],
                ink: f.xs[end] - f.xs[0],
                spaces: row[start.min(end)..end]
                    .iter()
                    .filter(|c| **c == ' ')
                    .count(),
                ends_line: f.hard_break || k + 1 == count,
            }
        })
        .collect()
}

proptest! {
    #![proptest_config(props::config(96))]

    #[test]
    fn a_start_center_or_end_row_keeps_its_width_and_takes_its_slack_on_the_aligned_side(
        texts in prop::collection::vec(text(), 1..4),
        width in 20.0f32..400.0,
        which in 0usize..3,
    ) {
        let alignment = ALIGNMENTS[which];
        let doc = aligned(&texts, alignment);
        let layout = laid_in(&doc, width, typography());
        let start = laid_in(&aligned(&texts, Alignment::Start), width, typography());
        for block in 0..doc.block_count() {
            let text_width = layout.block_layout(block).unwrap().text_width;
            let (rows, flush) = (rows_of(&layout, block), rows_of(&start, block));
            prop_assert_eq!(rows.len(), flush.len(), "alignment moves rows, it does not wrap them");
            for (k, (row, flush)) in rows.iter().zip(&flush).enumerate() {
                prop_assert!((row.ink - flush.ink).abs() < SLACK, "row {} keeps its width", k);
                let right = text_width - row.left - row.ink;
                if flush.ink > text_width {
                    prop_assert!(row.left.abs() < SLACK, "an overfull row {} stays at the start", k);
                    continue;
                }
                prop_assert!(row.left >= -SLACK && right >= -SLACK);
                prop_assert!((row.left + row.ink + right - text_width).abs() < SLACK);
                match alignment {
                    Alignment::Start => prop_assert!(row.left.abs() < SLACK),
                    Alignment::Center => prop_assert!((row.left - right).abs() <= 1.0, "row {}: {} | {}", k, row.left, right),
                    _ => prop_assert!(right.abs() < SLACK, "row {} ends at the edge: {}", k, right),
                }
            }
        }
    }

    #[test]
    fn a_justified_row_reaches_both_edges_unless_it_ends_its_line_or_has_no_space(
        texts in prop::collection::vec(text(), 1..4),
        width in 20.0f32..400.0,
        all in any::<bool>(),
        spaced in prop::option::of(spacing()),
    ) {
        let alignment = if all { Alignment::JustifyAll } else { Alignment::Justify };
        let body = spaced.unwrap_or_default();
        let mut spread = spreading_anything();
        spread.body_spacing = body;
        let mut flush = typography();
        flush.body_spacing = body;
        let doc = aligned(&texts, alignment);
        let layout = laid_in(&doc, width, spread);
        let start = laid_in(&aligned(&texts, Alignment::Start), width, flush);
        for block in 0..doc.block_count() {
            let text_width = layout.block_layout(block).unwrap().text_width;
            for (k, (row, flush)) in rows_of(&layout, block).iter().zip(&rows_of(&start, block)).enumerate() {
                prop_assert!(row.left.abs() < SLACK, "row {} starts at the edge", k);
                let spreads = (all || !row.ends_line) && row.spaces > 0 && flush.ink < text_width;
                if spreads {
                    prop_assert!((row.ink - text_width).abs() < SLACK, "row {} reaches the end: {}", k, row.ink);
                } else {
                    prop_assert!((row.ink - flush.ink).abs() < SLACK, "row {} is left as it was", k);
                }
            }
        }
    }

}

#[test]
fn a_justified_row_whose_spaces_would_grow_past_the_limit_stays_at_its_start() {
    let texts = ["aaaaaaaaaaaa b cccccccccccccccc".to_owned()];
    let doc = aligned(&texts, Alignment::Justify);
    let mut tight = typography();
    tight.justify_stretch_limit = 0.0;
    let ragged = laid_in(&doc, 200.0, tight);
    let spread = laid_in(&doc, 200.0, spreading_anything());
    let start = laid_in(&aligned(&texts, Alignment::Start), 200.0, typography());
    let first = |layout: &DocumentLayout| rows_of(layout, 0)[0].ink;
    assert_eq!(first(&ragged), first(&start));
    assert!(first(&spread) > first(&start));
}
