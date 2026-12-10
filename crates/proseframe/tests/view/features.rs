use crate::view::alignment::laid_in;
use crate::view::view_rig::docs::document;
use crate::view::view_rig::typography;

use proseframe::model::{BlockType, ListKind, Mark, Range, builtin};
use proseframe::view::typography::{FigureSpacing, FontFeatures, Numerals, StylisticSets};

#[test]
fn every_run_of_a_block_kind_takes_its_kinds_features_and_code_keeps_the_faces_own() {
    let blocks = [
        (BlockType::Paragraph, "body 1990 code"),
        (BlockType::heading(1).unwrap(), "one 1990"),
        (BlockType::heading(2).unwrap(), "two 1990"),
        (BlockType::heading(3).unwrap(), "three 1990"),
        (BlockType::heading(5).unwrap(), "five 1990"),
        (
            BlockType::ListItem {
                kind: ListKind::Bullet,
                depth: 0,
            },
            "item 1990",
        ),
        (BlockType::CodeBlock, "let year = 1990;"),
    ];
    let mut doc = document(&blocks);
    let code = 1 + "body 1990 ".len();
    doc.set_mark(Range::new(code, code + 4), &Mark::flag(builtin::CODE), true)
        .unwrap();
    doc.take_changes();
    let mut t = typography();
    t.body_features.numerals = Some(Numerals::Oldstyle);
    t.heading_features = std::array::from_fn(|level| {
        let mut heading = FontFeatures::default();
        heading.numerals = Some(Numerals::Lining);
        heading.figure_spacing = Some(FigureSpacing::Tabular);
        heading.stylistic_sets = StylisticSets::default().with(u8::try_from(level + 1).unwrap());
        heading
    });
    let layout = laid_in(&doc, 800.0, t.clone());
    let face = FontFeatures::default();
    let body = layout.block_layout(0).expect("laid out");
    assert!(body.runs.iter().any(|run| run.code), "{:?}", body.runs);
    let want = [
        t.body_features,
        t.heading_features[0],
        t.heading_features[1],
        t.heading_features[2],
        t.heading_features[4],
        t.body_features,
        face,
    ];
    for (index, want) in want.into_iter().enumerate() {
        let laid = layout.block_layout(index).expect("laid out");
        let mut at = 0;
        for run in &laid.runs {
            let text = &laid.text[at..at + run.len];
            at += run.len;
            let want = if run.code { face } else { want };
            assert_eq!(run.features, want, "{text:?} in block {index}");
        }
    }
}

#[test]
fn a_heading_level_set_italic_draws_every_run_but_code_italic_and_the_other_blocks_upright() {
    let blocks = [
        (BlockType::heading(5).unwrap(), "five code"),
        (BlockType::heading(6).unwrap(), "six"),
        (BlockType::heading(4).unwrap(), "four"),
        (BlockType::Paragraph, "body"),
        (BlockType::CodeBlock, "let six = 6;"),
    ];
    let mut doc = document(&blocks);
    doc.set_mark(
        Range::new(1 + "five ".len(), 1 + "five code".len()),
        &Mark::flag(builtin::CODE),
        true,
    )
    .unwrap();
    doc.take_changes();
    let mut t = typography();
    t.heading_italic = [false, false, false, false, true, true];
    let layout = laid_in(&doc, 800.0, t);
    for (index, italic) in [true, true, false, false, false].into_iter().enumerate() {
        let laid = layout.block_layout(index).expect("laid out");
        assert!(!laid.runs.is_empty());
        for run in &laid.runs {
            assert_eq!(
                run.italic,
                italic && !run.code,
                "{:?} in block {index}",
                laid.text
            );
        }
    }
    let five = layout.block_layout(0).expect("laid out");
    assert!(five.runs.iter().any(|run| run.code), "{:?}", five.runs);
}
