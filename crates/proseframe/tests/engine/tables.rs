//! The table commands: what the engine adds to prosemirror-tables'
//! behavior (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke and others),
//! whose own tests are ported in `reference_prosemirror_tables_*.rs`. A
//! test here that names an original asserts more than its port does: the
//! rejection's reason, what the command reports, the selection after it.
use crate::engine::common::editors::editor;
use crate::engine::common::tables::{cell_pos, grid, with_table};
use proseframe::engine::{
    Applied, Command, Editor, Outcome, Platform, Rejection, Selection, SurfaceConfig,
};
use proseframe::model::AttrValue;
use proseframe::model::TableId;
use proseframe::model::testing;

fn caret(ed: &mut Editor, id: &TableId, row: usize, col: usize) {
    let pos = cell_pos(ed, id, row, col);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
}

fn select(ed: &mut Editor, id: &TableId, ar: usize, ac: usize, hr: usize, hc: usize) {
    let anchor = cell_pos(ed, id, ar, ac);
    let head = cell_pos(ed, id, hr, hc);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
}

fn fill(ed: &mut Editor, id: &TableId) {
    let (rows, cols) = {
        let map = ed.document().table(id).expect("a table");
        (map.height(), map.width())
    };
    for row in 0..rows {
        for col in 0..cols {
            caret(ed, id, row, col);
            type_text(ed, "x");
        }
    }
}

fn type_text(ed: &mut Editor, text: &str) {
    ed.execute(Command::InsertText(text.to_owned())).unwrap();
}

fn applied(out: &Outcome) -> &Applied {
    match out {
        Outcome::Applied(a) => a,
        Outcome::Rejected(r) => panic!("rejected: {r}"),
        Outcome::Forward(c) => panic!("passed on: {c:?}"),
    }
}

#[test]
fn insert_table_over_the_bound_is_refused_and_can_says_so() {
    use proseframe::model::MAX_TABLE_CELLS;
    let mut ed = editor();
    let at_bound = Command::InsertTable {
        rows: 2,
        cols: MAX_TABLE_CELLS / 2,
        header_row: true,
    };
    assert!(ed.can(&at_bound));
    for (rows, cols) in [
        (usize::MAX, 1),
        (2, usize::MAX),
        (MAX_TABLE_CELLS + 1, 1),
        (2, MAX_TABLE_CELLS / 2 + 1),
    ] {
        let cmd = Command::InsertTable {
            rows,
            cols,
            header_row: true,
        };
        assert!(!ed.can(&cmd), "{rows} x {cols}");
        let out = ed.execute(cmd).unwrap();
        assert!(
            matches!(out.rejection(), Some(Rejection::TableEdit(_))),
            "{rows} x {cols}: {out:?}"
        );
    }
    assert!(ed.document().tables().is_empty());
}

#[test]
fn insert_table_leaves_the_caret_in_the_first_cell() {
    let (ed, id) = with_table(2, 3);
    assert_eq!(grid(&ed, &id), [". . .", ". . ."]);
    assert_eq!(ed.table_at_caret(), Some(id.clone()));
    assert_eq!(ed.selection().head(), cell_pos(&ed, &id, 0, 0));
}

fn shape(ed: &Editor) -> Vec<(String, Vec<String>, String, bool)> {
    let doc = ed.document();
    doc.blocks()
        .map(|b| {
            (
                b.block.type_name.clone(),
                b.block.parents.clone(),
                doc.block_text(b.index).unwrap_or_default(),
                b.block.is_cell(),
            )
        })
        .collect()
}

fn insert_table(ed: &mut Editor) -> Outcome {
    ed.execute(Command::InsertTable {
        rows: 1,
        cols: 2,
        header_row: false,
    })
    .unwrap()
}

#[test]
fn insert_table_cuts_the_paragraph_at_the_caret_and_replaces_a_selection() {
    let mut ed = editor();
    type_text(&mut ed, "hello world");
    ed.execute(Command::MoveTo {
        pos: 6,
        extend: false,
    })
    .unwrap();
    insert_table(&mut ed);
    let blocks: Vec<(String, bool)> = shape(&ed).into_iter().map(|b| (b.2, b.3)).collect();
    assert_eq!(
        blocks,
        [
            ("hello".to_owned(), false),
            (String::new(), true),
            (String::new(), true),
            (" world".to_owned(), false),
        ]
    );
    assert!(ed.document().validate().is_empty());

    let mut ed = editor();
    type_text(&mut ed, "hello world");
    ed.execute(Command::MoveTo {
        pos: 4,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: 9,
        extend: true,
    })
    .unwrap();
    insert_table(&mut ed);
    let texts: Vec<String> = shape(&ed).into_iter().map(|b| b.2).collect();
    assert_eq!(texts, ["hel", "", "", "rld"]);
    assert!(ed.document().validate().is_empty());
}

