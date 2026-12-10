use crate::model::common::tables::with_table;
use proseframe::model::{Document, HEADER_ATTR, TableId};

fn roles(doc: &Document, id: &TableId) -> Vec<String> {
    let map = doc.table(id).expect("a table");
    (0..map.height())
        .map(|row| {
            (0..map.width())
                .map(|col| {
                    if map.cell_at(row, col).expect("in the grid").header {
                        "#"
                    } else {
                        "."
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn set_header(doc: &mut Document, id: &TableId, row: usize, col: usize) {
    let cell = doc
        .table(id)
        .expect("a table")
        .cell_at(row, col)
        .expect("in the grid")
        .cell
        .clone();
    doc.set_cell_attr(id, &cell, HEADER_ATTR, true).unwrap();
}

#[test]
fn a_new_column_takes_the_header_role_of_its_neighbor_in_each_row() {
    let (mut doc, id) = with_table(2, 2);
    set_header(&mut doc, &id, 0, 0);
    set_header(&mut doc, &id, 0, 1);
    assert_eq!(roles(&doc, &id), ["# #", ". ."]);

    doc.insert_column(&id, 1).unwrap();
    assert_eq!(
        roles(&doc, &id),
        ["# # #", ". . ."],
        "the header row has no hole in it"
    );
}

#[test]
fn a_new_row_takes_the_header_role_of_its_neighbor_in_each_column() {
    let (mut doc, id) = with_table(2, 2);
    set_header(&mut doc, &id, 0, 0);
    set_header(&mut doc, &id, 1, 0);
    assert_eq!(roles(&doc, &id), ["# .", "# ."]);

    doc.insert_row(&id, 1).unwrap();
    assert_eq!(
        roles(&doc, &id),
        ["# .", "# .", "# ."],
        "the header column has no hole in it"
    );
}

#[test]
fn a_column_added_at_the_edge_beside_a_header_column_is_plain() {
    let (mut doc, id) = with_table(2, 2);
    set_header(&mut doc, &id, 0, 1);
    set_header(&mut doc, &id, 1, 1);
    assert_eq!(roles(&doc, &id), [". #", ". #"]);

    doc.insert_column(&id, 2).unwrap();
    assert_eq!(roles(&doc, &id), [". # .", ". # ."]);
}
