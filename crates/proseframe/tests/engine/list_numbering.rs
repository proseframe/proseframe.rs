use proseframe::engine::{Command, Editor, Outcome, Rejection};
use proseframe::model::{AttrValue, Block, BlockType, ListMarker, ListNumbering, Schema, builtin};

use super::common::editors::{document_of, every_block, type_str};

fn editor(blocks: &[(Block, &str)]) -> Editor {
    let mut above: Vec<String> = Vec::new();
    let blocks: Vec<(Block, &str)> = blocks
        .iter()
        .map(|(block, text)| {
            let mut block = block.clone();
            block.parents = above[..block.parents.len()].to_vec();
            above = block.parents.clone();
            above.push(block.type_name.clone());
            (block, *text)
        })
        .collect();
    let doc = document_of(Schema::builtin(), &blocks);
    Editor::with_document(doc, every_block(&Schema::builtin()))
}

fn ordered(depth: u8) -> Block {
    Block::from(BlockType::ordered(depth))
}

fn bullet(depth: u8) -> Block {
    Block::from(BlockType::bullet(depth))
}

fn paragraph() -> Block {
    Block::from(BlockType::Paragraph)
}

fn attrs(ed: &Editor, key: &str) -> Vec<Option<AttrValue>> {
    let doc = ed.document();
    (0..doc.block_count())
        .map(|i| doc.block(i).unwrap().block.attr(key).cloned())
        .collect()
}

fn caret_in(ed: &mut Editor, block: usize) {
    let pos = ed.document().block(block).unwrap().range.start + 1;
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
}

fn select_blocks(ed: &mut Editor, first: usize, last: usize) {
    caret_in(ed, first);
    let pos = ed.document().block(last).unwrap().range.end;
    ed.execute(Command::MoveTo { pos, extend: true }).unwrap();
}

fn questions_with_a_note() -> Editor {
    editor(&[
        (ordered(0), "What brought you here?"),
        (ordered(0), "Who did you talk to first?"),
        (paragraph(), "Note: probe for names."),
        (ordered(0), "What happened next?"),
        (ordered(0), "What would you change?"),
    ])
}

#[test]
fn a_start_number_or_continued_numbering_goes_on_the_first_numbered_item_touched() {
    let mut ed = questions_with_a_note();
    select_blocks(&mut ed, 2, 4);
    assert!(
        ed.execute(Command::SetListNumbering(ListNumbering::Continue))
            .unwrap()
            .is_applied()
    );
    let yes = Some(AttrValue::Bool(true));
    assert_eq!(attrs(&ed, builtin::CONTINUE), [None, None, None, yes, None]);
    ed.execute(Command::SetListNumbering(ListNumbering::StartAt(4)))
        .unwrap();
    assert_eq!(attrs(&ed, builtin::CONTINUE), [const { None }; 5]);
    assert_eq!(
        attrs(&ed, builtin::START),
        [None, None, None, Some(AttrValue::Int(4)), None]
    );
}

#[test]
fn counted_takes_the_numbering_off_every_touched_item_and_leaves_the_document_as_it_was() {
    let mut ed = questions_with_a_note();
    let before: Vec<Block> = (0..5)
        .map(|i| ed.document().block(i).unwrap().block)
        .collect();
    caret_in(&mut ed, 0);
    ed.execute(Command::SetListNumbering(ListNumbering::StartAt(7)))
        .unwrap();
    caret_in(&mut ed, 3);
    ed.execute(Command::SetListNumbering(ListNumbering::Continue))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::SetListNumbering(ListNumbering::Counted))
        .unwrap();
    let after: Vec<Block> = (0..5)
        .map(|i| ed.document().block(i).unwrap().block)
        .collect();
    assert_eq!(after, before);
}

#[test]
fn numbering_is_refused_where_no_numbered_item_is_touched() {
    let mut ed = editor(&[(bullet(0), "one"), (paragraph(), "two")]);
    ed.execute(Command::SelectAll).unwrap();
    for numbering in [
        ListNumbering::StartAt(2),
        ListNumbering::Continue,
        ListNumbering::Counted,
    ] {
        assert!(matches!(
            ed.execute(Command::SetListNumbering(numbering)).unwrap(),
            Outcome::Rejected(Rejection::NotThisHandler)
        ));
        assert!(!ed.can(&Command::SetListNumbering(numbering)));
    }
}

#[test]
fn a_marker_style_goes_to_every_item_of_the_touched_list_at_its_depth_and_only_where_it_fits() {
    let mut ed = editor(&[
        (ordered(0), "one"),
        (ordered(1), "one a"),
        (bullet(2), "aside"),
        (ordered(1), "one b"),
        (ordered(0), "two"),
        (ordered(1), "two a"),
        (paragraph(), "break"),
        (ordered(0), "three"),
        (ordered(1), "three a"),
    ]);
    caret_in(&mut ed, 1);
    ed.execute(Command::SetListMarker(Some(ListMarker::UpperRoman)))
        .unwrap();
    let roman = Some(AttrValue::from(ListMarker::UpperRoman));
    assert_eq!(
        attrs(&ed, builtin::MARKER),
        [
            None,
            roman.clone(),
            None,
            roman.clone(),
            None,
            None,
            None,
            None,
            None
        ]
    );
    caret_in(&mut ed, 2);
    assert!(matches!(
        ed.execute(Command::SetListMarker(Some(ListMarker::LowerAlpha)))
            .unwrap(),
        Outcome::Rejected(Rejection::NotThisHandler)
    ));
    ed.execute(Command::SetListMarker(Some(ListMarker::Square)))
        .unwrap();
    let square = Some(AttrValue::from(ListMarker::Square));
    assert_eq!(
        attrs(&ed, builtin::MARKER),
        [
            None,
            roman.clone(),
            square,
            roman,
            None,
            None,
            None,
            None,
            None
        ]
    );
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::SetListMarker(None)).unwrap();
    assert_eq!(attrs(&ed, builtin::MARKER), [const { None }; 9]);
}

#[test]
fn enter_gives_the_new_item_its_lists_marker_and_lets_it_count_on() {
    let item = ordered(0)
        .with_attr(builtin::START, 4i64)
        .with_attr(builtin::MARKER, ListMarker::LowerAlpha);
    let mut ed = editor(&[(item, "fourth")]);
    let end = ed.document().block(0).unwrap().range.end;
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "fifth");
    let new = ed.document().block(1).unwrap().block;
    assert_eq!(new.type_name, builtin::ORDERED_ITEM);
    assert_eq!(
        new.attr(builtin::MARKER),
        Some(&AttrValue::from(ListMarker::LowerAlpha))
    );
    assert_eq!(new.attr(builtin::START), None);
    assert_eq!(new.attr(builtin::CONTINUE), None);
}

#[test]
fn a_copy_writes_the_numbers_it_shows_in_its_plain_text_and_a_continued_lists_number_in_its_html() {
    let mut ed = questions_with_a_note();
    caret_in(&mut ed, 3);
    ed.execute(Command::SetListNumbering(ListNumbering::Continue))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let copy = ed.copy_selection().unwrap();
    let rows: Vec<&str> = copy
        .text
        .split("\n\n")
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(
        rows,
        [
            "1. What brought you here?",
            "2. Who did you talk to first?",
            "Note: probe for names.",
            "3. What happened next?",
            "4. What would you change?",
        ]
    );
    let html = copy.html.unwrap();
    assert!(
        html.contains("<ol start=\"3\"><li data-attr-continue=\"true\">What happened next?"),
        "{html}"
    );
}
