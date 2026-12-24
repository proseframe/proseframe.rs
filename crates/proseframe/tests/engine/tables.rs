//! The table commands: what the engine adds to prosemirror-tables'
//! behavior (MIT, Copyright (C) 2015-2016 by Marijn Haverbeke and others),
//! whose own tests are ported in `reference_prosemirror_tables_*.rs`. A
//! test here that names an original asserts more than its port does: the
//! rejection's reason, what the command reports, the selection after it.
use crate::engine::common::editors::{editor, html_payload};
use crate::engine::common::tables::{cell_pos, grid, with_table};
use crate::harness::{each_ends_as, editor_at, named, press, shown};
use proseframe::engine::{
    Applied, Command, Editor, Outcome, Platform, Rejection, Selection, SurfaceConfig,
};
use proseframe::model::{AttrValue, MAX_TABLE_CELLS, TableId, testing};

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
        other => panic!("not applied: {other:?}"),
    }
}

fn table_id(ed: &Editor) -> TableId {
    ed.document().tables()[0].clone()
}

const TWO_BY_TWO: &str = r#"doc(table(tr(td(p("<a>")), cEmpty), tr(cEmpty, cEmpty)))"#;

#[test]
fn insert_table_cuts_the_paragraph_at_the_caret_replaces_a_selection_and_stays_in_its_item() {
    each_ends_as(&[
        (
            r#"doc(p("hello<a> world"))"#,
            "cmd:table",
            r#"doc(p("hello"), table(tr(td(p("<a>")), cEmpty)), p(" world"))"#,
        ),
        (
            r#"doc(p("hel<a>lo wo<b>rld"))"#,
            "cmd:table",
            r#"doc(p("hel"), table(tr(td(p("<a>")), cEmpty)), p("rld"))"#,
        ),
        (
            r#"doc(ul(li(p("one<a>"), p("one b"))))"#,
            "cmd:table",
            r#"doc(ul(li(p("one"), table(tr(td(p("<a>")), cEmpty)), p("one b"))))"#,
        ),
        (
            r#"doc(ul(li(p("one<a>"))))"#,
            "cmd:table cmd:add-col-after cmd:add-row-after",
            r#"doc(ul(li(p("one"), table(tr(td(p("<a>")), cEmpty, cEmpty), tr(cEmpty, cEmpty, cEmpty)))))"#,
        ),
        (
            r#"doc(table(tr(td(p("<a>")), td(p("abcd"))), tr(cEmpty, cEmpty)))"#,
            "cmd:table",
            r#"doc(table(tr(td(p("<a>")), td(p("abcd"))), tr(cEmpty, cEmpty)))"#,
        ),
        (
            r#"doc(table(tr(td(p("<anchor>")), cEmpty), tr(cEmpty, td(p("<head>")))))"#,
            "cmd:table",
            r#"doc(table(tr(td(p("<anchor>")), cEmpty), tr(cEmpty, td(p("<head>")))))"#,
        ),
    ]);

    let mut ed = editor_at(r#"doc(ul(li(p("p"), ul(li(p("child"))))))"#);
    press(&mut ed, "cmd:table");
    assert_eq!(ed.document().validate(), vec![]);
    assert!(ed.document().text().contains("child"));

    let (ed, id) = with_table(2, 3);
    assert_eq!(grid(&ed, &id), [". . .", ". . ."]);
    assert_eq!(ed.table_at_caret(), Some(id.clone()));
    assert_eq!(ed.selection().head(), cell_pos(&ed, &id, 0, 0));
}

#[test]
fn insert_table_is_refused_over_the_bound_inside_a_table_and_on_a_surface_without_tables() {
    let mut ed = editor();
    let insert = |rows, cols| Command::InsertTable {
        rows,
        cols,
        header_row: true,
    };
    assert!(ed.can(&insert(2, MAX_TABLE_CELLS / 2)));
    for (rows, cols) in [
        (usize::MAX, 1),
        (2, usize::MAX),
        (MAX_TABLE_CELLS + 1, 1),
        (2, MAX_TABLE_CELLS / 2 + 1),
    ] {
        assert!(!ed.can(&insert(rows, cols)), "{rows} x {cols}");
        let out = ed.execute(insert(rows, cols)).unwrap();
        assert!(matches!(out.rejection(), Some(Rejection::TableEdit(_))));
    }
    assert!(ed.document().tables().is_empty());

    let mut ed = editor_at(r#"doc(table(tr(cEmpty, td(p("ab<a>cd"))), tr(cEmpty, cEmpty)))"#);
    assert!(!ed.can(&insert(1, 1)));
    let out = ed.execute(insert(1, 1)).unwrap();
    assert!(matches!(out.rejection(), Some(Rejection::TableEdit(_))));

    let mut ed = Editor::with_document(
        testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac).tables(false),
    );
    assert_eq!(
        ed.execute(insert(2, 2)).unwrap().rejection(),
        Some(&Rejection::TablesDisabled)
    );
}

#[test]
fn a_table_command_is_refused_outside_a_table_or_where_it_has_nothing_to_do() {
    let mut ed = editor_at(r#"doc(p("foo<a>"))"#);
    for name in [
        "add-col-after",
        "add-row-after",
        "delete-row",
        "delete-col",
        "delete-table",
        "split-cell",
        "next-cell",
        "header-row",
    ] {
        assert_eq!(
            ed.execute(named(name)).unwrap().rejection(),
            Some(&Rejection::NotInTable),
            "{name}"
        );
    }
    for (start, name, why) in [
        (r#"doc(p("foo<a>"))"#, "merge", Rejection::NoCellSelection),
        (TWO_BY_TWO, "merge", Rejection::NoCellSelection),
        (
            r#"doc(table(tr(td(p("<anchor>")), cEmpty), tr(cEmpty, cEmpty)))"#,
            "merge",
            Rejection::NoCellSelection,
        ),
        (TWO_BY_TWO, "lift", Rejection::NothingToLift),
    ] {
        let mut ed = editor_at(start);
        assert_eq!(ed.execute(named(name)).unwrap().rejection(), Some(&why));
    }
    let mut ed =
        editor_at(r#"doc(table(tr(td(p("<anchor>")), cEmpty), tr(cEmpty, td(p("<head>")))))"#);
    let out = ed.execute(named("delete-col")).unwrap();
    assert!(matches!(out.rejection(), Some(Rejection::TableEdit(_))));
    assert_eq!(ed.document().table(&table_id(&ed)).unwrap().width(), 2);
}

#[test]
fn keys_and_commands_in_a_cell_stay_in_that_cell() {
    let ab = r#"doc(table(tr(cEmpty, cEmpty), tr(td(p("ab<a>")), cEmpty)))"#;
    each_ends_as(&[
        (
            ab,
            "cmd:add-col-before type:c",
            r#"doc(table(tr(cEmpty, cEmpty, cEmpty), tr(cEmpty, td(p("abc<a>")), cEmpty)))"#,
        ),
        (
            ab,
            "cmd:add-col-after type:c",
            r#"doc(table(tr(cEmpty, cEmpty, cEmpty), tr(td(p("abc<a>")), cEmpty, cEmpty)))"#,
        ),
        (
            ab,
            "cmd:add-row-before type:c",
            r#"doc(table(tr(cEmpty, cEmpty), tr(cEmpty, cEmpty), tr(td(p("abc<a>")), cEmpty)))"#,
        ),
        (
            ab,
            "cmd:add-row-after type:c",
            r#"doc(table(tr(cEmpty, cEmpty), tr(td(p("abc<a>")), cEmpty), tr(cEmpty, cEmpty)))"#,
        ),
        (
            r#"doc(table(tr(td(p("left")), td(p("<a>right")))))"#,
            "backspace",
            r#"doc(table(tr(td(p("left")), td(p("<a>right")))))"#,
        ),
        (
            r#"doc(table(tr(td(p("left<a>")), td(p("right")))))"#,
            "delete",
            r#"doc(table(tr(td(p("left<a>")), td(p("right")))))"#,
        ),
        (
            r#"doc(p("above"), table(tr(td(p("<a>")))))"#,
            "backspace",
            r#"doc(p("above"), table(tr(td(p("<a>")))))"#,
        ),
        (
            r#"doc(table(tr(td({colspan: 2}, p("one<a>")))))"#,
            "enter type:two",
            r#"doc(table(tr(td({colspan: 2}, p("one"), p("two<a>")))))"#,
        ),
        (
            r#"doc(table(tr(td(p("<a>")), cEmpty)))"#,
            "# # space type:Head",
            r#"doc(table(tr(td(h2("Head<a>")), cEmpty)))"#,
        ),
        (
            r#"doc(table(tr(cEmpty, td(p("<a>")))))"#,
            "cmd:bullets",
            r#"doc(table(tr(cEmpty, td(ul(li(p("<a>")))))))"#,
        ),
        (
            r#"doc(table(tr(td({rowspan: 2}, p("a"), p("<a>c")), td(p("b"))), tr(td(p("d")))))"#,
            "backspace",
            r#"doc(table(tr(td({rowspan: 2}, p("a<a>c")), td(p("b"))), tr(td(p("d")))))"#,
        ),
        (
            r#"doc(table(tr(td({rowspan: 2}, p("a<a>"), p("c")), td(p("b"))), tr(td(p("d")))))"#,
            "right",
            r#"doc(table(tr(td({rowspan: 2}, p("a"), p("<a>c")), td(p("b"))), tr(td(p("d")))))"#,
        ),
        (
            TWO_BY_TWO,
            "tab",
            r#"doc(table(tr(cEmpty, td(p("<a>"))), tr(cEmpty, cEmpty)))"#,
        ),
        (
            TWO_BY_TWO,
            "tab tab",
            r#"doc(table(tr(cEmpty, cEmpty), tr(td(p("<a>")), cEmpty)))"#,
        ),
        (
            TWO_BY_TWO,
            "tab tab shift-tab",
            r#"doc(table(tr(cEmpty, td(p("<a>"))), tr(cEmpty, cEmpty)))"#,
        ),
        (
            r#"doc(ul(li(p("one")), li(p("two<a>"))))"#,
            "tab",
            r#"doc(ul(li(p("one"), ul(li(p("two<a>"))))))"#,
        ),
    ]);
    let mut ed = editor_at(r#"doc(table(tr(cEmpty, cEmpty), tr(cEmpty, td(p("<a>")))))"#);
    assert!(
        press(&mut ed, "tab").len() == 1,
        "tab from the last cell is refused"
    );
    let mut ed = editor_at(r#"doc(table(tr(td({colspan: 2}, p("one<a>")))))"#);
    press(&mut ed, "enter");
    let map = ed.document().table(&table_id(&ed)).unwrap();
    let second = ed
        .document()
        .block(map.cell_at(0, 0).unwrap().blocks[1])
        .unwrap();
    assert_eq!(second.block.attr(proseframe::model::COLSPAN_ATTR), None);
}

#[test]
fn merge_keeps_the_text_of_every_cell_and_the_role_of_the_top_left_one() {
    each_ends_as(&[
        (
            r#"doc(table(tr(td(p("<anchor>one")), cEmpty, cEmpty), tr(cEmpty, td(p("two<head>")), cEmpty)))"#,
            "cmd:merge",
            r#"doc(table(tr(td({colspan: 2, rowspan: 2}, p("one<anchor>"), p("two")), cEmpty), tr(cEmpty)))"#,
        ),
        (
            r#"doc(table(tr(td(p("<anchor>")), td(p("x<head>")))))"#,
            "cmd:merge",
            r#"doc(table(tr(td({colspan: 2}, p("x<anchor>")))))"#,
        ),
        (
            r#"doc(table(tr(th(p("<anchor>"))), tr(td(p("body<head>")))))"#,
            "cmd:merge",
            r#"doc(table(tr(th({rowspan: 2}, p("body<anchor>"))), tr()))"#,
        ),
        (
            r#"doc(table(tr(td(p("<anchor>"))), tr(th(p("head<head>")))))"#,
            "cmd:merge",
            r#"doc(table(tr(td({rowspan: 2}, p("head<anchor>"))), tr()))"#,
        ),
    ]);
    let (mut ed, id) = with_table(2, 3);
    type_text(&mut ed, "one");
    select(&mut ed, &id, 0, 0, 1, 1);
    let out = ed.execute(Command::MergeCells).unwrap();
    let change = out.table().expect("a table");
    assert_eq!((&change.table, change.cells.len()), (&id, 4));
    assert!(matches!(ed.selection(), Selection::Cells(_)));
}

#[test]
fn header_roles_and_cell_attributes_change_only_where_they_fit() {
    each_ends_as(&[
        (
            TWO_BY_TWO,
            "cmd:header-row",
            r#"doc(table(tr(th(p("<a>")), hEmpty), tr(cEmpty, cEmpty)))"#,
        ),
        (TWO_BY_TWO, "cmd:header-row cmd:header-row", TWO_BY_TWO),
        (
            TWO_BY_TWO,
            "cmd:header-cell cmd:header-row",
            r#"doc(table(tr(th(p("<a>")), hEmpty), tr(cEmpty, cEmpty)))"#,
        ),
    ]);
    let (mut ed, id) = with_table(1, 2);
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
            "{key}"
        );
    }
    assert_eq!(ed.document().validate(), vec![]);
    assert_eq!(grid(&ed, &id), ["kept ."]);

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
    assert_eq!(out.table().unwrap().cells.len(), 3);
    assert_eq!(grid(&ed, &id), ["x #x #x", "x/x - #x", "x x x"]);
}

#[test]
fn a_table_in_a_list_item_keeps_its_cells_in_the_item_and_its_copies_leave_it() {
    let mut ed = editor_at(r#"doc(ul(li(p("one<a>"))))"#);
    press(&mut ed, "cmd:table");
    let id = table_id(&ed);
    let in_the_item = |ed: &Editor, step: &str| {
        assert_eq!(ed.document().validate(), vec![], "{step}");
        for b in ed.document().blocks().filter(|b| b.block.is_cell()) {
            assert_eq!(
                b.block.parents,
                [
                    proseframe::model::builtin::BULLET_ITEM,
                    proseframe::model::builtin::TABLE
                ],
                "{step}"
            );
        }
    };
    caret(&mut ed, &id, 0, 1);
    press(&mut ed, "cmd:add-col-after cmd:add-row-after");
    in_the_item(&ed, "a column and a row");
    select(&mut ed, &id, 0, 0, 1, 1);
    press(&mut ed, "cmd:merge cmd:split-cell");
    in_the_item(&ed, "a split");
    caret(&mut ed, &id, 0, 0);
    for span in [2, 1] {
        ed.execute(Command::SetCellAttr {
            key: "colspan".into(),
            value: AttrValue::Int(span),
        })
        .unwrap();
    }
    in_the_item(&ed, "a smaller span");
    caret(&mut ed, &id, 0, 2);
    ed.execute(Command::Paste(html_payload(
        "<table><tr><td>p</td><td>q</td></tr></table>",
    )))
    .unwrap();
    assert_eq!(ed.document().table(&id).unwrap().width(), 4);
    in_the_item(&ed, "a cell paste");

    let mut ed = editor_at(r#"doc(ul(li(p("before"), table(tr(td(p("<anchor>")), cEmpty)))))"#);
    let copied = applied(&ed.execute(Command::Copy).unwrap())
        .clipboard
        .clone()
        .unwrap();
    for block in &copied.fragment.as_ref().unwrap().blocks {
        assert_eq!(block.block.parents, [proseframe::model::builtin::TABLE]);
    }
    assert!(!copied.html.as_deref().unwrap_or_default().contains("<li"));
    ed.execute(Command::MoveTo {
        pos: 1,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(copied)).unwrap();
    assert_eq!(ed.document().validate(), vec![]);
    assert_eq!(ed.document().tables().len(), 2);

    let mut ed = editor_at(r#"doc(p("xy"), ul(li(p("one"), table(tr(td(p("ab")), cEmpty)))))"#);
    let id = table_id(&ed);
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
        .unwrap();
    ed.execute(Command::MoveTo {
        pos: 2,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::Paste(copied)).unwrap();
    assert_eq!(ed.document().validate(), vec![]);
    assert!(
        shown(&ed).starts_with(r#"doc(p("xne"), table(tr(td(p("a")))), p("<a>y")"#),
        "{}",
        shown(&ed)
    );
}

#[test]
fn a_cell_selection_is_its_own_kind_put_around_its_head_cell_and_snapped_to_the_span_hull() {
    let (mut ed, id) = with_table(3, 3);
    fill(&mut ed, &id);
    assert!(matches!(ed.selection(), Selection::Text { .. }));
    for (anchor, head) in [((0, 0), (1, 2)), ((1, 2), (0, 0)), ((0, 2), (2, 0))] {
        select(&mut ed, &id, anchor.0, anchor.1, head.0, head.1);
        let Selection::Cells(cells) = ed.selection() else {
            panic!("expected a cell selection");
        };
        assert_eq!(cells.table, id);
        assert!(!cells.is_single());
        let doc = ed.document();
        let index = doc
            .table(&id)
            .unwrap()
            .cell_at(head.0, head.1)
            .unwrap()
            .blocks[0];
        let expected = doc.block(index).unwrap().text_range();
        assert_eq!(
            (ed.selection().from(), ed.selection().to()),
            (expected.start, expected.end),
            "the head cell is {head:?}"
        );
    }
    caret(&mut ed, &id, 0, 0);
    assert!(matches!(ed.selection(), Selection::Text { .. }));
    assert!(ed.cell_selection().is_none());

    for (selected, command, want) in [
        ((1, 0, 1, 2), Command::AddColumnAfter, (1, 2, 0, 4)),
        ((0, 1, 1, 1), Command::AddRowAfter, (0, 2, 1, 2)),
    ] {
        let (mut ed, id) = with_table(3, 3);
        fill(&mut ed, &id);
        select(&mut ed, &id, selected.0, selected.1, selected.2, selected.3);
        ed.execute(command).unwrap();
        let map = ed.document().table(&id).unwrap();
        let r = ed.cell_selection().unwrap().rect(&map).unwrap();
        assert_eq!((r.top, r.bottom, r.left, r.right), want);
    }
    let (mut ed, id2) = with_table(3, 3);
    select(&mut ed, &id2, 1, 1, 2, 2);
    ed.execute(Command::MergeCells).unwrap();
    select(&mut ed, &id2, 0, 0, 1, 1);
    let map = ed.document().table(&id2).unwrap();
    let r = ed.cell_selection().unwrap().rect(&map).unwrap();
    assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 3, 3));
}

#[test]
fn a_command_that_does_not_know_about_a_rectangle_collapses_it_first_and_one_that_does_keeps_it() {
    let start = r#"doc(table(tr(td(p("a<anchor>")), cEmpty), tr(cEmpty, td(p("d<head>")))))"#;
    let mut ed = editor_at(start);
    let out = ed.execute(Command::SplitBlock).unwrap();
    assert!(applied(&out).cells_collapsed);
    assert_eq!(
        shown(&ed),
        r#"doc(table(tr(td(p(), p("<a>a")), cEmpty), tr(cEmpty, td(p("d")))))"#
    );
    let mut ed = editor_at(start);
    for command in [
        Command::Copy,
        Command::ToggleFormat(proseframe::model::Mark::flag("bold")),
    ] {
        let out = ed.execute(command).unwrap();
        assert!(!applied(&out).cells_collapsed);
        assert!(matches!(ed.selection(), Selection::Cells(_)));
    }
    assert_eq!(
        ed.document().text(),
        editor_at(start).document().text(),
        "and nothing moved"
    );

    let (mut ed, id) = with_table(2, 2);
    let out = ed.execute(Command::AddRowAfter).unwrap();
    let change = applied(&out).table.as_deref().expect("a table change");
    assert_eq!((&change.table, change.cells.len()), (&id, 2));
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
