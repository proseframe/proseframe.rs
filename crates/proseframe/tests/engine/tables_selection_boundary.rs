use crate::engine::common::tables::{cell_pos, slots, type_in, with_table};
use proseframe::engine::{Command, Editor, Granularity, Selection};
use proseframe::model::Mark;
use proseframe::model::TableId;

fn filled(rows: usize, cols: usize) -> (Editor, TableId) {
    let (mut ed, id) = with_table(rows, cols);
    for row in 0..rows {
        for col in 0..cols {
            type_in(&mut ed, &id, row, col, &format!("{row}{col}"));
        }
    }
    (ed, id)
}

fn across_the_boundary() -> (Editor, TableId) {
    let (mut ed, id) = with_table(1, 2);
    type_in(&mut ed, &id, 0, 0, "left");
    type_in(&mut ed, &id, 0, 1, "right");
    let anchor = cell_pos(&ed, &id, 0, 0) + 2;
    let head = cell_pos(&ed, &id, 0, 1) + 2;
    ed.execute(Command::MoveTo {
        pos: anchor,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: head,
        extend: true,
    })
    .unwrap();
    assert!(matches!(ed.selection(), Selection::Text { .. }));
    (ed, id)
}

fn merged_into_one_cell(ed: &Editor, id: &TableId, text: &str) {
    let map = ed.document().table(id).expect("a table");
    assert_eq!((map.height(), map.width()), (1, 1), "{:?}", slots(ed, id));
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert_eq!(slots(ed, id), [text]);
}

#[test]
fn typing_over_a_selection_that_spans_a_cell_boundary_merges_the_cells() {
    let (mut ed, id) = across_the_boundary();
    ed.execute(Command::InsertText("X".to_owned())).unwrap();
    merged_into_one_cell(&ed, &id, "leXght");
}

#[test]
fn deleting_over_a_selection_that_spans_a_cell_boundary_merges_the_cells() {
    let (mut ed, id) = across_the_boundary();
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    merged_into_one_cell(&ed, &id, "leght");
}

#[test]
fn cutting_a_selection_that_spans_a_cell_boundary_merges_the_cells() {
    let (mut ed, id) = across_the_boundary();
    let out = ed.execute(Command::Cut).unwrap();
    assert!(out.clipboard().is_some(), "something was copied");
    merged_into_one_cell(&ed, &id, "leght");
}

fn whole_table_selected() -> (Editor, TableId) {
    let (mut ed, id) = filled(2, 2);
    let anchor = cell_pos(&ed, &id, 0, 0);
    let head = cell_pos(&ed, &id, 1, 1);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    assert!(matches!(ed.selection(), Selection::Cells(_)));
    (ed, id)
}

#[test]
fn cut_over_a_cell_selection_empties_every_cell_it_copied() {
    let (mut ed, id) = whole_table_selected();
    ed.execute(Command::Cut).unwrap();
    assert_eq!(
        slots(&ed, &id),
        [". .", ". ."],
        "every cell the cut copied is empty"
    );
}

#[test]
fn typing_over_a_cell_selection_replaces_the_rectangle() {
    let (mut ed, id) = whole_table_selected();
    ed.execute(Command::InsertText("Z".to_owned())).unwrap();
    assert_eq!(
        slots(&ed, &id),
        [". .", ". Z"],
        "the rectangle is cleared and the head cell holds the text"
    );
}

#[test]
fn a_format_toggle_over_a_cell_selection_covers_every_cell() {
    let (mut ed, id) = whole_table_selected();
    ed.execute(Command::ToggleFormat(Mark::flag("bold")))
        .unwrap();
    let doc = ed.document();
    let map = doc.table(&id).expect("a table");
    for row in 0..2 {
        for col in 0..2 {
            let cell = map.cell_at(row, col).expect("in the grid");
            let index = *cell.blocks.first().expect("a block");
            let runs = doc.block_runs(index).unwrap_or_default();
            assert!(
                runs.iter()
                    .all(|r| r.formatting.iter().any(|m| m.name == "bold")),
                "cell {row},{col} is not bold"
            );
        }
    }
}
