use crate::engine::common::editors::editor;
use crate::engine::common::tables::{cell_pos, type_in};
use proseframe::engine::{
    ClipboardPayload, Command, Editor, Platform, SurfaceConfig, from_html, to_html,
};
use proseframe::model::TableId;
use proseframe::model::testing;
use proseframe::model::{FragmentBlock, FragmentRun};

use crate::engine::common::cpu_time::cpu_timed;

fn blocks_of(ed: &Editor) -> Vec<FragmentBlock> {
    ed.document()
        .blocks()
        .map(|b| FragmentBlock {
            block: b.block.clone(),
            runs: ed
                .document()
                .block_runs(b.index)
                .unwrap_or_default()
                .iter()
                .map(|r| FragmentRun::new(r.text.clone(), r.formatting.clone()))
                .collect(),
        })
        .collect()
}

fn merged_table() -> (Editor, TableId) {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 2,
            cols: 3,
            header_row: false,
        })
        .unwrap();
    let id = out.table().expect("a table").table.clone();
    for (row, col, text) in [
        (0, 0, "A"),
        (0, 1, "B"),
        (0, 2, "C"),
        (1, 0, "x"),
        (1, 1, "y"),
        (1, 2, "z"),
    ] {
        type_in(&mut ed, &id, row, col, text);
    }
    let pos = cell_pos(&ed, &id, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::ToggleHeaderRow).unwrap();
    let anchor = cell_pos(&ed, &id, 1, 0);
    let head = cell_pos(&ed, &id, 1, 1);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::MergeCells).unwrap();
    (ed, id)
}

#[test]
fn a_table_is_written_as_a_table() {
    let (ed, _) = merged_table();
    assert_eq!(
        to_html(&blocks_of(&ed), ed.document().schema()),
        "<table><thead><tr><th><p>A</p></th><th><p>B</p></th>\
         <th><p>C</p></th></tr></thead><tbody><tr>\
         <td colspan=\"2\"><p>x</p><p>y</p></td><td><p>z</p></td>\
         </tr></tbody></table>"
    );
}

#[test]
fn only_a_leading_all_header_row_goes_in_a_thead() {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 3,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let id = out.table().unwrap().table.clone();
    let anchor = cell_pos(&ed, &id, 1, 0);
    let head = cell_pos(&ed, &id, 1, 1);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::ToggleHeaderCell).unwrap();
    let html = to_html(&blocks_of(&ed), ed.document().schema());
    assert!(!html.contains("<thead>"), "{html}");
    assert_eq!(html.matches("<th>").count(), 2, "{html}");
    assert!(!html.contains("</tbody><thead>"));

    let pos = cell_pos(&ed, &id, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::ToggleHeaderRow).unwrap();
    let html = to_html(&blocks_of(&ed), ed.document().schema());
    assert_eq!(html.matches("<thead>").count(), 1, "{html}");
    assert!(html.contains("</thead><tbody>"), "{html}");
}

#[test]
fn the_round_trip_keeps_the_grid_the_spans_and_the_header() {
    let (ed, _) = merged_table();
    let schema = ed.document().schema();
    let html = to_html(&blocks_of(&ed), schema);
    let back = from_html(&html, schema).blocks;
    assert_eq!(to_html(&back, schema), html, "written, read and written");
    let cells: Vec<&FragmentBlock> = back.iter().filter(|b| b.block.is_cell()).collect();
    assert_eq!(cells.len(), 6, "five cells, one of which is two blocks");
    assert!(cells.iter().take(3).all(|b| b.block.cell_header()));
    assert_eq!(cells[3].block.cell_colspan(), 2);
    assert_eq!(cells[3].block.cell_row(), cells[4].block.cell_row());
    assert_eq!(cells[3].block.cell_col(), cells[4].block.cell_col());
    assert_eq!(cells[4].block.cell_colspan(), 1);
    assert_ne!(cells[5].block.cell_col(), cells[3].block.cell_col());
}