#[test]
fn insert_table_in_a_list_item_stays_in_the_item() {
    use proseframe::model::{Block, builtin};
    let mut doc = testing::fresh();
    doc.insert(1, "one").unwrap();
    doc.set_block_type(0, Block::new(builtin::BULLET_ITEM))
        .unwrap();
    doc.split_block(
        doc.len(),
        Block::new(builtin::PARAGRAPH).within(builtin::BULLET_ITEM),
    )
    .unwrap();
    let end = doc.len();
    doc.insert(end, "one b").unwrap();
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    ed.execute(Command::MoveTo {
        pos: 4,
        extend: false,
    })
    .unwrap();
    insert_table(&mut ed);
    assert!(ed.document().validate().is_empty(), "{:?}", shape(&ed));
    let cells: Vec<Vec<String>> = shape(&ed)
        .into_iter()
        .filter(|b| b.3)
        .map(|b| b.1)
        .collect();
    assert!(
        cells
            .iter()
            .all(|chain| chain.first().map(String::as_str) == Some(builtin::BULLET_ITEM)),
        "{cells:?}"
    );

    let mut ed = editor();
    type_text(&mut ed, "p");
    ed.execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
        .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_text(&mut ed, "child");
    ed.execute(Command::IndentListItem).unwrap();
    ed.execute(Command::MoveTo {
        pos: 2,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert!(ed.document().validate().is_empty());
    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    insert_table(&mut ed);
    assert!(ed.document().validate().is_empty(), "{:?}", shape(&ed));
    assert!(ed.document().text().contains("child"));
}

#[test]
fn a_table_in_a_list_item_grows_its_cells_in_the_item() {
    use proseframe::model::builtin;
    let mut ed = editor();
    type_text(&mut ed, "one");
    ed.execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
        .unwrap();
    let id = insert_table(&mut ed)
        .table()
        .expect("a table")
        .table
        .clone();
    let in_the_item = |ed: &Editor, step: &str| {
        assert!(
            ed.document().validate().is_empty(),
            "{step}: {:?}",
            shape(ed)
        );
        for (_, chain, _, cell) in shape(ed) {
            if cell {
                assert_eq!(chain, [builtin::BULLET_ITEM, builtin::TABLE], "{step}");
            }
        }
    };
    caret(&mut ed, &id, 0, 1);
    ed.execute(Command::AddColumnAfter).unwrap();
    in_the_item(&ed, "a column");
    ed.execute(Command::AddRowAfter).unwrap();
    in_the_item(&ed, "a row");
    select(&mut ed, &id, 0, 0, 1, 1);
    ed.execute(Command::MergeCells).unwrap();
    ed.execute(Command::SplitCell).unwrap();
    in_the_item(&ed, "a split");
    caret(&mut ed, &id, 0, 0);
    ed.execute(Command::SetCellAttr {
        key: "colspan".into(),
        value: AttrValue::Int(2),
    })
    .unwrap();
    ed.execute(Command::SetCellAttr {
        key: "colspan".into(),
        value: AttrValue::Int(1),
    })
    .unwrap();
    in_the_item(&ed, "a smaller span");
    caret(&mut ed, &id, 0, 2);
    ed.execute(Command::Paste(proseframe::engine::ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some("<table><tr><td>p</td><td>q</td></tr></table>".into()),
    }))
    .unwrap();
    assert_eq!(ed.document().table(&id).expect("a table").width(), 4);
    in_the_item(&ed, "a cell paste");
}

#[test]
fn copied_cells_leave_the_list_item_their_table_is_in_behind() {
    use proseframe::model::builtin;
    let mut ed = editor();
    type_text(&mut ed, "before");
    ed.execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
        .unwrap();
    let id = insert_table(&mut ed)
        .table()
        .expect("a table")
        .table
        .clone();
    select(&mut ed, &id, 0, 0, 0, 0);
    let copied = applied(&ed.execute(Command::Copy).unwrap())
        .clipboard
        .clone()
        .expect("a clipboard");
    let fragment = copied.fragment.as_ref().expect("a fragment");
    for block in &fragment.blocks {
        assert_eq!(block.block.parents, [builtin::TABLE]);
    }
    assert!(!copied.html.as_deref().unwrap_or_default().contains("<li"));
    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(copied)).unwrap();
    assert!(ed.document().validate().is_empty(), "{:?}", shape(&ed));
    assert_eq!(ed.document().tables().len(), 2);
}

