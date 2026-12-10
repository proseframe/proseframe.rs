use proseframe::engine::{Command, Editor, Outcome, Platform, Rejection, Selection, SurfaceConfig};
use proseframe::model::{Alignment, AttrValue, Block, Schema, TextDirection, builtin};

use super::common::editors::{document_of, every_block, type_str};
use super::common::tables::{cell_pos, with_table};

fn alignments(ed: &Editor) -> Vec<Option<AttrValue>> {
    attrs(ed, builtin::ALIGN)
}

fn attrs(ed: &Editor, key: &str) -> Vec<Option<AttrValue>> {
    let doc = ed.document();
    (0..doc.block_count())
        .map(|i| doc.block(i).unwrap().block.attr(key).cloned())
        .collect()
}

fn three_blocks() -> Editor {
    let doc = document_of(
        Schema::builtin(),
        &[
            (Block::new(builtin::PARAGRAPH), "One"),
            (Block::new(builtin::CODE_BLOCK), "two()"),
            (
                Block::new(builtin::HEADING).with_attr("level", 2i64),
                "Three",
            ),
        ],
    );
    let config = every_block(&Schema::builtin());
    Editor::with_document(doc, config)
}

#[test]
fn set_alignment_aligns_every_touched_block_that_takes_one_and_start_stores_nothing() {
    let mut ed = three_blocks();
    let before: Vec<Block> = (0..3)
        .map(|i| ed.document().block(i).unwrap().block)
        .collect();
    ed.execute(Command::SelectAll).unwrap();
    for alignment in [
        Alignment::Center,
        Alignment::End,
        Alignment::Justify,
        Alignment::JustifyAll,
    ] {
        assert!(
            ed.execute(Command::SetAlignment(alignment))
                .unwrap()
                .is_applied()
        );
        let value = Some(AttrValue::from(alignment));
        assert_eq!(alignments(&ed), vec![value.clone(), None, value]);
    }
    ed.execute(Command::SetAlignment(Alignment::Start)).unwrap();
    let after: Vec<Block> = (0..3)
        .map(|i| ed.document().block(i).unwrap().block)
        .collect();
    assert_eq!(after, before);
}

#[test]
fn set_text_direction_sets_every_touched_block_that_takes_one_and_auto_stores_nothing() {
    let mut ed = three_blocks();
    let before: Vec<Block> = (0..3)
        .map(|i| ed.document().block(i).unwrap().block)
        .collect();
    ed.execute(Command::SelectAll).unwrap();
    for direction in [TextDirection::Rtl, TextDirection::Ltr] {
        assert!(
            ed.execute(Command::SetTextDirection(direction))
                .unwrap()
                .is_applied()
        );
        let value = Some(AttrValue::from(direction));
        assert_eq!(attrs(&ed, builtin::DIR), vec![value.clone(), None, value]);
    }
    ed.execute(Command::SetTextDirection(TextDirection::Auto))
        .unwrap();
    let after: Vec<Block> = (0..3)
        .map(|i| ed.document().block(i).unwrap().block)
        .collect();
    assert_eq!(after, before);
}

#[test]
fn text_direction_is_no_formatting_and_is_refused_where_no_block_takes_one() {
    let mut ed = three_blocks();
    let code = ed.document().block(1).unwrap().range.start + 1;
    ed.execute(Command::MoveTo {
        pos: code,
        extend: false,
    })
    .unwrap();
    let rtl = Command::SetTextDirection(TextDirection::Rtl);
    assert!(!ed.can(&rtl));
    assert_eq!(
        ed.execute(rtl.clone()).unwrap(),
        Outcome::Rejected(Rejection::NotThisHandler)
    );
    let mut plain = Editor::with_document(
        proseframe::model::testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac).formatting(false),
    );
    assert!(plain.can(&rtl));
    assert!(plain.execute(rtl).unwrap().is_applied());
}

fn languages(ed: &Editor) -> Vec<Option<&str>> {
    let doc = ed.document();
    (0..doc.block_count())
        .map(|i| match doc.block(i).unwrap().block.attr(builtin::LANG) {
            Some(AttrValue::Str(tag)) if tag == "de" => Some("de"),
            Some(_) => Some("?"),
            None => None,
        })
        .collect()
}