#[test]
fn a_column_width_travels_as_data_colwidth() {
    let (mut ed, id) = merged_table();
    let cols = ed.document().table(&id).unwrap().cols().to_vec();
    ed.document_mut()
        .set_column_width(&id, &cols[2], Some(140))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed.copy_selection().expect("a copy");
    let html = payload.html.expect("html");
    assert!(html.contains("data-colwidth=\"140\""), "{html}");
    let back = from_html(&html, ed.document().schema()).blocks;
    let widths: Vec<i64> = back
        .iter()
        .filter_map(|b| b.block.int_attr(proseframe::model::tables::WIDTH_ATTR))
        .collect();
    assert_eq!(widths, [140]);
}

#[test]
fn a_foreign_table_reads_as_a_table() {
    let ed = editor();
    let back = from_html(
        "<table><tr><th>Name</th><th>Role</th></tr>\
         <tr><td rowspan=2>Kim</td><td>lead</td></tr>\
         <tr><td>writer</td></tr></table>",
        ed.document().schema(),
    )
    .blocks;
    let cells: Vec<&FragmentBlock> = back.iter().filter(|b| b.block.is_cell()).collect();
    assert_eq!(cells.len(), 5);
    assert_eq!(cells[2].block.cell_rowspan(), 2);
    assert_eq!(cells[4].block.cell_col(), cells[3].block.cell_col());
    assert_ne!(cells[4].block.cell_col(), cells[2].block.cell_col());
}

#[test]
fn a_copy_of_a_cell_selection_is_a_table_of_its_own() {
    let (mut ed, id) = merged_table();
    let anchor = cell_pos(&ed, &id, 0, 1);
    let head = cell_pos(&ed, &id, 1, 2);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    let payload = ed.copy_selection().expect("a copy");
    let html = payload.html.expect("html");
    assert_eq!(
        html,
        "<table data-proseframe=\"\"><thead><tr><th><p>B</p></th><th><p>C</p></th></tr></thead>\
         <tbody><tr><td><p>x</p><p>y</p></td><td><p>z</p></td></tr></tbody></table>"
    );
}

#[test]
fn a_pasted_table_becomes_a_table_of_this_document() {
    let (mut ed, id) = merged_table();
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed.copy_selection().expect("a copy");

    let mut other = editor();
    other.execute(Command::Paste(payload)).unwrap();
    let tables = other.document().tables();
    assert_eq!(tables.len(), 1);
    assert_ne!(tables[0], id, "a paste mints a fresh id, like an atom");
    let map = other.document().table(&tables[0]).expect("a table");
    assert_eq!((map.height(), map.width()), (2, 3));
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert!(map.row_is_header(0));
    assert_eq!(map.cell_at(1, 0).unwrap().colspan(), 2);
    assert_eq!(
        to_html(&blocks_of(&other), other.document().schema()),
        format!(
            "{}<p></p>",
            to_html(&blocks_of(&ed), ed.document().schema())
        )
    );
}

#[test]
fn a_table_pasted_into_a_cell_is_written_over_the_grid() {
    let (mut ed, _) = merged_table();
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed.copy_selection().expect("a copy");

    let mut other = editor();
    let out = other
        .execute(Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        })
        .unwrap();
    let id = out.table().unwrap().table.clone();
    let pos = cell_pos(&other, &id, 0, 0);
    other
        .execute(Command::MoveTo { pos, extend: false })
        .unwrap();
    other.execute(Command::Paste(payload)).unwrap();
    assert_eq!(other.document().tables().len(), 1);
    let map = other.document().table(&id).expect("a table");
    assert_eq!((map.height(), map.width()), (2, 3));
    assert!(map.problems().is_empty(), "{:?}", map.problems());
    assert_eq!(map.cell_at(1, 0).unwrap().colspan(), 2);
    let text: String = (0..map.height())
        .flat_map(|r| (0..map.width()).map(move |c| (r, c)))
        .filter_map(|(r, c)| map.cell_at(r, c))
        .flat_map(|cell| cell.blocks.clone())
        .filter_map(|i| other.document().block_text(i))
        .collect();
    assert!(text.contains("A") && text.contains("xyz"), "{text}");
    assert!(other.cell_selection().is_some());
}

