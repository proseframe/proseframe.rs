use crate::engine::proptest_config as props;
use crate::support::schema_with_annotations;

use props::ops::{self, At, Done, Finish, Op, Remote, Session, Whole};
use proptest::prelude::*;
use proseframe::engine::{Command, Editor, Granularity, Outcome, Platform, SurfaceConfig};
use proseframe::model::{Annotated, Document, Span, testing};
use proseframe::model::{Annotation, Block, BlockType, Mark, builtin};

const COMMENT: &str = "comment";

const TEXTS: [&str; 4] = ["a", "bc", " ", "- "];

const COMPOSED: [&str; 4] = ["に", "ほ", "x", "yz"];

const PASTES: [&str; 3] = [
    "<img src=\"y.png\" alt=\"pic\">",
    "<p>x</p><hr><p>y</p>",
    "<table><tr><td>p</td><td>q</td></tr></table>",
];

const TABLE_COMMANDS: [Command; 9] = [
    Command::AddRowBefore,
    Command::AddRowAfter,
    Command::AddColumnBefore,
    Command::AddColumnAfter,
    Command::DeleteRow,
    Command::DeleteColumn,
    Command::DeleteTable,
    Command::MergeCells,
    Command::SplitCell,
];

const BACKSPACE: Op = Op::Run(Command::DeleteBackward(Granularity::Grapheme));
const DELETE: Op = Op::Run(Command::DeleteForward(Granularity::Grapheme));
const ENTER: Op = Op::Run(Command::SplitBlock);
const SELECT_ALL: Op = Op::Run(Command::SelectAll);
const INSERT_RULE: Op = Op::Run(Command::InsertHorizontalRule);
const INSERT_TABLE: Op = Op::Run(Command::InsertTable {
    rows: 2,
    cols: 2,
    header_row: false,
});
const UNDO: Op = Op::Run(Command::Undo);
const REDO: Op = Op::Run(Command::Redo);
const REMOVE_ANNOTATION: Op = Op::RemoveAnnotation {
    kind: None,
    which: 0,
};

fn typed(i: u8) -> Op {
    ops::typed(TEXTS[i as usize])
}

fn table(n: u8) -> Op {
    Op::Run(TABLE_COMMANDS[n as usize].clone())
}

fn paste(i: u8) -> Op {
    ops::html(PASTES[i as usize])
}

fn move_to(pos: u16, extend: bool) -> Op {
    let at = At::In(pos);
    Op::MoveTo { at, extend }
}

fn bold() -> Op {
    Op::Run(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
}

fn annotate() -> Op {
    Op::Run(Command::Annotate {
        range: None,
        annotation: Annotation::of_kind(COMMENT).with("body", "b"),
    })
}

fn compose(updates: Vec<(String, usize)>, finish: u8) -> Op {
    let finish = [Finish::End, Finish::Cancel, Finish::ClearThenResume][finish as usize].clone();
    Op::Compose { updates, finish }
}

fn remote(raw: u16, which: u8) -> Remote {
    let past = At::Past(raw);
    match which {
        0 => Remote::Run(past, Command::InsertText("z".into())),
        1 => Remote::Run(past, Command::SplitBlock),
        2 => Remote::Run(past, Command::DeleteBackward(Granularity::Grapheme)),
        3 => Remote::Run(past, Command::InsertHorizontalRule),
        _ => Remote::Run(At::Cell(raw & 0xff), Command::AddRowAfter),
    }
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (0..TEXTS.len() as u8).prop_map(typed),
        2 => Just(BACKSPACE),
        1 => Just(DELETE),
        2 => Just(ENTER),
        4 => ops::moves(),
        2 => any::<u8>().prop_map(|raw| ops::into_cell(raw.into())),
        1 => Just(SELECT_ALL),
        2 => Just(bold()),
        2 => Just(annotate()),
        1 => Just(REMOVE_ANNOTATION),
        1 => Just(INSERT_RULE),
        1 => Just(INSERT_TABLE),
        3 => (0..TABLE_COMMANDS.len() as u8).prop_map(table),
        1 => (0..PASTES.len() as u8).prop_map(paste),
        2 => (ops::composing(&COMPOSED, 1..4), 0..3u8)
            .prop_map(|(updates, finish)| compose(updates, finish)),
        5 => Just(UNDO),
        3 => Just(REDO),
        2 => ops::remotes((any::<u16>(), 0..5u8).prop_map(|(raw, which)| remote(raw, which)))
            .prop_map(Op::Merge),
    ]
}

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.annotations.insert(COMMENT.to_owned());
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema_with_annotations(&[COMMENT]));
    config
}

fn start() -> Document {
    let mut d = testing::fresh_with_schema(schema_with_annotations(&[COMMENT]));
    d.insert(1, "intro text here").unwrap();
    d.annotate(1..6, &Annotation::of_kind(COMMENT).with("body", "c"))
        .unwrap();
    let id = d.insert_table(d.len(), 2, 2).unwrap();
    let map = d.table(&id).unwrap();
    for (n, cell) in map.grid_cells().iter().enumerate() {
        let at = d.block(cell.blocks[0]).unwrap().text_range().end;
        d.insert(at, &format!("c{n}")).unwrap();
    }
    for block in [
        Block::from(BlockType::Paragraph),
        Block::new(builtin::HORIZONTAL_RULE),
        Block::new(builtin::IMAGE).with_attr("src", "x.png"),
        Block::from(BlockType::Paragraph),
    ] {
        let end = d.len();
        d.split_block(end, block).unwrap();
    }
    let end = d.len();
    d.insert(end, "tail").unwrap();
    assert!(d.validate().is_empty(), "{:?}", d.validate());
    let mut d = testing::without_history(&mut d);
    d.take_changes();
    d
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    spans: Vec<Span>,
    annotations: Vec<Annotated>,
    grids: Vec<String>,
}

