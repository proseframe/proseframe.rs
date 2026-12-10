use proseframe::engine::{ClipboardPayload, Command, Editor, Outcome, Platform, SurfaceConfig};
use proseframe::model::TableId;
use proseframe::model::testing;

fn table_with_a_phantom_row() -> (Editor, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    let map = doc.table(&id).expect("a table");
    let top = map.cell_at(0, 0).expect("in the grid").cell.clone();
    let bottom = map.cell_at(1, 1).expect("in the grid").cell.clone();
    let mut peer = doc.fork().unwrap();
    doc.merge_cells(&id, &top, &bottom).unwrap();
    peer.insert_row(&id, 1).unwrap();
    doc.merge(&mut peer).unwrap();

    let map = doc.table(&id).expect("a table");
    assert!(
        map.cells().any(|c| c.phantom),
        "the case needs a phantom slot"
    );
    let ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    (ed, id)
}

fn put_caret_in_the_first_cell(ed: &mut Editor, id: &TableId) {
    let index = *ed
        .document()
        .table(id)
        .expect("a table")
        .cell_at(0, 0)
        .expect("in the grid")
        .blocks
        .first()
        .expect("a block");
    let pos = ed.document().block(index).expect("a block").range.start + 1;
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
}

fn headers(ed: &Editor, id: &TableId) -> Vec<String> {
    let doc = ed.document();
    let map = doc.table(id).expect("a table");
    (0..map.height())
        .map(|row| {
            (0..map.width())
                .map(|col| {
                    let cell = map.cell_at(row, col).expect("in the grid");
                    match (cell.phantom, cell.header) {
                        (true, true) => "?#",
                        (true, false) => "?.",
                        (false, true) => "#",
                        (false, false) => ".",
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

#[test]
fn toggle_header_column_works_on_a_grid_that_holds_a_phantom() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut ed, id) = table_with_a_phantom_row();
    put_caret_in_the_first_cell(&mut ed, &id);
    let before = headers(&ed, &id);
    let out = ed.execute(Command::ToggleHeaderColumn).unwrap();
    assert!(
        !matches!(out, Outcome::Rejected(_)),
        "a phantom slot is not a reason to refuse: was {before:?}"
    );
    let after = headers(&ed, &id);
    assert_ne!(after, before, "something became a header: {after:?}");
}

#[test]
fn toggle_header_row_works_on_the_row_a_phantom_is_in() {
    if !testing::skip_unless_merge() {
        return;
    }
    let (mut ed, id) = table_with_a_phantom_row();
    put_caret_in_the_first_cell(&mut ed, &id);
    let out = ed.execute(Command::ToggleHeaderRow).unwrap();
    assert!(
        !matches!(out, Outcome::Rejected(_)),
        "the caret's row toggles whatever else the grid holds"
    );
}

fn table_with_a_phantom_at(row: usize, col: usize) -> (Editor, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 2, 2).unwrap();
    let index = doc.table(&id).unwrap().cell_at(row, col).unwrap().blocks[0];
    doc.delete_block(index).unwrap();
    assert!(doc.table(&id).unwrap().cell_at(row, col).unwrap().phantom);
    (
        Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac)),
        id,
    )
}

#[test]
fn tab_goes_past_a_phantom_slot() {
    let (mut ed, id) = table_with_a_phantom_at(0, 1);
    put_caret_in_the_first_cell(&mut ed, &id);
    let out = ed.execute(Command::GoToNextCell).unwrap();
    assert!(!matches!(out, Outcome::Rejected(_)), "{out:?}");
    let next = ed
        .document()
        .table(&id)
        .unwrap()
        .cell_at(1, 0)
        .unwrap()
        .cell
        .clone();
    let here = |ed: &Editor| {
        let pos = ed.selection().head() - 1;
        ed.document().cell_of(pos).map(|(_, c)| c)
    };
    assert_eq!(here(&ed), Some(next));
    ed.execute(Command::GoToPreviousCell).unwrap();
    let first = ed
        .document()
        .table(&id)
        .unwrap()
        .cell_at(0, 0)
        .unwrap()
        .cell
        .clone();
    assert_eq!(here(&ed), Some(first));
}

#[test]
fn a_paste_over_a_rectangle_with_a_phantom_fills_it() {
    let (mut ed, id) = table_with_a_phantom_at(1, 1);
    let pos = |ed: &Editor, row: usize, col: usize| {
        let index = ed
            .document()
            .table(&id)
            .unwrap()
            .cell_at(row, col)
            .unwrap()
            .blocks[0];
        ed.document().block(index).unwrap().range.start + 1
    };
    let (anchor, head) = (pos(&ed, 0, 1), pos(&ed, 1, 0));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    let out = ed
        .execute(Command::Paste(ClipboardPayload::plain("z")))
        .unwrap();
    assert!(!matches!(out, Outcome::Rejected(_)), "{out:?}");
    let map = ed.document().table(&id).unwrap();
    assert!(map.grid_cells().iter().all(|c| !c.phantom));
    let texts: Vec<String> = map
        .grid_cells()
        .iter()
        .map(|c| ed.document().block_text(c.blocks[0]).unwrap_or_default())
        .collect();
    assert_eq!(texts, ["z", "z", "z", "z"]);
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}
