use crate::engine::common::cpu_time::cpu_timed;
use crate::engine::common::editors::{editor, html_payload, paste_html};
use crate::engine::common::tables::{cell_pos, type_in};
use crate::harness::{editor_at, render, shown};
use proseframe::engine::{
    ClipboardPayload, Command, Editor, Platform, SurfaceConfig, from_html, to_html,
};
use proseframe::model::testing;
use proseframe::model::{FragmentBlock, FragmentRun};

const MERGED: &str = r#"doc(table(tr(th(p("A")), th(p("B")), th(p("C"))), tr(td({colspan: 2}, p("x"), p("y")), td(p("z")))))"#;

const MERGED_HTML: &str = "<table><thead><tr><th><p>A</p></th><th><p>B</p></th>\
     <th><p>C</p></th></tr></thead><tbody><tr>\
     <td colspan=\"2\"><p>x</p><p>y</p></td><td><p>z</p></td>\
     </tr></tbody></table>";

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

fn html_of(start: &str) -> String {
    let ed = editor_at(start);
    to_html(&blocks_of(&ed), ed.document().schema())
}

fn pasted(start: &str, payload: ClipboardPayload) -> Editor {
    let mut ed = editor_at(start);
    ed.execute(Command::Paste(payload)).unwrap();
    assert_eq!(ed.document().validate(), vec![], "{}", shown(&ed));
    ed
}

fn copy_all(start: &str) -> ClipboardPayload {
    let mut ed = editor_at(start);
    ed.execute(Command::SelectAll).unwrap();
    ed.copy_selection().expect("a copy")
}

#[test]
fn a_table_is_written_as_a_table_with_a_thead_only_for_a_leading_all_header_row() {
    for (start, html) in [
        (MERGED, MERGED_HTML),
        (
            r#"doc(table(tr(cEmpty, cEmpty), tr(hEmpty, hEmpty), tr(cEmpty, cEmpty)))"#,
            "<table><tbody><tr><td><p></p></td><td><p></p></td></tr>\
             <tr><th><p></p></th><th><p></p></th></tr>\
             <tr><td><p></p></td><td><p></p></td></tr></tbody></table>",
        ),
        (
            r#"doc(table(tr(hEmpty, hEmpty), tr(hEmpty, hEmpty), tr(cEmpty, cEmpty)))"#,
            "<table><thead><tr><th><p></p></th><th><p></p></th></tr>\
             <tr><th><p></p></th><th><p></p></th></tr></thead>\
             <tbody><tr><td><p></p></td><td><p></p></td></tr></tbody></table>",
        ),
    ] {
        assert_eq!(html_of(start), html, "{start}");
        let back = from_html(html, &proseframe::model::Schema::builtin()).blocks;
        assert_eq!(
            to_html(&back, &proseframe::model::Schema::builtin()),
            html,
            "written, read and written"
        );
    }
}