#[test]
fn a_copy_from_an_item_into_its_table_pastes_without_the_item() {
    use proseframe::model::builtin;
    let mut ed = editor();
    type_text(&mut ed, "xy");
    ed.execute(Command::SplitBlock).unwrap();
    type_text(&mut ed, "one");
    ed.execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
        .unwrap();
    let id = insert_table(&mut ed)
        .table()
        .expect("a table")
        .table
        .clone();
    type_text(&mut ed, "ab");
    let into_cell = cell_pos(&ed, &id, 0, 0) + 1;
    ed.execute(Command::MoveTo {
        pos: 5,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: into_cell,
        extend: true,
    })
    .unwrap();
    let copied = applied(&ed.execute(Command::Copy).unwrap())
        .clipboard
        .clone()
        .expect("a clipboard");
    ed.execute(Command::MoveTo {
        pos: 2,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(copied)).unwrap();
    assert!(ed.document().validate().is_empty(), "{:?}", shape(&ed));
    let blocks: Vec<(Vec<String>, String)> = shape(&ed)
        .into_iter()
        .take(3)
        .map(|(_, chain, text, _)| (chain, text))
        .collect();
    assert_eq!(
        blocks,
        [
            (vec![], "xne".to_owned()),
            (vec![builtin::TABLE.to_owned()], "a".to_owned()),
            (vec![], "y".to_owned()),
        ]
    );
}

#[test]
fn insert_table_inside_a_table_is_refused() {
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 1);
    type_text(&mut ed, "abcd");
    let before = shape(&ed);
    for at in [None, Some(2)] {
        if let Some(back) = at {
            let pos = cell_pos(&ed, &id, 0, 1) + back;
            ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
        } else {
            caret(&mut ed, &id, 1, 0);
        }
        let cmd = Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        };
        assert!(!ed.can(&cmd));
        let out = ed.execute(cmd).unwrap();
        assert!(
            matches!(out.rejection(), Some(Rejection::TableEdit(_))),
            "{out:?}"
        );
    }
    select(&mut ed, &id, 0, 0, 1, 1);
    let out = insert_table(&mut ed);
    assert!(
        matches!(out.rejection(), Some(Rejection::TableEdit(_))),
        "{out:?}"
    );
    assert_eq!(shape(&ed), before);
    assert!(ed.document().validate().is_empty());
}

#[test]
fn a_surface_without_tables_refuses_every_table_command() {
    let mut ed = Editor::with_document(
        testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac).tables(false),
    );
    let out = ed
        .execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    assert_eq!(out.rejection(), Some(&Rejection::TablesDisabled));
}

#[test]
fn a_table_command_outside_a_table_is_refused() {
    let mut ed = editor();
    type_text(&mut ed, "foo");
    for cmd in [
        Command::AddColumnAfter,
        Command::AddRowAfter,
        Command::DeleteRow,
        Command::DeleteColumn,
        Command::DeleteTable,
        Command::SplitCell,
        Command::GoToNextCell,
        Command::ToggleHeaderRow,
    ] {
        assert_eq!(
            ed.execute(cmd.clone()).unwrap().rejection(),
            Some(&Rejection::NotInTable),
            "{cmd:?}"
        );
    }
    assert_eq!(
        ed.execute(Command::MergeCells).unwrap().rejection(),
        Some(&Rejection::NoCellSelection)
    );
}

#[test]
fn a_caret_stays_in_its_cell_through_a_row_or_column_insert() {
    for cmd in [
        Command::AddColumnBefore,
        Command::AddColumnAfter,
        Command::AddRowBefore,
        Command::AddRowAfter,
    ] {
        let (mut ed, id) = with_table(2, 2);
        caret(&mut ed, &id, 1, 0);
        type_text(&mut ed, "ab");
        let cell = ed
            .document()
            .table(&id)
            .unwrap()
            .cell_at(1, 0)
            .unwrap()
            .cell
            .clone();
        ed.execute(cmd.clone()).unwrap();
        let doc = ed.document();
        let index = doc.table(&id).unwrap().cell(&cell).unwrap().blocks[0];
        let end = doc.block(index).unwrap().range.end;
        assert_eq!(ed.selection(), Selection::caret(end), "{cmd:?}");
        type_text(&mut ed, "c");
        let doc = ed.document();
        assert_eq!(doc.block_text(index).as_deref(), Some("abc"), "{cmd:?}");
    }
}

#[test]
fn delete_column_refuses_to_take_every_column() {
    let (mut ed, id) = with_table(2, 2);
    select(&mut ed, &id, 0, 0, 1, 1);
    let out = ed.execute(Command::DeleteColumn).unwrap();
    assert!(matches!(out.rejection(), Some(Rejection::TableEdit(_))));
    assert_eq!(ed.document().table(&id).unwrap().width(), 2);
}

#[test]
fn merge_needs_more_than_one_cell() {
    let (mut ed, id) = with_table(2, 2);
    select(&mut ed, &id, 0, 0, 0, 0);
    assert_eq!(
        ed.execute(Command::MergeCells).unwrap().rejection(),
        Some(&Rejection::NoCellSelection)
    );
    caret(&mut ed, &id, 0, 0);
    assert_eq!(
        ed.execute(Command::MergeCells).unwrap().rejection(),
        Some(&Rejection::NoCellSelection)
    );
}