#[test]
fn tiled_cells_keep_to_the_selection_they_are_pasted_over() {
    let mut source = editor();
    let out = source
        .execute(Command::InsertTable {
            rows: 3,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let src = out.table().unwrap().table.clone();
    type_in(&mut source, &src, 0, 0, "X");
    for (row, text) in [(0, "a"), (1, "b"), (2, "c")] {
        type_in(&mut source, &src, row, 1, text);
    }
    let (anchor, head) = (cell_pos(&source, &src, 0, 0), cell_pos(&source, &src, 2, 0));
    source
        .execute(Command::SelectCells { anchor, head })
        .unwrap();
    source.execute(Command::MergeCells).unwrap();
    let (anchor, head) = (cell_pos(&source, &src, 0, 0), cell_pos(&source, &src, 2, 1));
    source
        .execute(Command::SelectCells { anchor, head })
        .unwrap();
    let payload = source.copy_selection().expect("a copy");

    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 9,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let id = out.table().unwrap().table.clone();
    type_in(&mut ed, &id, 8, 0, "keep");
    let (anchor, head) = (cell_pos(&ed, &id, 0, 0), cell_pos(&ed, &id, 6, 1));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::Paste(payload)).unwrap();
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    let map = ed.document().table(&id).expect("a table");
    assert_eq!((map.height(), map.width()), (9, 2));
    let below = map.cell_at(8, 0).unwrap();
    assert_eq!(below.rect.top, 8, "the cell below the selection is its own");
    assert_eq!(
        ed.document().block_text(below.blocks[0]).as_deref(),
        Some("keep")
    );
    assert_eq!(
        map.cell_at(6, 0).unwrap().rowspan(),
        1,
        "the tiled X is cut"
    );
}

#[test]
fn a_table_with_more_beside_it_is_not_pasted_as_cells() {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let id = out.table().unwrap().table.clone();
    let (anchor, head) = (cell_pos(&ed, &id, 0, 0), cell_pos(&ed, &id, 0, 0));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        html: Some(
            "<table><tr><td>a</td><td>b</td></tr><tr><td colspan=\"2\">c</td></tr></table>\
             <p>x</p><table><tr><td>d</td></tr></table>"
                .into(),
        ),
        fragment: None,
    }))
    .unwrap();
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    let map = ed.document().table(&id).expect("a table");
    assert_eq!((map.height(), map.width()), (2, 2), "the grid stays");
    let text: String = map
        .cell_at(0, 0)
        .unwrap()
        .blocks
        .iter()
        .filter_map(|&i| ed.document().block_text(i))
        .collect();
    assert_eq!(text, "abcxd", "all of it in the one cell");
}

#[test]
fn a_surface_without_tables_takes_the_words_and_not_the_grid() {
    let (mut ed, _) = merged_table();
    ed.execute(Command::SelectAll).unwrap();
    let own = ed.copy_selection().expect("a copy");
    let foreign = ClipboardPayload {
        text: String::new(),
        html: Some(
            "<table><tbody><tr><td><p>one</p></td><td><p>two</p></td></tr></tbody></table>".into(),
        ),
        fragment: None,
    };
    for (payload, words) in [(own, "ABCxyz"), (foreign, "onetwo")] {
        let mut flat = Editor::with_document(
            testing::fresh(),
            SurfaceConfig::rich_text_for(Platform::Mac).tables(false),
        );
        flat.execute(Command::Paste(payload)).unwrap();
        assert!(flat.document().tables().is_empty(), "{words}");
        assert!(
            flat.document().blocks().all(|b| !b.block.is_cell()),
            "{words}"
        );
        let text: String = (0..flat.document().block_count())
            .filter_map(|i| flat.document().block_text(i))
            .collect();
        assert_eq!(text, words);
    }
}