#[test]
fn a_table_read_or_pasted_keeps_its_grid_its_spans_and_its_header() {
    for (start, payload, want) in [
        (
            r#"doc(p("<a>"))"#,
            html_payload(MERGED_HTML),
            r#"doc(table(tr(th(p("A")), th(p("B")), th(p("C"))), tr(td({colspan: 2}, p("x"), p("y")), td(p("z<a>")))), p())"#,
        ),
        (
            r#"doc(p("<a>"))"#,
            copy_all(MERGED),
            r#"doc(table(tr(th(p("A")), th(p("B")), th(p("C"))), tr(td({colspan: 2}, p("x"), p("y")), td(p("z<a>")))), p())"#,
        ),
        (
            r#"doc(p("<a>"))"#,
            html_payload(
                "<table><tr><th>Name</th><th>Role</th></tr>\
                 <tr><td rowspan=2>Kim</td><td>lead</td></tr>\
                 <tr><td>writer</td></tr></table>",
            ),
            r#"doc(table(tr(th(p("Name")), th(p("Role"))), tr(td({rowspan: 2}, p("Kim")), td(p("lead"))), tr(td(p("writer<a>")))), p())"#,
        ),
        (
            r#"doc(table(tr(td(p("<a>")))))"#,
            copy_all(MERGED),
            r#"doc(table(tr(th(p("A<anchor>")), th(p("B")), th(p("C"))), tr(td({colspan: 2}, p("x"), p("y")), td(p("z<head>")))))"#,
        ),
        (
            r#"doc(table(tr(td(p("<anchor>")), cEmpty), tr(cEmpty, cEmpty)))"#,
            html_payload(
                "<table><tr><td>a</td><td>b</td></tr><tr><td colspan=\"2\">c</td></tr></table>\
                 <p>x</p><table><tr><td>d</td></tr></table>",
            ),
            r#"doc(table(tr(td(p("a<anchor>"), p("b"), p("c"), p("x"), p("d")), cEmpty), tr(cEmpty, cEmpty)))"#,
        ),
        (
            r#"doc(p("before"), table(tr(td(p("<anchor>words and more")), cEmpty), tr(cEmpty, td(p("<head>")))), p())"#,
            html_payload("<table><caption>t</caption><tr><th>h</th><th>i</th></tr></table>"),
            r#"doc(p("before"), table(tr(td(p("t<anchor>"), p("h"), p("i")), td(p("t"), p("h"), p("i"))), tr(td(p("t"), p("h"), p("i")), td(p("t<head>"), p("h"), p("i")))), p())"#,
        ),
        (
            r#"doc(p("<a>abcd"))"#,
            html_payload("<hr>"),
            r#"doc(hr, p("<a>abcd"))"#,
        ),
    ] {
        let ed = pasted(start, payload.clone());
        assert_eq!(shown(&ed), want, "pasted into {start}");
    }
    let source = editor_at(MERGED);
    let ed = pasted(r#"doc(p("<a>"))"#, copy_all(MERGED));
    assert_ne!(
        ed.document().tables(),
        source.document().tables(),
        "a paste mints a fresh id"
    );
}

#[test]
fn a_column_width_travels_as_data_colwidth() {
    let mut ed = editor_at(MERGED);
    let id = ed.document().tables()[0].clone();
    let cols = ed.document().table(&id).unwrap().cols().to_vec();
    ed.document_mut()
        .set_column_width(&id, &cols[2], Some(140))
        .unwrap();
    ed.execute(Command::SelectAll).unwrap();
    let html = ed.copy_selection().unwrap().html.unwrap();
    assert!(html.contains("data-colwidth=\"140\""), "{html}");
    let back = from_html(&html, ed.document().schema()).blocks;
    let widths: Vec<i64> = back
        .iter()
        .filter_map(|b| b.block.int_attr(proseframe::model::tables::WIDTH_ATTR))
        .collect();
    assert_eq!(widths, [140]);
}

#[test]
fn a_copy_of_a_cell_selection_is_a_table_of_its_own() {
    let ed = editor_at(
        r#"doc(table(tr(th(p("A")), th(p("B<anchor>")), th(p("C"))), tr(td({colspan: 2}, p("x"), p("y")), td(p("z<head>")))))"#,
    );
    assert_eq!(
        ed.copy_selection().unwrap().html.unwrap(),
        "<table data-proseframe=\"\"><thead><tr><th><p>B</p></th><th><p>C</p></th></tr></thead>\
         <tbody><tr><td><p>x</p><p>y</p></td><td><p>z</p></td></tr></tbody></table>"
    );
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
fn a_surface_without_tables_takes_the_words_and_not_the_grid() {
    let own = copy_all(MERGED);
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
fn ragged_and_foreign_tables_arrive_valid_with_their_words() {
    for (html, words, grid) in [
        (
            "<table><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td></tr></table>",
            &["a", "d"][..],
            Some((2, 3)),
        ),
        (
            "<table><tr><td rowspan=3>x</td><td>y</td></tr></table>",
            &["x", "y"],
            Some((1, 2)),
        ),
        (
            "<table><tr><td rowspan=\"2\">x</td></tr></table>",
            &["x"],
            Some((1, 1)),
        ),
        ("<table>x</table>", &["x"], None),
        ("<table>a<ul><li>b</li></ul></table>", &["a", "b"], None),
        ("<table>x<p>y</p></table>", &["x", "y"], None),
        (
            "<table><tr><td>a</td></tr>stray</table>",
            &["a", "stray"],
            None,
        ),
        (
            "<table><tbody><tr><td><hr></td><td><p>c</p></td></tr></tbody></table>",
            &["c"],
            None,
        ),
        (
            "<table><tr><td><img src=\"flag.png\" width=\"23\" height=\"15\"> France</td>\
             <td>67M</td></tr></table>",
            &["France", "67M"],
            None,
        ),
        (
            "<table><tr><td><p class=MsoListParagraph style='mso-list:l0 level1 lfo1'>\
             <![if !supportLists]>·<![endif]>item</p></td></tr></table>",
            &["item"],
            None,
        ),
        (
            "<table><tr><td><ul><ul><li>indented</li></ul></ul></td></tr></table>",
            &["indented"],
            None,
        ),
    ] {
        let ed = pastes_valid(html, words);
        if let Some(grid) = grid {
            assert_eq!(size(&ed), grid, "{html}");
        }
    }
    let ed = pastes_valid(
        "<table class=\"wikitable\"><caption>Planets</caption><tbody>\
         <tr><th>Name</th><th>Moons</th></tr><tr><td>Earth</td><td>1</td></tr></tbody></table>",
        &["Planets", "Earth"],
    );
    assert!(
        render(ed.document(), None).starts_with(r#"doc(p("Planets"), table("#),
        "the caption stands before the table"
    );
    let blocks = from_html(
        "<table><tr><th colspan=\"2\"><div><p>Head</p></div></th></tr>\
         <tr><td>a</td><td>b</td></tr></table>",
        &proseframe::model::Schema::builtin(),
    )
    .blocks;
    let head = blocks.iter().find(|b| b.text() == "Head").unwrap();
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