#[test]
fn merge_keeps_the_text_of_every_cell_that_had_some() {
    let (mut ed, id) = with_table(2, 3);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "one");
    caret(&mut ed, &id, 1, 1);
    type_text(&mut ed, "two");
    select(&mut ed, &id, 0, 0, 1, 1);
    let out = ed.execute(Command::MergeCells).unwrap();
    assert_eq!(grid(&ed, &id), ["one/two - .", "^ ^ ."]);
    let change = out.table().expect("a table");
    assert_eq!(change.table, id);
    assert_eq!(change.cells.len(), 4, "every merged cell is reported");
    assert!(matches!(ed.selection(), Selection::Cells(_)));
}

fn merged_left_column() -> (Editor, TableId) {
    let (mut ed, id) = with_table(2, 2);
    for (row, col, text) in [(0, 0, "a"), (0, 1, "b"), (1, 0, "c"), (1, 1, "d")] {
        caret(&mut ed, &id, row, col);
        type_text(&mut ed, text);
    }
    select(&mut ed, &id, 0, 0, 1, 0);
    applied(&ed.execute(Command::MergeCells).unwrap());
    assert_eq!(grid(&ed, &id), ["a/c b", "^ d"]);
    (ed, id)
}

#[test]
fn backspace_at_the_start_of_a_merged_cells_second_paragraph_joins_them() {
    let (mut ed, id) = merged_left_column();
    let second = {
        let doc = ed.document();
        let index = doc.table(&id).unwrap().cell_at(0, 0).unwrap().blocks[1];
        doc.block(index).unwrap().range.start + 1
    };
    ed.execute(Command::MoveTo {
        pos: second,
        extend: false,
    })
    .unwrap();
    applied(
        &ed.execute(Command::DeleteBackward(
            proseframe::engine::Granularity::Grapheme,
        ))
        .unwrap(),
    );
    assert_eq!(grid(&ed, &id), ["ac b", "^ d"]);
    assert!(ed.document().validate().is_empty());
}

#[test]
fn right_at_the_end_of_a_merged_cells_first_paragraph_goes_to_its_second() {
    let (mut ed, id) = merged_left_column();
    let (end_of_a, start_of_c) = {
        let doc = ed.document();
        let blocks = doc
            .table(&id)
            .unwrap()
            .cell_at(0, 0)
            .unwrap()
            .blocks
            .clone();
        (
            doc.block(blocks[0]).unwrap().range.end,
            doc.block(blocks[1]).unwrap().range.start + 1,
        )
    };
    ed.execute(Command::MoveTo {
        pos: end_of_a,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveBy {
        unit: proseframe::engine::MoveUnit::Grapheme,
        direction: proseframe::engine::Direction::Forward,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.selection().head(), start_of_c);
}

#[test]
fn merge_drops_an_empty_top_left_cell_that_opens_the_document() {
    let (mut ed, id) = with_table(1, 2);
    let first = ed
        .document()
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .blocks[0];
    assert_eq!(first, 0, "the table opens the document");
    caret(&mut ed, &id, 0, 1);
    type_text(&mut ed, "x");
    select(&mut ed, &id, 0, 0, 0, 1);
    applied(&ed.execute(Command::MergeCells).unwrap());
    assert_eq!(grid(&ed, &id), ["x -"]);
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn merge_keeps_the_role_of_the_top_left_cell() {
    for (header_top, want) in [(true, "#body"), (false, "head")] {
        let (mut ed, id) = with_table(2, 1);
        caret(&mut ed, &id, if header_top { 0 } else { 1 }, 0);
        ed.execute(Command::ToggleHeaderCell).unwrap();
        caret(&mut ed, &id, 1, 0);
        type_text(&mut ed, if header_top { "body" } else { "head" });
        select(&mut ed, &id, 0, 0, 1, 0);
        applied(&ed.execute(Command::MergeCells).unwrap());
        assert_eq!(grid(&ed, &id), [want, "^"], "header on top: {header_top}");
        assert!(ed.document().validate().is_empty());
    }
}

#[test]
fn toggle_header_row_decides_by_the_whole_first_row() {
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 0);
    ed.execute(Command::ToggleHeaderRow).unwrap();
    assert_eq!(grid(&ed, &id), ["#. #.", ". ."]);
    ed.execute(Command::ToggleHeaderRow).unwrap();
    assert_eq!(grid(&ed, &id), [". .", ". ."]);
    caret(&mut ed, &id, 0, 0);
    ed.execute(Command::ToggleHeaderCell).unwrap();
    assert_eq!(grid(&ed, &id), ["#. .", ". ."]);
    ed.execute(Command::ToggleHeaderRow).unwrap();
    assert_eq!(grid(&ed, &id), ["#. #.", ". ."]);
}

#[test]
fn set_cell_attr_refuses_an_identity_and_a_span_that_does_not_fit() {
    let (mut ed, id) = with_table(1, 2);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "kept");
    for (key, value) in [
        ("col", AttrValue::Str("nowhere".into())),
        ("row", AttrValue::Str("nowhere".into())),
        ("rowspan", AttrValue::Int(2)),
        ("colspan", AttrValue::Int(2)),
    ] {
        let cmd = Command::SetCellAttr {
            key: key.into(),
            value,
        };
        assert!(!ed.can(&cmd), "{key}");
        let out = ed.execute(cmd).unwrap();
        assert!(
            matches!(out.rejection(), Some(Rejection::TableEdit(_))),
            "{key}: {out:?}"
        );
    }
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    assert_eq!(grid(&ed, &id), ["kept ."]);
}

#[test]
fn set_cell_attr_leaves_a_spanning_cell_that_reaches_in_from_outside() {
    let (mut ed, id) = with_table(3, 3);
    fill(&mut ed, &id);
    select(&mut ed, &id, 1, 0, 1, 1);
    ed.execute(Command::MergeCells).unwrap();
    select(&mut ed, &id, 0, 1, 1, 2);
    let out = ed
        .execute(Command::SetCellAttr {
            key: proseframe::model::HEADER_ATTR.to_owned(),
            value: AttrValue::Bool(true),
        })
        .unwrap();
    let touched = out.table().expect("a table change").cells.len();
    assert_eq!(touched, 3, "the three cells whose corner is inside");
    assert_eq!(grid(&ed, &id), ["x #x #x", "x/x - #x", "x x x"]);
}

#[test]
fn tab_walks_the_cells_and_shift_tab_walks_back() {
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 0);
    let tab = proseframe::engine::Keystroke::parse("tab").unwrap();
    let shift_tab = proseframe::engine::Keystroke::parse("shift-tab").unwrap();
    ed.handle_key(&tab).unwrap();
    assert_eq!(ed.selection().head(), cell_pos(&ed, &id, 0, 1));
    ed.handle_key(&tab).unwrap();
    assert_eq!(ed.selection().head(), cell_pos(&ed, &id, 1, 0));
    ed.handle_key(&shift_tab).unwrap();
    assert_eq!(ed.selection().head(), cell_pos(&ed, &id, 0, 1));
    caret(&mut ed, &id, 1, 1);
    assert!(ed.handle_key(&tab).unwrap().rejection().is_some());
}

