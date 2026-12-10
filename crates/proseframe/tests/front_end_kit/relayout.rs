use proseframe::engine::{Command, Granularity};
use proseframe::model::{BlockType, Document, testing};

use super::{Case, Driver, DriverExt};

pub(super) const CASES: &[(&str, Case)] = &[
    (
        "a_typed_character_lays_out_only_its_block_again",
        a_typed_character_lays_out_only_its_block_again,
    ),
    (
        "a_split_and_a_join_lay_out_only_their_halves",
        a_split_and_a_join_lay_out_only_their_halves,
    ),
];

fn paragraphs(texts: &[String]) -> Document {
    let mut doc = testing::fresh();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            doc.split_block(doc.len(), BlockType::Paragraph).unwrap();
        }
        doc.insert(doc.len(), text).unwrap();
    }
    testing::without_history(&mut doc)
}

fn lay_out_all(d: &mut dyn Driver) -> (u64, Vec<u64>) {
    d.with_layout(|layout, doc, shaper| {
        layout.layout_all(doc, shaper);
        let generations = (0..layout.block_count())
            .map(|i| layout.block_layout_generation(i))
            .collect();
        (layout.layouts_performed(), generations)
    })
}

fn at(d: &mut dyn Driver, pos: usize, command: Command) {
    d.execute(Command::MoveTo { pos, extend: false });
    d.execute(command);
}

pub fn a_typed_character_lays_out_only_its_block_again(d: &mut dyn Driver) {
    let texts: Vec<String> = (0..20)
        .map(|i| format!("Paragraph number {i} with some words in it"))
        .collect();
    d.open(paragraphs(&texts), (400.0, 4000.0));
    let (performed, before) = lay_out_all(d);
    let invalidations = d.with_layout(|layout, _, _| layout.invalidations());
    let (again, same) = lay_out_all(d);
    assert_eq!((again, &same), (performed, &before));

    let target = d.with_editor(|e| e.document().block(7).unwrap().range.start + 3);
    at(d, target, Command::InsertText("x".into()));
    let (after, generations) = lay_out_all(d);
    assert_eq!(after - performed, 1, "exactly one block was laid out again");
    assert!(d.with_layout(|layout, _, _| layout.invalidations()) > invalidations);
    for (i, (was, now)) in before.iter().zip(&generations).enumerate() {
        if i == 7 {
            assert_ne!(was, now, "block 7 was laid out again");
        } else {
            assert_eq!(was, now, "block {i} kept its layout");
        }
    }
    assert!(d.laid_out(7).starts_with("Paxragraph"));

    d.with_layout(|layout, _, _| layout.set_width(layout.width() - 40.0));
    let moved = d.with_layout(|layout, _, _| {
        (0..20).all(|i| layout.block_layout_generation(i) != generations[i])
    });
    assert!(moved, "every block's generation moved");
}

pub fn a_split_and_a_join_lay_out_only_their_halves(d: &mut dyn Driver) {
    let texts: Vec<String> = (0..20).map(|i| format!("Block {i}")).collect();
    d.open(paragraphs(&texts), (400.0, 4000.0));
    let (_, before) = lay_out_all(d);

    let pos = d.with_editor(|e| e.document().block(5).unwrap().range.start + 4);
    let performed = d.with_layout(|layout, _, _| layout.layouts_performed());
    at(d, pos, Command::SplitBlock);
    let (after, generations) = lay_out_all(d);
    assert_eq!(generations.len(), 21);
    assert_eq!(after - performed, 2, "only the two halves were laid out");
    for i in 7..21 {
        assert_eq!(
            generations[i],
            before[i - 1],
            "block {i} kept its layout after the shift"
        );
        assert_eq!(d.laid_out(i), format!("Block {}", i - 1));
    }
    assert_eq!(
        (d.laid_out(5), d.laid_out(6)),
        ("Blo".to_owned(), "ck 5".to_owned())
    );

    let pos = d.with_editor(|e| e.document().block(6).unwrap().range.start + 1);
    let performed = d.with_layout(|layout, _, _| layout.layouts_performed());
    at(d, pos, Command::DeleteBackward(Granularity::Grapheme));
    let (after, generations) = lay_out_all(d);
    assert_eq!(generations.len(), 20);
    assert_eq!(after - performed, 1, "only the joined block was laid out");
    for i in 0..20 {
        assert_eq!(d.laid_out(i), format!("Block {i}"));
    }
}