#[test]
fn a_copy_of_one_column_carries_that_columns_width_and_clips_the_spanning_cell() {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 3,
            cols: 3,
            header_row: false,
        })
        .unwrap();
    let id = out.table().expect("a table").table.clone();
    for row in [0, 2] {
        for col in 0..3 {
            type_in(&mut ed, &id, row, col, "x");
        }
    }
    type_in(&mut ed, &id, 1, 0, "wide");
    let cols = ed.document().table(&id).unwrap().cols().to_vec();
    for (col, width) in cols.iter().zip([100, 200, 300]) {
        ed.document_mut()
            .set_column_width(&id, col, Some(width))
            .unwrap();
    }
    let anchor = cell_pos(&ed, &id, 1, 0);
    let head = cell_pos(&ed, &id, 1, 2);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    ed.execute(Command::MergeCells).unwrap();

    let anchor = cell_pos(&ed, &id, 0, 1);
    let head = cell_pos(&ed, &id, 2, 1);
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    let html = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .and_then(|c| c.html.clone())
        .expect("html");
    assert_eq!(
        html.matches("data-colwidth").count(),
        1,
        "one column, one width: {html}"
    );
    assert!(html.contains("data-colwidth=\"200\""), "{html}");
    assert!(
        !html.contains("colspan"),
        "the spanning cell is clipped to one column: {html}"
    );
    assert_eq!(html.matches("<tr>").count(), 3);
}

#[test]
fn a_pasted_column_width_has_a_bound() {
    use proseframe::model::tables::MAX_COLUMN_WIDTH;
    let mut ed = editor();
    paste_html(
        &mut ed,
        "<table><tr><td colwidth=\"999999999999\">a</td><td data-colwidth=\"-5\">b</td></tr></table>",
    );
    let doc = ed.document();
    let id = doc.tables().into_iter().next().expect("a table");
    let map = doc.table(&id).unwrap();
    let widths: Vec<Option<i64>> = map.cols().iter().map(|c| map.column_width(c)).collect();
    assert_eq!(widths, [Some(MAX_COLUMN_WIDTH), None]);
}

#[test]
fn cells_pasted_into_a_table_bring_their_columns_widths() {
    let mut ed = editor();
    let out = ed
        .execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let src = out.table().expect("a table").table.clone();
    let cols = ed.document().table(&src).unwrap().cols().to_vec();
    for (col, width) in cols.iter().zip([200, 300]) {
        ed.document_mut()
            .set_column_width(&src, col, Some(width))
            .unwrap();
    }
    for (row, col, text) in [(0, 0, "a"), (0, 1, "b"), (1, 0, "c"), (1, 1, "d")] {
        type_in(&mut ed, &src, row, col, text);
    }
    let (anchor, head) = (cell_pos(&ed, &src, 0, 0), cell_pos(&ed, &src, 1, 1));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    let payload = ed.copy_selection().expect("a copy");

    let end = ed.document().len();
    let dst = ed.document_mut().insert_table(end, 2, 2).unwrap();
    let pos = cell_pos(&ed, &dst, 0, 0);
    ed.execute(Command::MoveTo { pos, extend: false }).unwrap();
    ed.execute(Command::Paste(payload)).unwrap();
    let map = ed.document().table(&dst).unwrap();
    let widths: Vec<Option<i64>> = map.cols().iter().map(|c| map.column_width(c)).collect();
    assert_eq!(widths, [Some(200), Some(300)]);
    let d = map.cell_at(1, 1).unwrap().blocks[0];
    assert_eq!(ed.document().block_text(d).as_deref(), Some("d"));
}

#[test]
fn a_rule_pasted_at_the_very_start_of_the_document_goes_before_the_first_block() {
    let mut ed = editor();
    ed.execute(Command::InsertText("abcd".into())).unwrap();
    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some("<hr>".into()),
    }))
    .unwrap();
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    let kinds: Vec<(String, String)> = ed
        .document()
        .blocks()
        .map(|b| {
            (
                b.block.type_name.clone(),
                ed.document()
                    .block_runs(b.index)
                    .unwrap_or_default()
                    .iter()
                    .map(|r| r.text.clone())
                    .collect::<String>(),
            )
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("horizontal-rule".to_owned(), String::new()),
            ("paragraph".to_owned(), "abcd".to_owned()),
        ]
    );
    assert_eq!(ed.selection().head(), 2);
}

fn within<T: Send + 'static>(
    limit: std::time::Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(limit)
        .unwrap_or_else(|_| panic!("did not finish within {limit:?}"))
}