#[test]
fn tab_outside_a_table_still_indents_a_list_item() {
    let mut ed = editor();
    ed.execute(Command::ToggleList("unordered-list-item".into()))
        .unwrap();
    type_text(&mut ed, "one");
    ed.execute(Command::SplitBlock).unwrap();
    type_text(&mut ed, "two");
    let tab = proseframe::engine::Keystroke::parse("tab").unwrap();
    assert!(ed.handle_key(&tab).unwrap().is_applied());
    let block = ed.document().block(1).unwrap().block;
    assert_eq!(block.parents.len(), 1);
}

#[test]
fn a_delete_never_joins_two_cells() {
    let (mut ed, id) = with_table(1, 2);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "left");
    caret(&mut ed, &id, 0, 1);
    type_text(&mut ed, "right");
    let before = ed.document().block_count();

    let pos = cell_pos(&ed, &id, 0, 1);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(grid(&ed, &id), ["left right"]);
    assert_eq!(ed.document().block_count(), before);

    let end = ed
        .document()
        .block(
            ed.document()
                .table(&id)
                .unwrap()
                .cell_at(0, 0)
                .unwrap()
                .blocks[0],
        )
        .unwrap()
        .range
        .end;
    ed.execute(Command::MoveTo {
        pos: end,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::DeleteForward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(grid(&ed, &id), ["left right"]);
    assert_eq!(ed.document().block_count(), before);
}

#[test]
fn a_delete_never_joins_a_cell_with_a_block_outside_the_table() {
    let mut ed = editor();
    type_text(&mut ed, "above");
    let out = ed
        .execute(Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        })
        .unwrap();
    let id = out.table().unwrap().table.clone();
    let before = ed.document().block_count();
    let pos = cell_pos(&ed, &id, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(ed.document().block_count(), before);
    assert_eq!(ed.document().block_text(0).unwrap(), "above");
}

#[test]
fn enter_inside_a_cell_makes_a_second_block_of_that_cell() {
    let (mut ed, id) = with_table(1, 2);
    select(&mut ed, &id, 0, 0, 0, 1);
    ed.execute(Command::MergeCells).unwrap();
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "one");
    ed.execute(Command::SplitBlock).unwrap();
    type_text(&mut ed, "two");
    assert_eq!(grid(&ed, &id), ["one/two -"]);
    let map = ed.document().table(&id).unwrap();
    let cell = map.cell_at(0, 0).unwrap();
    assert_eq!(cell.blocks.len(), 2);
    assert_eq!(cell.colspan(), 2);
    let second = ed.document().block(cell.blocks[1]).unwrap().block;
    assert_eq!(second.attr(proseframe::model::COLSPAN_ATTR), None);
}