fn snapshot(doc: &Document) -> Snapshot {
    Snapshot {
        spans: doc.spans(),
        annotations: doc.annotations(),
        grids: ops::grids(doc),
    }
}

fn run(ops: &[Op]) -> Result<(), String> {
    let editor = Editor::with_document(start(), config());
    let mut session = Session::new(editor, Whole::BarringTablesMergesTore);
    let first = snapshot(session.ed.document());
    for (i, op) in ops.iter().enumerate() {
        let before = snapshot(session.ed.document());
        let done =
            props::caught(|| session.step(op)).map_err(|e| format!("step {i} {op:?}: {e}"))?;
        let refused = matches!(
            done,
            Done::Ran {
                outcome: Outcome::Rejected(_),
                ..
            }
        );
        if refused && snapshot(session.ed.document()) != before {
            return Err(format!(
                "step {i} {op:?} was refused and changed the document"
            ));
        }
    }
    if session.merged {
        return Ok(());
    }
    session.undo_then_redo(0, &first, snapshot).map(|_| ())
}

proptest! {
    #![proptest_config(ProptestConfig {
        max_shrink_iters: 400,
        ..props::config(96)
    })]

    #[test]
    fn random_editing_with_undo_redo_and_merges_keeps_documents_whole(
        ops in prop::collection::vec(op(), 1..36),
    ) {
        let result = props::within_deadline(move || run(&ops));
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }
}

fn op_at_the_start() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(move_to(0, false)),
        2 => ops::moves(),
        3 => Just(INSERT_RULE),
        2 => Just(INSERT_TABLE),
        2 => (0..TABLE_COMMANDS.len() as u8).prop_map(table),
        1 => Just(SELECT_ALL),
        2 => (0..TEXTS.len() as u8).prop_map(typed),
        1 => Just(ENTER),
        1 => Just(BACKSPACE),
        1 => Just(bold()),
        1 => (0..PASTES.len() as u8).prop_map(paste),
        2 => any::<u8>().prop_map(|raw| ops::into_cell(raw.into())),
        1 => Just(DELETE),
        1 => Just(annotate()),
        4 => Just(UNDO),
        3 => Just(REDO),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        max_shrink_iters: 400,
        ..props::config(96)
    })]

    #[test]
    fn random_rules_and_tables_at_the_start_with_undo_redo_keep_documents_whole(
        ops in prop::collection::vec(op_at_the_start(), 1..24),
    ) {
        let result = props::within_deadline(move || run(&ops));
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }
}

#[test]
fn sessions_it_once_failed_on_keep_documents_whole() {
    let sessions = [
        vec![
            INSERT_TABLE,
            paste(2),
            paste(0),
            compose(vec![("に".into(), 0)], 0),
        ],
        vec![
            SELECT_ALL,
            INSERT_RULE,
            REMOVE_ANNOTATION,
            table(0),
            BACKSPACE,
            annotate(),
        ],
    ];
    for ops in sessions {
        if let Err(e) = run(&ops) {
            panic!("{ops:?}: {e}");
        }
    }
}

#[test]
fn a_rule_put_before_the_first_block_undone_and_redone_leaves_the_older_entries_undoable() {
    let sessions = [
        vec![
            INSERT_TABLE,
            SELECT_ALL,
            typed(0),
            move_to(43280, false),
            INSERT_RULE,
            UNDO,
            REDO,
        ],
        vec![INSERT_TABLE, typed(0), table(6), INSERT_RULE, UNDO, REDO],
        vec![
            paste(2),
            SELECT_ALL,
            typed(0),
            ENTER,
            typed(0),
            move_to(45996, false),
            INSERT_RULE,
            UNDO,
            REDO,
        ],
    ];
    for ops in sessions {
        if let Err(e) = run(&ops) {
            panic!("{ops:?}: {e}");
        }
    }
}

#[test]
fn backspace_after_a_rule_that_starts_a_merged_cell_leaves_the_table_whole() {
    let ops = [
        INSERT_TABLE,
        paste(2),
        typed(0),
        UNDO,
        table(7),
        INSERT_RULE,
        BACKSPACE,
    ];
    if let Err(e) = run(&ops) {
        panic!("{e}");
    }
}

#[test]
fn a_column_added_before_a_table_that_opens_the_document_undoes_and_redoes() {
    let ops = [INSERT_TABLE, table(2), UNDO, REDO];
    if let Err(e) = run(&ops) {
        panic!("{e}");
    }
}

#[test]
fn a_letter_typed_over_an_annotated_letter_redoes_without_the_annotation() {
    let ops = [
        typed(2),
        ENTER,
        typed(0),
        UNDO,
        paste(0),
        move_to(4836, true),
        annotate(),
        typed(2),
    ];
    if let Err(e) = run(&ops) {
        panic!("{e}");
    }
}