fn paste_html(ed: &mut Editor, html: &str) {
    ed.execute(Command::Paste(ClipboardPayload {
        text: "fallback".into(),
        fragment: None,
        html: Some(html.to_owned()),
    }))
    .unwrap_or_else(|e| panic!("{html}: {e}"));
}

fn pastes_valid(html: &str, words: &[&str]) -> Editor {
    let mut ed = editor();
    paste_html(&mut ed, html);
    let text = ed.document().text();
    for word in words {
        assert!(text.contains(word), "{html}: {word:?} lost from {text:?}");
    }
    let problems = ed.document().validate();
    assert!(problems.is_empty(), "{html}: {problems:?}");
    ed
}

fn size(ed: &Editor) -> (usize, usize) {
    let doc = ed.document();
    let id = doc.tables().into_iter().next().expect("a table");
    let map = doc.table(&id).expect("a table");
    (map.height(), map.width())
}

#[test]
fn a_few_bytes_of_spans_make_no_more_grid_than_their_cells_need() {
    let html = format!(
        "<table>{}</table>",
        "<tr><td colspan=\"1000\" rowspan=\"1000\">a</td></tr>".repeat(50)
    );
    let got = within(std::time::Duration::from_secs(60), move || {
        size(&pastes_valid(&html, &["a"]))
    });
    assert_eq!(got, (50, 50));
}

#[test]
fn spans_and_long_rows_cost_what_their_cells_do() {
    let (cols, wide) = within(std::time::Duration::from_secs(60), || {
        let mut ed = editor();
        let html = format!(
            "<table><tr>{}</tr></table>",
            "<td colspan=1000>x</td>".repeat(5)
        );
        let ((), took) = cpu_timed(|| paste_html(&mut ed, &html));
        (size(&ed).1, took)
    });
    assert_eq!(cols, 5, "a column only a colspan reaches goes");
    let (cells, long) = within(std::time::Duration::from_secs(60), || {
        let html = format!("<table><tr>{}</tr></table>", "<td>x</td>".repeat(40_000));
        cpu_timed(|| {
            from_html(&html, &proseframe::model::Schema::builtin())
                .blocks
                .len()
        })
    });
    assert_eq!(cells, 40_000);
    assert!(
        wide < std::time::Duration::from_secs(2) && long < std::time::Duration::from_secs(4),
        "five colspans pasted in {wide:?}; 40,000 cells parsed in {long:?}"
    );
}

#[test]
fn one_huge_spanning_cell_pasted_into_a_cell_stays_one_cell() {
    let (got, text, problems) = within(std::time::Duration::from_secs(60), || {
        let mut ed = editor();
        ed.execute(Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        })
        .unwrap();
        paste_html(
            &mut ed,
            "<table><tr><td rowspan=\"1000\" colspan=\"1000\">x</td></tr></table>",
        );
        let problems: Vec<String> = ed
            .document()
            .validate()
            .iter()
            .map(|p| p.to_string())
            .collect();
        (size(&ed), ed.document().text(), problems)
    });
    assert_eq!(got, (1, 1));
    assert!(text.contains('x'));
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_spreadsheet_of_two_thousand_rows_pastes_whole() {
    let row: String = (0..26).map(|c| format!("<td>c{c}</td>")).collect();
    let html = format!("<table>{}</table>", format!("<tr>{row}</tr>").repeat(2000));
    let mut ed = Editor::with_document(
        proseframe::model::Document::in_memory(),
        SurfaceConfig::rich_text_for(Platform::Mac),
    );
    paste_html(&mut ed, &html);
    assert_eq!(size(&ed), (2000, 26));
    let id = ed.document().tables()[0].clone();
    assert!(ed.document().table(&id).unwrap().problems().is_empty());
}

#[test]
fn a_table_over_the_bound_arrives_as_its_words() {
    use proseframe::model::MAX_TABLE_CELLS;
    let rows = MAX_TABLE_CELLS / 1000 + 1;
    let html = format!(
        "<table><tr>{}<td>first</td></tr>{}<tr><td>last</td></tr></table>",
        "<td>x</td>".repeat(999),
        "<tr><td>y</td></tr>".repeat(rows - 2)
    );
    let mut ed = Editor::with_document(
        proseframe::model::Document::in_memory(),
        SurfaceConfig::rich_text_for(Platform::Mac),
    );
    paste_html(&mut ed, &html);
    assert!(ed.document().tables().is_empty());
    let text = ed.document().text();
    assert!(text.contains("first") && text.contains("last"));
    assert!(ed.document().validate().is_empty());
}