#[test]
fn block_rules_and_list_toggles_work_inside_a_cell() {
    let (mut ed, id) = with_table(1, 2);
    caret(&mut ed, &id, 0, 0);
    for c in "## Head".chars() {
        let key = if c == ' ' {
            "space".to_owned()
        } else {
            c.to_string()
        };
        ed.handle_key(&proseframe::engine::Keystroke::parse(&key).unwrap())
            .unwrap();
    }
    let index = ed
        .document()
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .blocks[0];
    let block = ed.document().block(index).unwrap().block;
    assert_eq!(block.type_name, proseframe::model::builtin::HEADING);
    assert_eq!(
        block.parents,
        vec![proseframe::model::builtin::TABLE.to_owned()]
    );
    assert!(block.is_cell(), "it is still the cell it was");

    caret(&mut ed, &id, 0, 1);
    ed.execute(Command::ToggleList("unordered-list-item".into()))
        .unwrap();
    let index = ed
        .document()
        .table(&id)
        .unwrap()
        .cell_at(0, 1)
        .unwrap()
        .blocks[0];
    let block = ed.document().block(index).unwrap().block;
    assert_eq!(block.type_name, "unordered-list-item");
    assert!(block.is_cell());
}

#[test]
fn a_cell_cannot_be_lifted_out_of_its_table() {
    let (mut ed, id) = with_table(1, 1);
    caret(&mut ed, &id, 0, 0);
    let out = ed.execute(Command::Lift).unwrap();
    assert_eq!(out.rejection(), Some(&Rejection::NothingToLift));
    assert_eq!(ed.document().table(&id).unwrap().grid_cells().len(), 1);
}

#[test]
fn a_cell_selection_is_its_own_kind_and_a_caret_move_drops_it() {
    let (mut ed, id) = with_table(2, 2);
    assert!(matches!(ed.selection(), Selection::Text { .. }));
    select(&mut ed, &id, 0, 0, 1, 1);
    let Selection::Cells(cells) = ed.selection() else {
        panic!("expected a cell selection");
    };
    assert_eq!(cells.table, id);
    assert!(!cells.is_single());
    caret(&mut ed, &id, 0, 0);
    assert!(matches!(ed.selection(), Selection::Text { .. }));
    assert!(ed.cell_selection().is_none());
}

#[test]
fn a_cell_selection_puts_its_head_and_anchor_around_the_head_cell() {
    let (mut ed, id) = with_table(3, 3);
    fill(&mut ed, &id);
    for (anchor, head) in [((0, 0), (1, 2)), ((1, 2), (0, 0)), ((0, 2), (2, 0))] {
        select(&mut ed, &id, anchor.0, anchor.1, head.0, head.1);
        let expected = {
            let doc = ed.document();
            let map = doc.table(&id).expect("a table");
            let index = *map
                .cell_at(head.0, head.1)
                .expect("in the grid")
                .blocks
                .first()
                .expect("a block");
            doc.block(index).expect("a block").text_range()
        };
        assert_eq!(
            (ed.selection().from(), ed.selection().to()),
            (expected.start, expected.end),
            "the head cell is {head:?}"
        );
    }
}

#[test]
fn a_whole_row_selection_grows_with_a_new_column() {
    let (mut ed, id) = with_table(3, 3);
    fill(&mut ed, &id);
    select(&mut ed, &id, 1, 0, 1, 2);
    ed.execute(Command::AddColumnAfter).unwrap();
    let doc = ed.document();
    let map = doc.table(&id).expect("a table");
    let rect = ed
        .cell_selection()
        .expect("still a cell selection")
        .rect(&map)
        .expect("a rectangle");
    assert_eq!(map.width(), 4);
    assert_eq!((rect.top, rect.bottom, rect.left, rect.right), (1, 2, 0, 4));
}

#[test]
fn a_rectangle_in_the_middle_does_not_grow_with_a_new_row() {
    let (mut ed, id) = with_table(3, 3);
    fill(&mut ed, &id);
    select(&mut ed, &id, 0, 1, 1, 1);
    ed.execute(Command::AddRowAfter).unwrap();
    let doc = ed.document();
    let map = doc.table(&id).expect("a table");
    let rect = ed
        .cell_selection()
        .expect("still a cell selection")
        .rect(&map)
        .expect("a rectangle");
    assert_eq!(map.height(), 4);
    assert_eq!((rect.top, rect.bottom), (0, 2));
}

#[test]
fn a_cell_selection_snaps_to_the_span_hull() {
    let (mut ed, id) = with_table(3, 3);
    select(&mut ed, &id, 1, 1, 2, 2);
    ed.execute(Command::MergeCells).unwrap();
    select(&mut ed, &id, 0, 0, 1, 1);
    let map = ed.document().table(&id).unwrap();
    let cells = ed.cell_selection().unwrap();
    let rect = cells.rect(&map).unwrap();
    assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (0, 0, 3, 3));
}

