use proseframe::engine::{Command, Editor};
use proseframe::model::TableId;

use super::editors::editor;

pub fn with_table(rows: usize, cols: usize) -> (Editor, TableId) {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows,
            cols,
            header_row: false,
        })
        .expect("insert");
    let id = out.table().expect("a table").table.clone();
    (ed, id)
}

pub fn cell_pos(ed: &Editor, id: &TableId, row: usize, col: usize) -> usize {
    let doc = ed.document();
    let map = doc.table(id).expect("a table");
    let cell = map.cell_at(row, col).expect("in the grid");
    let index = *cell.blocks.first().expect("a block");
    doc.block(index).expect("a block").range.start + 1
}

pub fn type_in(ed: &mut Editor, id: &TableId, row: usize, col: usize, text: &str) {
    let pos = cell_pos(ed, id, row, col);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::InsertText(text.to_owned())).unwrap();
}

pub fn grid(ed: &Editor, id: &TableId) -> Vec<String> {
    picture(ed, id, true)
}

pub fn slots(ed: &Editor, id: &TableId) -> Vec<String> {
    if ed.document().table(id).is_none() {
        return vec!["<no table>".to_owned()];
    }
    picture(ed, id, false)
}

fn picture(ed: &Editor, id: &TableId, mark_spans: bool) -> Vec<String> {
    let doc = ed.document();
    let map = doc.table(id).expect("a table");
    (0..map.height())
        .map(|row| {
            (0..map.width())
                .map(|col| {
                    let cell = map.cell_at(row, col).expect("in the grid");
                    if mark_spans && cell.rect.top < row {
                        return "^".to_owned();
                    }
                    if mark_spans && cell.rect.left < col {
                        return "-".to_owned();
                    }
                    let text = cell
                        .blocks
                        .iter()
                        .map(|&i| doc.block_text(i).unwrap_or_default())
                        .collect::<Vec<_>>()
                        .join("/");
                    let mut out = String::new();
                    if cell.phantom {
                        out.push('?');
                    }
                    if cell.header {
                        out.push('#');
                    }
                    out.push_str(if text.is_empty() { "." } else { &text });
                    out
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}