#[test]
fn a_ragged_table_and_an_overlong_rowspan_arrive_valid() {
    let ed = pastes_valid(
        "<table><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td></tr></table>",
        &["a", "d"],
    );
    assert_eq!(size(&ed), (2, 3));
    let ed = pastes_valid(
        "<table><tr><td rowspan=3>x</td><td>y</td></tr></table>",
        &["x", "y"],
    );
    assert_eq!(size(&ed), (1, 2));
    let ed = pastes_valid("<table><tr><td rowspan=\"2\">x</td></tr></table>", &["x"]);
    assert_eq!(size(&ed), (1, 1));
}

#[test]
fn what_a_table_holds_outside_its_cells_goes_before_it() {
    let ed = pastes_valid(
        "<table class=\"wikitable\"><caption>Planets</caption><tbody>\
         <tr><th>Name</th><th>Moons</th></tr><tr><td>Earth</td><td>1</td></tr></tbody></table>",
        &["Planets", "Earth"],
    );
    let first = ed.document().blocks().next().expect("a block");
    assert!(
        !first.block.is_cell(),
        "the caption stands before the table"
    );
    assert_eq!(
        ed.document().block_text(first.index).as_deref(),
        Some("Planets")
    );
    for (html, words) in [
        ("<table>x</table>", &["x"][..]),
        ("<table>a<ul><li>b</li></ul></table>", &["a", "b"]),
        ("<table>x<p>y</p></table>", &["x", "y"]),
        ("<table><tr><td>a</td></tr>stray</table>", &["a", "stray"]),
        (
            "<table><tbody><tr><td><hr></td><td><p>c</p></td></tr></tbody></table>",
            &["c"],
        ),
        (
            "<table><tr><td><img src=\"flag.png\" width=\"23\" height=\"15\"> France</td>\
             <td>67M</td></tr></table>",
            &["France", "67M"],
        ),
        (
            "<table><tr><td><p class=MsoListParagraph style='mso-list:l0 level1 lfo1'>\
             <![if !supportLists]>·<![endif]>item</p></td></tr></table>",
            &["item"],
        ),
    ] {
        pastes_valid(html, words);
    }
}

#[test]
fn a_table_pasted_over_a_rectangle_is_flattened_into_every_cell() {
    let mut ed = editor();
    ed.execute(Command::InsertText("before".into())).unwrap();
    let out = ed
        .execute(Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        })
        .unwrap();
    let id = out.table().expect("a table").table.clone();
    let end = ed.document().len();
    ed.document_mut()
        .split_block(end, proseframe::model::BlockType::Paragraph)
        .unwrap();
    type_in(&mut ed, &id, 0, 0, "words and more");
    let (anchor, head) = (cell_pos(&ed, &id, 0, 0), cell_pos(&ed, &id, 1, 1));
    ed.execute(Command::SelectCells { anchor, head }).unwrap();
    paste_html(
        &mut ed,
        "<table><caption>t</caption><tr><th>h</th><th>i</th></tr></table>",
    );
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
    assert_eq!(ed.document().tables(), vec![id.clone()]);
    let map = ed.document().table(&id).unwrap();
    for cell in map.grid_cells() {
        let texts: Vec<String> = cell
            .blocks
            .iter()
            .map(|&i| ed.document().block_text(i).unwrap_or_default())
            .collect();
        assert_eq!(texts, ["t", "h", "i"]);
    }
}

#[test]
fn a_nested_list_without_its_item_in_a_cell_arrives_valid() {
    let mut ed = editor();
    ed.execute(Command::InsertText("hello world".into()))
        .unwrap();
    ed.execute(Command::MoveTo {
        pos: 4,
        extend: false,
    })
    .unwrap();
    paste_html(
        &mut ed,
        "<table><tr><td><ul><ul><li>indented</li></ul></ul></td></tr></table>",
    );
    assert!(ed.document().text().contains("indented"));
    assert!(
        ed.document().validate().is_empty(),
        "{:?}",
        ed.document().validate()
    );
}