#[test]
fn a_table_command_reports_its_table_and_its_cells() {
    let (mut ed, id) = with_table(2, 2);
    let out = ed.execute(Command::AddRowAfter).unwrap();
    let change = applied(&out).table.as_deref().expect("a table change");
    assert_eq!(change.table, id);
    assert_eq!(change.cells.len(), 2, "the new row's cells");
    let out = ed.execute(Command::InsertText("x".into())).unwrap();
    assert!(applied(&out).table.is_none());
}

#[test]
fn a_plugin_sees_a_table_command_like_any_other() {
    use proseframe::document::{Plugin, PluginKey, Read, Request};
    use proseframe::engine::Rejection;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Watcher {
        seen: Rc<RefCell<Vec<String>>>,
        refuse_rows: bool,
    }
    impl Plugin for Watcher {
        fn allows(&self, request: &Request<'_>, _: &Read<'_>) -> Result<(), Rejection> {
            let Some(cmd) = request.command() else {
                return Ok(());
            };
            self.seen.borrow_mut().push(format!("{cmd:?}"));
            if self.refuse_rows && matches!(cmd, Command::AddRowAfter) {
                return Err(Rejection::Plugin("no more rows".into()));
            }
            Ok(())
        }
        fn finished(&mut self, _: &Request<'_>, outcome: &Outcome, _: &Read<'_>) {
            if let Some(change) = outcome.table() {
                self.seen
                    .borrow_mut()
                    .push(format!("touched {} cells", change.cells.len()));
            }
        }
    }
    static WATCHER: PluginKey<Watcher> = PluginKey::new("watcher");

    let seen = Rc::new(RefCell::new(Vec::new()));
    let (mut ed, id) = with_table(2, 2);
    ed.install(
        &WATCHER,
        Watcher {
            seen: Rc::clone(&seen),
            refuse_rows: false,
        },
    )
    .unwrap();
    ed.execute(Command::AddColumnAfter).unwrap();
    assert!(seen.borrow().iter().any(|s| s.contains("AddColumnAfter")));
    assert!(seen.borrow().iter().any(|s| s == "touched 2 cells"));

    ed.uninstall(&WATCHER).unwrap();
    ed.install(
        &WATCHER,
        Watcher {
            seen,
            refuse_rows: true,
        },
    )
    .unwrap();
    let out = ed.execute(Command::AddRowAfter).unwrap();
    assert_eq!(
        out.rejection(),
        Some(&Rejection::Plugin("no more rows".into()))
    );
    assert_eq!(ed.document().table(&id).unwrap().height(), 2);
}

#[test]
fn each_table_command_is_one_undo_entry() {
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "a");
    ed.execute(Command::AddColumnAfter).unwrap();
    assert_eq!(ed.document().table(&id).unwrap().width(), 3);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().table(&id).unwrap().width(), 2);
    assert_eq!(grid(&ed, &id), ["a .", ". ."]);
    ed.execute(Command::Redo).unwrap();
    assert_eq!(ed.document().table(&id).unwrap().width(), 3);

    ed.execute(Command::DeleteTable).unwrap();
    assert!(ed.document().table(&id).is_none());
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().table(&id).unwrap().width(), 3);
}

#[test]
fn a_row_added_right_after_typing_at_the_end_of_its_row_is_an_undo_step_of_its_own() {
    let (mut ed, id) = with_table(2, 2);
    let mut clock = 10_000;
    let mut at = |ed: &mut Editor, cmd: Command| {
        clock += 100;
        ed.set_time_ms(clock);
        ed.execute(cmd).unwrap();
    };
    caret(&mut ed, &id, 0, 1);
    at(&mut ed, Command::InsertText("x".into()));
    let typed = ed.document().undo_depth();
    at(&mut ed, Command::AddRowAfter);
    assert_eq!(
        ed.document().undo_depth(),
        typed + 1,
        "the row is a step of its own"
    );
    at(&mut ed, Command::AddRowAfter);
    assert_eq!(
        ed.document().undo_depth(),
        typed + 1,
        "a second row joins the first"
    );
    let pos = cell_pos(&ed, &id, 1, 0);
    at(&mut ed, Command::MoveTo { pos, extend: false });
    at(&mut ed, Command::InsertText("y".into()));
    assert_eq!(
        ed.document().undo_depth(),
        typed + 1,
        "typing in a new row joins the rows"
    );
    assert_eq!(grid(&ed, &id), [". x", "y .", ". .", ". ."]);
    at(&mut ed, Command::Undo);
    assert_eq!(grid(&ed, &id), [". x", ". ."]);
    at(&mut ed, Command::Undo);
    assert_eq!(grid(&ed, &id), [". .", ". ."]);
}

