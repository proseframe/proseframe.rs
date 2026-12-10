use proseframe::model::tablemap::CellRef;
use proseframe::model::testing;
use proseframe::model::{Document, TableId};

pub fn with_table(rows: usize, cols: usize) -> (Document, TableId) {
    let (mut doc, id) = with_table_in_history(rows, cols);
    (testing::without_history(&mut doc), id)
}

pub fn with_table_in_history(rows: usize, cols: usize) -> (Document, TableId) {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), rows, cols).unwrap();
    (doc, id)
}

pub fn cell(doc: &Document, id: &TableId, row: usize, col: usize) -> CellRef {
    doc.table(id)
        .expect("a table")
        .cell_at(row, col)
        .expect("in the grid")
        .cell
        .clone()
}

pub fn type_in(doc: &mut Document, id: &TableId, row: usize, col: usize, text: &str) {
    let index = doc
        .table(id)
        .expect("a table")
        .cell_at(row, col)
        .expect("in the grid")
        .blocks[0];
    let at = doc.block(index).expect("a block").text_range().end;
    doc.insert(at, text).unwrap();
}

pub fn grid(doc: &Document, id: &TableId) -> Vec<String> {
    let map = doc.table(id).expect("a table");
    let mut out = Vec::new();
    for row in 0..map.height() {
        for col in 0..map.width() {
            let cell = map.cell_at(row, col).expect("in the grid");
            out.push(format!(
                "{}{}",
                cell.cell,
                if cell.phantom { "?" } else { "" }
            ));
        }
    }
    out
}

pub fn texts(doc: &Document) -> Vec<String> {
    (0..doc.block_count())
        .filter_map(|i| doc.block_text(i))
        .filter(|t| !t.is_empty())
        .collect()
}

pub fn shape(doc: &Document, id: &TableId) -> Vec<String> {
    let Some(map) = doc.table(id) else {
        return vec!["<no table>".to_owned()];
    };
    (0..map.height())
        .map(|row| {
            (0..map.width())
                .map(|col| {
                    let cell = map.cell_at(row, col).expect("in the grid");
                    if cell.rect.top < row {
                        return "^".to_owned();
                    }
                    if cell.rect.left < col {
                        return "-".to_owned();
                    }
                    let text = cell
                        .blocks
                        .iter()
                        .map(|&i| doc.block_text(i).unwrap_or_default())
                        .collect::<Vec<_>>()
                        .join("/");
                    format!(
                        "{}{}",
                        if cell.phantom { "?" } else { "" },
                        if text.is_empty() {
                            ".".to_owned()
                        } else {
                            text
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}