#[test]
fn a_div_around_a_cells_content_keeps_its_span_and_role() {
    let blocks = from_html(
        "<table><tr><th colspan=\"2\"><div><p>Head</p></div></th></tr>\
         <tr><td>a</td><td>b</td></tr></table>",
        &proseframe::model::Schema::builtin(),
    )
    .blocks;
    let head = blocks
        .iter()
        .find(|b| b.text() == "Head")
        .expect("the head");
    assert_eq!(
        (head.block.cell_colspan(), head.block.cell_header()),
        (2, true)
    );
}

#[test]
fn a_text_copy_carries_the_spans_the_grid_shows() {
    let mut doc = testing::fresh();
    doc.insert(1, "before").unwrap();
    let id = doc.insert_table(doc.len(), 1, 1).unwrap();
    let cell = doc.table(&id).unwrap().cell_at(0, 0).unwrap().clone();
    let at = doc.block(cell.blocks[0]).unwrap().text_range().end;
    doc.insert(at, "x").unwrap();
    let block = doc
        .block(cell.blocks[0])
        .unwrap()
        .block
        .with_attr(proseframe::model::COLSPAN_ATTR, 50_i64);
    doc.set_block_type(cell.blocks[0], block).unwrap();
    doc.split_block(doc.len(), proseframe::model::BlockType::Paragraph)
        .unwrap();
    let end = doc.len();
    doc.insert(end, "after").unwrap();
    assert_eq!(
        doc.table(&id).unwrap().width(),
        1,
        "the grid clamps the span"
    );
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    let len = ed.document().len();
    ed.execute(Command::MoveTo {
        pos: 3,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: len,
        extend: true,
    })
    .unwrap();
    let payload = ed.copy_selection().expect("a copy");
    assert!(!payload.html.as_deref().unwrap_or("").contains("colspan"));
    ed.execute(Command::MoveTo {
        pos: len,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(payload)).unwrap();
    let widths: Vec<usize> = ed
        .document()
        .tables()
        .iter()
        .filter(|t| **t != id)
        .map(|t| ed.document().table(t).unwrap().width())
        .collect();
    assert_eq!(widths, vec![1]);
}

#[test]
fn a_fragment_with_huge_spans_is_placed_without_building_them() {
    use proseframe::model::{Block, Fragment, FragmentBlock, builtin};
    let cell = |row: &str, col: &str, text: &str| {
        let block = Block::new(builtin::PARAGRAPH)
            .within(builtin::TABLE)
            .with_attr(proseframe::model::TABLE_ATTR, "t")
            .with_attr(proseframe::model::ROW_ATTR, row)
            .with_attr(proseframe::model::COL_ATTR, col)
            .with_attr(proseframe::model::ROWSPAN_ATTR, 1_000_000_000_i64)
            .with_attr(proseframe::model::COLSPAN_ATTR, 1_000_000_000_i64);
        FragmentBlock {
            block,
            runs: vec![FragmentRun::new(text, Default::default())],
        }
    };
    let payload = ClipboardPayload {
        text: "x".into(),
        html: None,
        fragment: Some(Fragment {
            source: testing::fresh().id(),
            blocks: vec![cell("r", "c", "x")],
            annotations: Vec::new(),
            containers: Vec::new(),
            closed: false,
        }),
    };
    let problems = within(std::time::Duration::from_secs(60), move || {
        let mut ed = editor();
        ed.execute(Command::Paste(payload.clone())).unwrap();
        ed.execute(Command::InsertTable {
            rows: 1,
            cols: 1,
            header_row: false,
        })
        .unwrap();
        ed.execute(Command::Paste(payload)).unwrap();
        let problems: Vec<String> = ed
            .document()
            .validate()
            .iter()
            .map(|p| p.to_string())
            .collect();
        problems
    });
    assert!(problems.is_empty(), "{problems:?}");
}