#[test]
fn undo_of_a_row_or_column_command_after_an_undone_delete_table_restores_the_table() {
    for command in [
        Command::DeleteRow,
        Command::DeleteColumn,
        Command::AddRowAfter,
        Command::AddColumnBefore,
    ] {
        let (mut ed, id) = with_table(3, 3);
        let mut clock = 10_000;
        let mut run = |ed: &mut Editor, cmd: Command| {
            clock += 5_000;
            ed.set_time_ms(clock);
            let out = ed.execute(cmd.clone()).unwrap();
            assert!(out.is_applied(), "{cmd:?}: {out:?}");
        };
        fill(&mut ed, &id);
        caret(&mut ed, &id, 1, 1);
        let start = grid(&ed, &id);
        run(&mut ed, command.clone());
        let edited = grid(&ed, &id);
        run(&mut ed, Command::DeleteTable);
        run(&mut ed, Command::Undo);
        assert_eq!(grid(&ed, &id), edited, "{command:?}: the first undo");
        run(&mut ed, Command::Undo);
        assert_eq!(grid(&ed, &id), start, "{command:?}: the second undo");
        assert!(
            ed.document().validate().is_empty(),
            "{command:?}: {:?}",
            ed.document().validate()
        );
        run(&mut ed, Command::Redo);
        assert_eq!(grid(&ed, &id), edited, "{command:?}: redo");
        run(&mut ed, Command::Redo);
        assert!(ed.document().table(&id).is_none(), "{command:?}: redo");
    }
}

#[test]
fn a_command_that_does_not_know_about_a_rectangle_collapses_it_first() {
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "a");
    caret(&mut ed, &id, 1, 1);
    type_text(&mut ed, "d");
    select(&mut ed, &id, 0, 0, 1, 1);

    let out = ed.execute(Command::SplitBlock).unwrap();
    assert!(applied(&out).cells_collapsed, "the caller is told");
    assert!(
        matches!(ed.selection(), Selection::Text { .. }),
        "the rectangle is gone"
    );
    let doc = ed.document();
    let map = doc.table(&id).expect("a table");
    assert_eq!(
        map.cell_at(0, 0).unwrap().blocks.len(),
        2,
        "the anchor cell split"
    );
    assert_eq!(
        map.cell_at(1, 1).unwrap().blocks.len(),
        1,
        "the head cell is untouched"
    );
}

#[test]
fn a_command_that_knows_about_a_rectangle_keeps_it() {
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "a");
    select(&mut ed, &id, 0, 0, 1, 1);

    let out = ed.execute(Command::Copy).unwrap();
    assert!(!applied(&out).cells_collapsed);
    assert!(matches!(ed.selection(), Selection::Cells(_)));

    let out = ed
        .execute(Command::ToggleFormat(proseframe::model::Mark::flag("bold")))
        .unwrap();
    assert!(!applied(&out).cells_collapsed);
    assert!(matches!(ed.selection(), Selection::Cells(_)));
    assert_eq!(grid(&ed, &id), ["a .", ". ."], "and nothing moved");
}

#[test]
fn composing_over_a_cell_selection_composes_in_its_head_cell() {
    use proseframe::engine::ClipboardPayload;
    let paste = |ed: &mut Editor, html: &str| {
        ed.execute(Command::Paste(ClipboardPayload {
            text: "fallback".into(),
            fragment: None,
            html: Some(html.into()),
        }))
        .unwrap();
    };
    let (mut ed, id) = with_table(2, 2);
    caret(&mut ed, &id, 0, 0);
    type_text(&mut ed, "a");
    select(&mut ed, &id, 0, 0, 0, 1);
    paste(&mut ed, "<img src=\"y.png\" alt=\"pic\">");
    let Selection::Cells(cells) = ed.selection().clone() else {
        panic!("the pasted rectangle is selected: {:?}", ed.selection());
    };
    let before = ed.document().spans();

    ed.set_time_ms(60_000);
    ed.begin_composition().unwrap();
    ed.update_composition("に", 1).unwrap();
    ed.end_composition().unwrap();
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    let map = ed.document().table(&id).unwrap();
    let head = map.cell(&cells.head).unwrap();
    assert_eq!(
        ed.document().block_text(head.blocks[0]).as_deref(),
        Some("に"),
        "{:?}",
        grid(&ed, &id)
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().spans(), before, "one undo entry");
}

#[test]
fn insert_table_over_a_selected_image_takes_its_place() {
    use proseframe::engine::ClipboardPayload;
    let mut ed = editor();
    type_text(&mut ed, "a");
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::InsertHorizontalRule).unwrap();
    ed.execute(Command::Paste(ClipboardPayload {
        text: "fallback".into(),
        fragment: None,
        html: Some("<img src=\"y.png\" alt=\"pic\">".into()),
    }))
    .unwrap();
    assert!(
        matches!(ed.selection(), Selection::Node { pos: 1, .. }),
        "the image"
    );
    let out = ed
        .execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let id = applied(&out).table.as_ref().expect("a table").table.clone();
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    let kinds: Vec<String> = ed
        .document()
        .blocks()
        .map(|b| b.block.type_name.clone())
        .collect();
    assert_eq!(kinds[0], "horizontal-rule");
    assert!(!kinds.contains(&"image".to_owned()), "{kinds:?}");
    assert_eq!(grid(&ed, &id), [". .", ". ."]);
}
