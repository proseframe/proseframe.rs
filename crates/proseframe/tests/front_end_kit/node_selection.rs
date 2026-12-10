use proseframe::engine::Selection;
use proseframe::model::{Block, builtin, testing};

use super::{Case, Driver, DriverExt, SIZE};

pub(super) const CASES: &[(&str, Case)] = &[(
    "arrowing_onto_an_image_block_after_a_rule_and_typing_replaces_it",
    arrowing_onto_an_image_block_after_a_rule_and_typing_replaces_it,
)];

pub fn arrowing_onto_an_image_block_after_a_rule_and_typing_replaces_it(d: &mut dyn Driver) {
    let mut doc = testing::fresh();
    doc.insert(1, "ab").unwrap();
    let end = doc.len();
    doc.split_block(end, Block::new(builtin::HORIZONTAL_RULE))
        .unwrap();
    let end = doc.len();
    let image = Block::new(builtin::IMAGE)
        .with_attr("src", "cat.png")
        .with_attr("alt", "a placeholder image")
        .with_attr("height", 120_i64);
    doc.split_block(end, image).unwrap();
    let end = doc.len();
    doc.split_block(end, Block::new(builtin::PARAGRAPH))
        .unwrap();
    let end = doc.len();
    doc.insert(end, "cd").unwrap();
    doc.take_changes();
    d.open(doc, SIZE);
    let selected_block = |d: &mut dyn Driver| {
        d.with_editor(
            |e| matches!(e.selection(), Selection::Node { pos, .. } if e.document().is_block(pos)),
        )
    };
    d.caret_at(3);
    d.key("right");
    assert!(selected_block(d), "the rule");
    d.key("right");
    assert!(matches!(
        d.with_editor(|e| e.selection()),
        Selection::Gap { .. }
    ));
    d.key("right");
    assert!(selected_block(d), "the image");
    let (end, image_end) =
        d.with_editor(|e| (e.selection().to(), e.document().block(2).unwrap().range.end));
    assert_eq!(end, image_end);
    d.type_text("x");
    let blocks = d.with_editor(|e| {
        let doc = e.document();
        (0..doc.block_count())
            .map(|i| {
                let block = doc.block(i).unwrap();
                (
                    block.block.type_name.clone(),
                    doc.block_text(i).unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        blocks,
        vec![
            (builtin::PARAGRAPH.to_owned(), "ab".to_owned()),
            (builtin::HORIZONTAL_RULE.to_owned(), String::new()),
            (builtin::PARAGRAPH.to_owned(), "x".to_owned()),
            (builtin::PARAGRAPH.to_owned(), "cd".to_owned()),
        ],
        "the image is replaced, the rule stays"
    );
}
