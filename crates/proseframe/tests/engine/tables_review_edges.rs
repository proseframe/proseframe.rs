use crate::engine::common::editors::{editor, valid};
use crate::engine::common::tables::{cell_pos, slots, type_in, with_table};
use proseframe::engine::{
    Command, Direction, Editor, Granularity, MoveUnit, Outcome, Platform, Selection, SurfaceConfig,
};
use proseframe::model::TableId;
use proseframe::model::testing;

fn filled(rows: usize, cols: usize) -> (Editor, TableId) {
    let (mut ed, id) = with_table(rows, cols);
    for row in 0..rows {
        for col in 0..cols {
            type_in(&mut ed, &id, row, col, &format!("{row}{col}"));
        }
    }
    (ed, id)
}

#[test]
fn backspace_at_the_start_of_a_cell_does_not_join_the_cell_before() {
    let (mut ed, id) = filled(2, 2);
    let before = slots(&ed, &id);
    let pos = cell_pos(&ed, &id, 1, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(slots(&ed, &id), before, "nothing joined");
    assert_eq!(slots(&ed, &id), ["00 01", "10 11"]);
}

#[test]
fn backspace_in_the_first_cell_does_not_pull_in_the_block_above() {
    let (mut ed, id) = filled(2, 2);
    let before = slots(&ed, &id);
    let blocks = ed.document().block_count();
    let pos = cell_pos(&ed, &id, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(slots(&ed, &id), before);
    assert_eq!(ed.document().block_count(), blocks, "no block was joined");
}

#[test]
fn select_all_inside_a_cell_selects_the_document() {
    let (mut ed, id) = filled(2, 2);
    let pos = cell_pos(&ed, &id, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let selection = ed.selection();
    assert!(
        matches!(selection, Selection::All { .. }),
        "SelectAll is a selection of everything, not a cell selection: {selection:?}"
    );
    assert_eq!(selection.range().start, 1);
    assert_eq!(selection.range().end, ed.document().len());
}

#[test]
fn word_movement_walks_from_one_cell_into_the_next() {
    let (mut ed, id) = filled(1, 2);
    let pos = cell_pos(&ed, &id, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    let mut cells = Vec::new();
    for _ in 0..3 {
        ed.execute(Command::MoveBy {
            unit: MoveUnit::Word,
            direction: Direction::Forward,
            extend: false,
        })
        .unwrap();
        let doc = ed.document();
        let index = doc.block_at(ed.selection().head().saturating_sub(1)).index;
        cells.push(doc.block_text(index).unwrap_or_default());
    }
    assert_eq!(cells, ["00", "01", "01"], "into the next cell and stop");
}

#[test]
fn a_phantom_cell_cannot_be_entered() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut doc = testing::fresh();
    doc.insert(1, "x").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    let map = doc.table(&id).expect("a table");
    let top = map.cell_at(0, 0).expect("in the grid").cell.clone();
    let bottom = map.cell_at(1, 1).expect("in the grid").cell.clone();
    let mut peer = doc.fork().unwrap();
    doc.merge_cells(&id, &top, &bottom).unwrap();
    peer.insert_row(&id, 1).unwrap();
    doc.merge(&mut peer).unwrap();

    let map = doc.table(&id).expect("a table");
    let phantoms: Vec<_> = map.cells().filter(|c| c.phantom).collect();
    assert!(!phantoms.is_empty(), "the case needs a phantom");
    assert!(
        phantoms.iter().all(|c| c.blocks.is_empty()),
        "a phantom holds no block"
    );

    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    let start = *ed
        .document()
        .table(&id)
        .expect("a table")
        .cell_at(0, 0)
        .expect("in the grid")
        .blocks
        .first()
        .expect("a block");
    let pos = ed.document().block(start).expect("a block").range.start + 1;
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    let mut refused = false;
    for _ in 0..6 {
        if let Outcome::Rejected(_) = ed.execute(Command::GoToNextCell).unwrap() {
            refused = true;
            break;
        }
        let doc = ed.document();
        let index = doc.block_at(ed.selection().head().saturating_sub(1)).index;
        assert!(
            doc.block(index).expect("a block").block.is_cell(),
            "the caret never leaves a stored cell"
        );
    }
    assert!(refused, "Tab stops rather than entering a phantom");
}

fn select_rule(ed: &mut Editor) {
    let rule = ed
        .document()
        .blocks()
        .find(|b| b.block.type_name == proseframe::model::builtin::HORIZONTAL_RULE)
        .expect("a rule");
    ed.execute(Command::SelectNode {
        pos: rule.range.start,
        level: None,
    })
    .unwrap();
    assert!(matches!(ed.selection(), Selection::Node { .. }));
}

#[test]
fn backspace_after_enter_at_the_start_of_a_merged_cell_keeps_its_span() {
    let (mut ed, id) = with_table(2, 2);
    let (anchor, head) = (cell_pos(&ed, &id, 1, 0), cell_pos(&ed, &id, 1, 1));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::MergeCells).unwrap();
    type_in(&mut ed, &id, 1, 0, "d");
    let start = cell_pos(&ed, &id, 1, 0);
    ed.execute(Command::MoveTo {
        pos: start,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    valid(&ed);
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    valid(&ed);
    assert_eq!(slots(&ed, &id), [". .", "d d"]);
    let map = ed.document().table(&id).unwrap();
    assert_eq!(map.cell_at(1, 0).unwrap().colspan(), 2);
}

#[test]
fn delete_in_a_merged_cells_empty_first_block_keeps_its_span() {
    let (mut ed, id) = with_table(2, 2);
    let (anchor, head) = (cell_pos(&ed, &id, 1, 1), cell_pos(&ed, &id, 1, 0));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::MergeCells).unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    let start = cell_pos(&ed, &id, 1, 0);
    ed.execute(Command::MoveTo {
        pos: start,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap();
    valid(&ed);
    let map = ed.document().table(&id).unwrap();
    assert_eq!(map.cell_at(1, 0).unwrap().colspan(), 2);
}

fn merged_cell_starting_with_a_rule() -> (Editor, TableId) {
    let (mut ed, id) = with_table(2, 2);
    let (anchor, head) = (cell_pos(&ed, &id, 1, 0), cell_pos(&ed, &id, 1, 1));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::MergeCells).unwrap();
    type_in(&mut ed, &id, 1, 0, "d");
    let start = cell_pos(&ed, &id, 1, 0);
    ed.execute(Command::MoveTo {
        pos: start,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::InsertHorizontalRule).unwrap();
    valid(&ed);
    let map = ed.document().table(&id).unwrap();
    let first = map.cell_at(1, 0).unwrap().blocks[0];
    assert_eq!(
        ed.document().block(first).unwrap().block.type_name,
        proseframe::model::builtin::HORIZONTAL_RULE
    );
    (ed, id)
}

#[test]
fn backspace_after_a_rule_that_starts_a_merged_cell_keeps_its_span() {
    let (mut ed, id) = merged_cell_starting_with_a_rule();
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    valid(&ed);
    assert_eq!(slots(&ed, &id), [". .", "d d"]);
    let map = ed.document().table(&id).unwrap();
    assert_eq!(map.cell_at(1, 0).unwrap().colspan(), 2);
}

#[test]
fn deleting_a_selected_rule_that_starts_a_merged_cell_keeps_its_span() {
    for cmd in [
        Command::DeleteForward(Granularity::Grapheme),
        Command::DeleteBackward(Granularity::Grapheme),
    ] {
        let (mut ed, id) = merged_cell_starting_with_a_rule();
        let map = ed.document().table(&id).unwrap();
        let rule = map.cell_at(1, 0).unwrap().blocks[0];
        let pos = ed.document().block(rule).unwrap().range.start;
        ed.execute(Command::SelectNode { pos, level: None })
            .unwrap();
        assert!(matches!(ed.selection(), Selection::Node { .. }));
        ed.execute(cmd.clone()).unwrap();
        valid(&ed);
        assert_eq!(slots(&ed, &id), [". .", "d d"], "{cmd:?}");
        let map = ed.document().table(&id).unwrap();
        assert_eq!(map.cell_at(1, 0).unwrap().colspan(), 2, "{cmd:?}");
    }
}

#[test]
fn deleting_the_rule_that_fills_a_cell_leaves_the_cell_a_block() {
    for cmd in [
        Command::DeleteForward(Granularity::Grapheme),
        Command::DeleteBackward(Granularity::Grapheme),
        Command::Cut,
    ] {
        let mut ed = editor();
        ed.execute(Command::InsertText("before".into())).unwrap();
        let out = ed
            .execute(Command::InsertTable {
                rows: 1,
                cols: 2,
                header_row: false,
            })
            .unwrap();
        let id = out.table().expect("a table").table.clone();
        ed.execute(Command::InsertHorizontalRule).unwrap();
        valid(&ed);
        select_rule(&mut ed);
        ed.execute(cmd.clone()).unwrap();
        valid(&ed);
        assert_eq!(slots(&ed, &id), [". ."], "{cmd:?}");
    }
}

#[test]
fn deleting_a_quote_or_list_that_fills_a_cell_leaves_the_cell_a_block() {
    use proseframe::model::{Block, builtin};
    for opens_the_document in [true, false] {
        for wrap in [
            Command::ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE)),
            Command::ToggleList(builtin::BULLET_ITEM.into()),
        ] {
            let mut ed = editor();
            if !opens_the_document {
                ed.execute(Command::InsertText("before".into())).unwrap();
            }
            let out = ed
                .execute(Command::InsertTable {
                    rows: 1,
                    cols: 2,
                    header_row: false,
                })
                .unwrap();
            let id = out.table().expect("a table").table.clone();
            type_in(&mut ed, &id, 0, 1, "z");
            type_in(&mut ed, &id, 0, 0, "x");
            ed.execute(wrap.clone()).unwrap();
            ed.execute(Command::SplitBlock).unwrap();
            ed.execute(Command::InsertText("y".into())).unwrap();
            valid(&ed);
            let end = ed.selection().head();
            let start = cell_pos(&ed, &id, 0, 0);
            ed.execute(Command::MoveTo {
                pos: start,
                extend: false,
            })
            .unwrap();
            ed.execute(Command::MoveTo {
                pos: end,
                extend: true,
            })
            .unwrap();
            ed.execute(Command::DeleteBackward(Granularity::Grapheme))
                .unwrap();
            valid(&ed);
            assert_eq!(
                slots(&ed, &id),
                [". z"],
                "{wrap:?}, first: {opens_the_document}"
            );
        }
    }
}

#[test]
fn enter_on_a_selected_rule_in_a_cell_opens_a_paragraph_in_the_cell() {
    let (mut ed, id) = with_table(1, 2);
    type_in(&mut ed, &id, 0, 0, "a");
    ed.execute(Command::InsertHorizontalRule).unwrap();
    valid(&ed);
    let blocks = |ed: &Editor| {
        ed.document()
            .table(&id)
            .unwrap()
            .cell_at(0, 0)
            .unwrap()
            .blocks
            .len()
    };
    assert_eq!(blocks(&ed), 3, "a, the rule, a paragraph");
    select_rule(&mut ed);
    assert!(ed.can(&Command::SplitBlock));
    let out = ed.execute(Command::SplitBlock).unwrap();
    assert!(matches!(out, Outcome::Applied(_)), "{out:?}");
    valid(&ed);
    assert_eq!(blocks(&ed), 4, "and the paragraph Enter opened");
}