#[test]
fn a_block_keeps_its_alignment_language_direction_tab_stops_and_hanging_indent_through_enter_a_change_of_type_and_a_list()
 {
    let stops = AttrValue::from(&proseframe::model::TabStops::from(vec![
        proseframe::model::TabStop {
            position: 72.0,
            kind: proseframe::model::TabKind::Center,
        },
    ]));
    let hang = AttrValue::from(&proseframe::model::HangingIndent::from(96.0));
    let mut doc = proseframe::model::testing::fresh();
    doc.set_block_type(
        0,
        Block::new(builtin::PARAGRAPH)
            .with_attr(builtin::LANG, "de")
            .with_attr(builtin::TAB_STOPS, stops.clone())
            .with_attr(builtin::HANGING_INDENT, hang.clone()),
    )
    .unwrap();
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    type_str(&mut ed, "Title");
    ed.execute(Command::SetAlignment(Alignment::Center))
        .unwrap();
    ed.execute(Command::SetTextDirection(TextDirection::Rtl))
        .unwrap();
    let rtl = Some(AttrValue::from(TextDirection::Rtl));
    let heading = Block::new(builtin::HEADING).with_attr("level", 1i64);
    ed.execute(Command::ToggleBlockType(heading.clone()))
        .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "Body");
    ed.execute(Command::ToggleList(builtin::BULLET_ITEM.to_owned()))
        .unwrap();
    let center = Some(AttrValue::from(Alignment::Center));
    assert_eq!(alignments(&ed), vec![center.clone(), center.clone()]);
    assert_eq!(languages(&ed), vec![Some("de"), Some("de")]);
    assert_eq!(attrs(&ed, builtin::DIR), vec![rtl.clone(), rtl.clone()]);
    let stopped = Some(stops);
    assert_eq!(
        attrs(&ed, builtin::TAB_STOPS),
        vec![stopped.clone(), stopped.clone()]
    );
    let hung = Some(hang);
    assert_eq!(
        attrs(&ed, builtin::HANGING_INDENT),
        vec![hung.clone(), hung.clone()]
    );
    let doc = ed.document();
    assert_eq!(doc.block(0).unwrap().block.type_name, builtin::HEADING);
    assert_eq!(doc.block(1).unwrap().block.type_name, builtin::BULLET_ITEM);
    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::ToggleBlockType(heading)).unwrap();
    assert_eq!(
        ed.document().block(0).unwrap().block.type_name,
        builtin::PARAGRAPH
    );
    assert_eq!(alignments(&ed), vec![center.clone(), center]);
    assert_eq!(languages(&ed), vec![Some("de"), Some("de")]);
    assert_eq!(attrs(&ed, builtin::DIR), vec![rtl.clone(), rtl]);
    assert_eq!(
        attrs(&ed, builtin::TAB_STOPS),
        vec![stopped.clone(), stopped]
    );
    assert_eq!(
        attrs(&ed, builtin::HANGING_INDENT),
        vec![hung.clone(), hung]
    );
}

#[test]
fn alignment_over_a_cell_selection_aligns_every_selected_cell() {
    let (mut ed, id) = with_table(2, 2);
    let (anchor, head) = (cell_pos(&ed, &id, 0, 1), cell_pos(&ed, &id, 1, 1));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    assert!(matches!(ed.selection(), Selection::Cells(_)));
    ed.execute(Command::SetAlignment(Alignment::End)).unwrap();
    let end = |row, col| {
        let pos = cell_pos(&ed, &id, row, col);
        let doc = ed.document();
        let index = (0..doc.block_count())
            .find(|&i| doc.block(i).unwrap().range.start + 1 == pos)
            .unwrap();
        doc.block(index).unwrap().block.attr(builtin::ALIGN) == Some(&Alignment::End.into())
    };
    assert_eq!(
        [end(0, 0), end(0, 1), end(1, 0), end(1, 1)],
        [false, true, false, true]
    );
    assert!(matches!(ed.selection(), Selection::Cells(_)));
}

#[test]
fn alignment_is_refused_without_formatting_and_where_no_block_takes_one() {
    let mut ed = three_blocks();
    let code = ed.document().block(1).unwrap().range.start + 1;
    ed.execute(Command::MoveTo {
        pos: code,
        extend: false,
    })
    .unwrap();
    let center = Command::SetAlignment(Alignment::Center);
    assert!(!ed.can(&center));
    assert_eq!(
        ed.execute(center.clone()).unwrap(),
        Outcome::Rejected(Rejection::NotThisHandler)
    );
    let mut plain = Editor::with_document(
        proseframe::model::testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac).formatting(false),
    );
    assert!(!plain.can(&center));
    assert_eq!(
        plain.execute(center).unwrap(),
        Outcome::Rejected(Rejection::FormattingDisabled)
    );
}

#[test]
fn a_block_with_no_type_is_active_where_every_touched_block_has_its_attributes() {
    let mut ed = three_blocks();
    let asked = |alignment: Alignment| Block::new("").with_attr(builtin::ALIGN, alignment);
    assert!(ed.is_block_active(&asked(Alignment::Start)));
    ed.execute(Command::SetAlignment(Alignment::Center))
        .unwrap();
    assert!(ed.is_block_active(&asked(Alignment::Center)));
    assert!(!ed.is_block_active(&asked(Alignment::Start)));
    ed.execute(Command::SelectAll).unwrap();
    assert!(!ed.is_block_active(&asked(Alignment::Center)));
    ed.execute(Command::SetAlignment(Alignment::Center))
        .unwrap();
    assert!(
        !ed.is_block_active(&asked(Alignment::Center)),
        "the code block keeps to the start"
    );
}
