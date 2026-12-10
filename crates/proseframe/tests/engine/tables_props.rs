use crate::engine::proptest_config as props;

use props::edits::Edit;
use props::ops::{self, At, Done, Op, Remote, Session, Whole};
use proptest::prelude::*;
use proseframe::engine::{Command, Editor, Granularity, Outcome, Platform, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{AttrValue, Block};
use proseframe::model::{Document, builtin};

const TABLE_COMMANDS: [Command; 14] = [
    Command::AddRowBefore,
    Command::AddRowAfter,
    Command::AddColumnBefore,
    Command::AddColumnAfter,
    Command::DeleteRow,
    Command::DeleteColumn,
    Command::DeleteTable,
    Command::MergeCells,
    Command::SplitCell,
    Command::ToggleHeaderRow,
    Command::ToggleHeaderColumn,
    Command::ToggleHeaderCell,
    Command::GoToNextCell,
    Command::GoToPreviousCell,
];

const HTML: [&str; 5] = [
    "<table><tr><td>a</td><td>b</td></tr><tr><td colspan=2>c</td></tr></table>",
    "<table><tr><td rowspan=2>x</td><td>y</td></tr><tr><td>z</td></tr></table>",
    "<table><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td></tr></table>",
    "<table><caption>t</caption><tr><th>h</th><th>i</th></tr></table>",
    "<p>plain</p>",
];

const BACKSPACE: Op = Op::Run(Command::DeleteBackward(Granularity::Grapheme));
const DELETE: Op = Op::Run(Command::DeleteForward(Granularity::Grapheme));
const ENTER: Op = Op::Run(Command::SplitBlock);
const COPY: Op = Op::Run(Command::Copy);
const CUT: Op = Op::Run(Command::Cut);
const PASTE: Op = Op::Paste;
const UNDO: Op = Op::Run(Command::Undo);
const REDO: Op = Op::Run(Command::Redo);

fn insert_table(rows: usize, cols: usize, header_row: bool) -> Op {
    Op::Run(Command::InsertTable {
        rows,
        cols,
        header_row,
    })
}

fn table(n: u8) -> Op {
    Op::Run(TABLE_COMMANDS[n as usize].clone())
}

fn set_span(rowspan: bool, n: u8) -> Op {
    Op::Run(Command::SetCellAttr {
        key: if rowspan { "rowspan" } else { "colspan" }.into(),
        value: AttrValue::Int(n as i64),
    })
}

fn cell((row, col): (u8, u8)) -> u16 {
    u16::from(row) << 8 | u16::from(col)
}

fn select_cells(a: (u8, u8), b: (u8, u8)) -> Op {
    Op::SelectCells(cell(a), cell(b))
}

fn into_cell(row: u8, col: u8) -> Op {
    ops::into_cell(cell((row, col)))
}

fn move_to(pos: u8, extend: bool) -> Op {
    let at = At::In(pos.into());
    Op::MoveTo { at, extend }
}

fn paste_html(n: u8) -> Op {
    ops::html(HTML[n as usize])
}

fn peer(edits: &[(u8, u8, u8)]) -> Op {
    let edit = |&(what, a, b): &(u8, u8, u8)| Remote::Edit(Edit::Table { what, a, b });
    Op::Merge(edits.iter().map(edit).collect())
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (1..4usize, 1..4usize, any::<bool>())
            .prop_map(|(rows, cols, header)| insert_table(rows, cols, header)),
        8 => (0..TABLE_COMMANDS.len() as u8).prop_map(table),
        1 => (any::<bool>(), 1..4u8).prop_map(|(rowspan, n)| set_span(rowspan, n)),
        3 => (any::<(u8, u8)>(), any::<(u8, u8)>()).prop_map(|(a, b)| select_cells(a, b)),
        4 => (any::<u8>(), any::<u8>()).prop_map(|(r, c)| into_cell(r, c)),
        2 => (any::<u8>(), any::<bool>()).prop_map(|(pos, extend)| move_to(pos, extend)),
        4 => "[a-c]{1,3}".prop_map(|text| ops::typed(&text)),
        2 => Just(BACKSPACE),
        1 => Just(DELETE),
        2 => Just(ENTER),
        1 => Just(COPY),
        1 => Just(CUT),
        2 => Just(PASTE),
        1 => (0..HTML.len() as u8).prop_map(paste_html),
        2 => Just(UNDO),
        1 => Just(REDO),
        2 => prop::collection::vec(any::<(u8, u8, u8)>(), 1..4).prop_map(|edits| peer(&edits)),
    ]
}

fn shape(doc: &Document) -> Vec<(Block, String)> {
    doc.blocks()
        .map(|b| (b.block, doc.block_text(b.index).unwrap_or_default()))
        .collect()
}

