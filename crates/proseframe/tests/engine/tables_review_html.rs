use crate::engine::common::editors::editor;
use crate::engine::common::tables::{cell_pos, slots, type_in};
use proseframe::engine::{ClipboardPayload, Command, Editor, from_html};

fn paste_foreign(html: &str) -> Editor {
    let mut ed = editor();
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        html: Some(html.to_owned()),
        fragment: None,
    }))
    .expect("a paste of a table is not an error");
    ed
}

#[test]
fn a_table_pasted_from_a_web_page_with_bare_cell_text_becomes_a_table() {
    let ed = paste_foreign("<table><tbody><tr><td>one</td><td>two</td></tr></tbody></table>");
    let ids = ed.document().tables();
    assert_eq!(ids.len(), 1, "one table arrived");
    assert_eq!(slots(&ed, &ids[0]), ["one two"]);
}

#[test]
fn a_table_pasted_from_a_web_page_with_nested_paragraphs_becomes_a_table() {
    let ed = paste_foreign(
        "<table><tbody><tr><td><p>one</p></td><td><p>two</p></td></tr></tbody></table>",
    );
    let ids = ed.document().tables();
    assert_eq!(ids.len(), 1, "the side object was created");
    let map = ed.document().table(&ids[0]).expect("a table");
    assert!(
        map.orphans().is_empty(),
        "no cell is orphaned: {:?}",
        map.orphans()
            .iter()
            .map(|c| c.cell.to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(slots(&ed, &ids[0]), ["one two"]);
}

#[test]
fn a_pasted_table_keeps_its_rowspan_and_colspan() {
    let ed = paste_foreign(
        "<table><tbody>\
         <tr><td rowspan=\"2\"><p>a</p></td><td colspan=\"2\"><p>b</p></td></tr>\
         <tr><td><p>c</p></td><td><p>d</p></td></tr>\
         </tbody></table>",
    );
    let ids = ed.document().tables();
    assert_eq!(ids.len(), 1);
    let map = ed.document().table(&ids[0]).expect("a table");
    assert_eq!((map.height(), map.width()), (2, 3));
    assert_eq!(map.cell_at(0, 0).expect("in the grid").rowspan(), 2);
    assert_eq!(map.cell_at(0, 1).expect("in the grid").colspan(), 2);
}

#[test]
fn a_th_in_the_middle_of_a_row_is_the_only_header_cell() {
    let ed = paste_foreign(
        "<table><tbody><tr><td><p>a</p></td><th><p>b</p></th><td><p>c</p></td></tr></tbody></table>",
    );
    let ids = ed.document().tables();
    assert_eq!(ids.len(), 1);
    assert_eq!(slots(&ed, &ids[0]), ["a #b c"]);
}

#[test]
fn a_td_holding_a_list_keeps_the_list_in_that_cell() {
    let ed = paste_foreign(
        "<table><tbody><tr><td><ul><li>a</li><li>b</li></ul></td><td><p>x</p></td></tr></tbody></table>",
    );
    let ids = ed.document().tables();
    assert_eq!(ids.len(), 1);
    let doc = ed.document();
    let map = doc.table(&ids[0]).expect("a table");
    let cell = map.cell_at(0, 0).expect("in the grid");
    assert_eq!(cell.blocks.len(), 2, "two list items, one cell");
    for &index in &cell.blocks {
        let block = doc.block(index).expect("a block").block;
        assert!(
            block.type_name.contains("list-item"),
            "the list survived: {}",
            block.type_name
        );
    }
    assert_eq!(slots(&ed, &ids[0]), ["a/b x"]);
}

#[test]
fn a_pasted_data_colwidth_lands_in_the_side_object_and_not_on_the_block() {
    let ed = paste_foreign(
        "<table><tbody><tr><td data-colwidth=\"90\"><p>a</p></td><td><p>b</p></td></tr></tbody></table>",
    );
    let ids = ed.document().tables();
    assert_eq!(ids.len(), 1);
    let doc = ed.document();
    let map = doc.table(&ids[0]).expect("a table");
    assert_eq!(map.column_width(&map.cols()[0]), Some(90));
    for block in doc.blocks() {
        assert!(
            block.block.attr("colwidth").is_none(),
            "block {} still carries the traveling width",
            block.index
        );
    }
}

#[test]
fn a_merge_across_rows_survives_the_html_round_trip() {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 3,
            cols: 3,
            header_row: false,
        })
        .unwrap();
    let id = out.table().expect("a table").table.clone();
    for row in 0..3 {
        for col in 0..3 {
            type_in(&mut ed, &id, row, col, &format!("{row}{col}"));
        }
    }
    let anchor = cell_pos(&ed, &id, 1, 2);
    let head = cell_pos(&ed, &id, 2, 2);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::MergeCells).unwrap();
    let before = slots(&ed, &id);
    assert_eq!(before, ["00 01 02", "10 11 12/22", "20 21 12/22"]);

    ed.execute(Command::SelectAll).unwrap();
    let html = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .and_then(|c| c.html.clone())
        .expect("html");
    assert_eq!(
        html.matches("<tr>").count(),
        3,
        "a three-row table is three rows of HTML: {html}"
    );

    let back = paste_foreign(&html);
    let ids = back.document().tables();
    assert_eq!(ids.len(), 1, "one table came back");
    let map = back.document().table(&ids[0]).expect("a table");
    assert_eq!(
        (map.height(), map.width()),
        (3, 3),
        "the same grid: {:?}",
        slots(&back, &ids[0])
    );
    assert_eq!(map.cell_at(1, 2).expect("in the grid").rowspan(), 2);
}

#[test]
fn from_html_gives_a_bare_text_cell_its_cell_attributes() {
    let ed = editor();
    let blocks = from_html(
        "<table><tbody><tr><td>one</td><td>two</td></tr></tbody></table>",
        ed.document().schema(),
    )
    .blocks;
    for block in &blocks {
        let text: String = block.runs.iter().map(|r| r.text.as_str()).collect();
        assert!(
            block.block.is_cell(),
            "a block inside a table container must carry the triple, \
             but {:?} holding {text:?} does not",
            block.block.type_name
        );
    }
    assert_eq!(blocks.len(), 2, "two cells, two blocks");
}