fn one_chain_a_table(doc: &Document) -> Result<(), String> {
    for (id, map) in &doc.table_maps_uncached() {
        let mut chains = map.cells().flat_map(|c| &c.blocks).map(|&index| {
            let mut parents = doc.block(index).expect("a block").block.parents;
            let upto = parents.iter().rposition(|p| p == builtin::TABLE);
            parents.truncate(upto.map_or(0, |i| i + 1));
            parents
        });
        let first = chains.next();
        if !chains.all(|chain| Some(&chain) == first.as_ref()) {
            return Err(format!(
                "table {id} stands in more than one chain\n{:?}",
                shape(doc)
            ));
        }
    }
    Ok(())
}

fn run(in_list: bool, ops: &[Op]) {
    let mut ed = Editor::with_document(
        testing::fresh(),
        SurfaceConfig::rich_text_for(Platform::Mac),
    );
    ed.execute(Command::InsertText("before".into())).unwrap();
    if in_list {
        ed.execute(Command::ToggleList(builtin::BULLET_ITEM.into()))
            .unwrap();
    }
    ed.execute(Command::InsertTable {
        rows: 2,
        cols: 2,
        header_row: false,
    })
    .unwrap();
    let mut session =
        Session::new(ed, Whole::BarringTablesMergesTore).also_holding(one_chain_a_table);
    for (i, op) in ops.iter().enumerate() {
        let before = shape(session.ed.document());
        let depth_before = session.ed.document().undo_depth();
        let done = session
            .step(op)
            .unwrap_or_else(|e| panic!("step {i} {op:?}: {e}"));
        let Done::Ran { history, outcome } = done else {
            continue;
        };
        match outcome {
            Outcome::Applied(_) => {}
            Outcome::Rejected(_) => {
                assert_eq!(
                    shape(session.ed.document()),
                    before,
                    "step {i} {op:?}: a refusal changes nothing"
                );
            }
            Outcome::Forward(c) => panic!("only a bound editor passes {c:?} on"),
        }
        if !history {
            let undone = session.undo_then_redo(depth_before, &before, shape);
            assert!(
                undone.unwrap() <= 2,
                "a command records at most two entries"
            );
        }
    }
    session.meet(&[]).unwrap();
    session.whole().unwrap();
}

proptest! {
    #![proptest_config(props::config(150))]

    #[test]
    fn random_table_sessions_keep_invariants(
        in_list in any::<bool>(),
        ops in prop::collection::vec(op(), 1..30),
    ) {
        run(in_list, &ops);
    }
}

#[test]
fn a_table_pasted_over_a_span_a_peers_column_cut_short_keeps_every_invariant() {
    for in_list in [false, true] {
        run(
            in_list,
            &[
                table(0),
                peer(&[(25, 0, 0)]),
                into_cell(114, 156),
                paste_html(0),
                BACKSPACE,
                peer(&[(71, 175, 0)]),
                move_to(97, false),
                paste_html(0),
            ],
        );
    }
}

#[test]
fn a_column_added_before_a_table_that_opens_the_document_undoes_with_the_table() {
    run(
        false,
        &[UNDO, insert_table(1, 1, false), table(2), UNDO, UNDO],
    );
}

#[test]
fn table_sessions_it_once_failed_on_keep_invariants() {
    let typed = ops::typed;
    let sessions = [
        (
            true,
            vec![select_cells((0, 0), (0, 0)), COPY, move_to(0, false), PASTE],
        ),
        (
            true,
            vec![
                table(4),
                DELETE,
                paste_html(3),
                select_cells((0, 0), (0, 0)),
                move_to(13, true),
                paste_html(0),
                UNDO,
                CUT,
                move_to(0, false),
                PASTE,
            ],
        ),
        (
            true,
            vec![
                UNDO,
                BACKSPACE,
                insert_table(3, 2, false),
                table(2),
                into_cell(80, 97),
                typed("aaa"),
                move_to(44, true),
                CUT,
            ],
        ),
        (
            false,
            vec![
                typed("a"),
                select_cells((0, 107), (0, 0)),
                BACKSPACE,
                typed("aaa"),
                move_to(25, true),
                BACKSPACE,
                insert_table(1, 1, false),
                paste_html(1),
                table(0),
                UNDO,
                table(1),
                into_cell(234, 237),
                table(0),
                UNDO,
                typed("a"),
                move_to(6, true),
                CUT,
            ],
        ),
        (
            false,
            vec![
                peer(&[(66, 224, 231), (254, 245, 63), (56, 81, 202)]),
                BACKSPACE,
                PASTE,
                insert_table(3, 2, true),
                paste_html(4),
                table(4),
                BACKSPACE,
                insert_table(3, 1, false),
                typed("c"),
                into_cell(248, 67),
                table(0),
                table(12),
                typed("b"),
                paste_html(0),
                PASTE,
                peer(&[(245, 87, 215), (20, 115, 153)]),
                table(11),
                move_to(3, true),
                peer(&[(140, 20, 173), (204, 39, 189), (170, 61, 105)]),
                table(7),
                table(2),
            ],
        ),
    ];
    for (in_list, ops) in sessions {
        run(in_list, &ops);
    }
}
