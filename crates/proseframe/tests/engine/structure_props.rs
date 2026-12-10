use crate::engine::proptest_config as props;
use crate::harness;
use harness::*;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use proptest::prelude::*;
use proseframe::engine::{
    ClipboardPayload, Command, Direction, Editor, Granularity, MoveUnit, Outcome, Platform,
    Selection, SurfaceConfig,
};
use proseframe::model::tablemap::Axis;
use proseframe::model::testing;
use proseframe::model::{Block, Document, builtin};

const DEADLINE: Duration = Duration::from_secs(120);

#[derive(Clone, Debug)]
enum Op {
    Type(u8),
    Enter,
    LineBreak,
    Backspace(bool),
    Delete(bool),
    Lift,
    Sink,
    Outdent,
    ToggleList(bool),
    ToggleQuote,
    SetBlock(u8),
    Arrow {
        kind: u8,
        forward: bool,
        extend: bool,
    },
    MoveTo {
        pos: u16,
        extend: bool,
    },
    SelectNode(u16),
    ClickGap(u16),
    SelectAll,
    InsertRule,
    Paste(u8),
    Link(u8),
    Undo,
    Redo,
    Merge(Vec<(u8, u16, u8)>),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0..TEXTS.len() as u8).prop_map(Op::Type),
        3 => Just(Op::Enter),
        1 => Just(Op::LineBreak),
        3 => any::<bool>().prop_map(Op::Backspace),
        2 => any::<bool>().prop_map(Op::Delete),
        2 => Just(Op::Lift),
        2 => Just(Op::Sink),
        2 => Just(Op::Outdent),
        2 => any::<bool>().prop_map(Op::ToggleList),
        1 => Just(Op::ToggleQuote),
        2 => (0..4u8).prop_map(Op::SetBlock),
        5 => (0..6u8, any::<bool>(), any::<bool>())
            .prop_map(|(kind, forward, extend)| Op::Arrow { kind, forward, extend }),
        5 => (any::<u16>(), any::<bool>()).prop_map(|(pos, extend)| Op::MoveTo { pos, extend }),
        2 => any::<u16>().prop_map(Op::SelectNode),
        2 => any::<u16>().prop_map(Op::ClickGap),
        1 => Just(Op::SelectAll),
        2 => Just(Op::InsertRule),
        2 => (0..PASTES.len() as u8).prop_map(Op::Paste),
        2 => (0..3u8).prop_map(Op::Link),
        2 => Just(Op::Undo),
        1 => Just(Op::Redo),
        2 => prop::collection::vec((0..REPLICAS as u8, any::<u16>(), 0..REMOTE.len() as u8), 1..5)
            .prop_map(Op::Merge),
    ]
}

const TEXTS: [&str; 8] = ["a", "bc", " ", "- ", "> ", "1. ", "```", "---"];

const PASTES: [&str; 6] = [
    "<img src=\"x.png\" alt=\"pic\">",
    "<p>x</p><hr><p>y</p>",
    "<table><tr><td>p</td><td>q</td></tr></table>",
    "<ul><li>m<ul><li>n</li></ul></li></ul>",
    "<blockquote><p>r</p></blockquote>",
    "s\nt",
];

const REPLICAS: usize = 2;

const REMOTE: [&str; 10] = [
    "type",
    "enter",
    "backspace",
    "list",
    "lift",
    "rule",
    "sink",
    "heading",
    "quote",
    "undo",
];

fn start(which: usize) -> Built {
    match which {
        0 => doc!(
            p!("intro text"),
            ul!(
                li!(p!("one"), table!(tr!(td!(p!("a")), td!(p!("b"))))),
                li!(p!("two"), ul!(li!(p!("three"), ol!(li!(p!("four"))))))
            ),
            hr!(),
            blockquote!(p!("quoted"), ul!(li!(p!("qi"))), hr!()),
            pre!("code\nmore"),
            p!("tail ", a!("link"))
        ),
        _ => doc!(
            hr!(),
            ol!(li!(
                p!("x"),
                blockquote!(p!("q")),
                table!(tr!(td!(p!("c"))))
            )),
            table!(tr!(td!(ul!(li!(p!("e")))), td!(blockquote!(p!("f"))))),
            p!("")
        ),
    }
}

fn config() -> SurfaceConfig {
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&proseframe::model::Schema::builtin());
    config
}

fn editor(which: usize) -> Editor {
    let mut doc = start(which).document();
    let at = doc.block(0).expect("a block").range.end;
    doc.split_block(at, Block::new(builtin::IMAGE).with_attr("src", "x.png"))
        .expect("an image block");
    let mut doc = testing::without_history(&mut doc);
    doc.take_changes();
    Editor::with_document(doc, config())
}

fn command(ed: &Editor, op: &Op) -> Option<Command> {
    let len = ed.document().len();
    let pos = |raw: u16| raw as usize % (len + 1);
    let dir = |forward: bool| {
        if forward {
            Direction::Forward
        } else {
            Direction::Backward
        }
    };
    let granularity = |word: bool| {
        if word {
            Granularity::Word
        } else {
            Granularity::Grapheme
        }
    };
    Some(match op {
        Op::Type(i) => Command::InsertText(TEXTS[*i as usize].into()),
        Op::Enter => Command::SplitBlock,
        Op::LineBreak => Command::InsertLineBreak,
        Op::Backspace(word) => Command::DeleteBackward(granularity(*word)),
        Op::Delete(word) => Command::DeleteForward(granularity(*word)),
        Op::Lift => Command::Lift,
        Op::Sink => Command::IndentListItem,
        Op::Outdent => Command::OutdentListItem,
        Op::ToggleList(bullet) => Command::ToggleList(
            if *bullet {
                builtin::BULLET_ITEM
            } else {
                builtin::ORDERED_ITEM
            }
            .into(),
        ),
        Op::ToggleQuote => {
            Command::ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE))
        }
        Op::SetBlock(k) => Command::SetBlockType(match k {
            0 => Block::new(builtin::PARAGRAPH),
            1 => Block::new(builtin::HEADING).with_attr("level", 2i64),
            2 => Block::new(builtin::CODE_BLOCK),
            _ => Block::new(builtin::BULLET_ITEM),
        }),
        Op::Arrow {
            kind,
            forward,
            extend,
        } => {
            let direction = dir(*forward);
            let axis = if kind % 2 == 0 {
                Axis::Horizontal
            } else {
                Axis::Vertical
            };
            match kind {
                0 | 1 => Command::GapArrow {
                    axis,
                    direction,
                    extend: false,
                    end_of_textblock: true,
                },
                2 | 3 => Command::CaptureArrow {
                    axis,
                    direction,
                    extend: *extend,
                    end_of_textblock: true,
                },
                4 => Command::MoveBy {
                    unit: MoveUnit::Grapheme,
                    direction,
                    extend: *extend,
                },
                _ => Command::MoveBy {
                    unit: if *extend {
                        MoveUnit::Word
                    } else {
                        MoveUnit::BlockBoundary
                    },
                    direction,
                    extend: false,
                },
            }
        }
        Op::MoveTo { pos: p, extend } => Command::MoveTo {
            pos: pos(*p),
            extend: *extend,
        },
        Op::SelectNode(p) => Command::SelectNode {
            pos: pos(*p),
            level: None,
        },
        Op::ClickGap(b) => Command::ClickGap {
            boundary: *b as usize % (ed.document().block_count() + 1),
        },
        Op::SelectAll => Command::SelectAll,
        Op::InsertRule => Command::InsertHorizontalRule,
        Op::Paste(i) => {
            let html = PASTES[*i as usize];
            if html.starts_with('<') {
                Command::Paste(ClipboardPayload {
                    text: String::new(),
                    fragment: None,
                    html: Some(html.into()),
                })
            } else {
                Command::Paste(ClipboardPayload::plain(html))
            }
        }
        Op::Link(k) => match k {
            0 => Command::SetLink {
                href: "https://a.test/".into(),
            },
            1 => Command::ToggleLink {
                href: "https://b.test/".into(),
            },
            _ => Command::UnsetLink,
        },
        Op::Undo => Command::Undo,
        Op::Redo => Command::Redo,
        Op::Merge(_) => return None,
    })
}

fn remote_edits(other: &mut Document, edits: &[(u16, u8)]) -> Result<(), String> {
    let doc = std::mem::replace(other, testing::fresh());
    let mut ed = Editor::with_document(doc, config());
    let mut clock = 10_000u64;
    for (raw, which) in edits {
        clock += 5_000;
        ed.set_time_ms(clock);
        let len = ed.document().len();
        ed.execute(Command::MoveTo {
            pos: 1 + *raw as usize % len,
            extend: false,
        })
        .map_err(|e| format!("the other replica's caret: {e}"))?;
        let cmd = match REMOTE[*which as usize] {
            "type" => Command::InsertText("z".into()),
            "enter" => Command::SplitBlock,
            "backspace" => Command::DeleteBackward(Granularity::Grapheme),
            "list" => Command::ToggleList(builtin::BULLET_ITEM.into()),
            "lift" => Command::Lift,
            "rule" => Command::InsertHorizontalRule,
            "sink" => Command::IndentListItem,
            "heading" => {
                Command::SetBlockType(Block::new(builtin::HEADING).with_attr("level", 3i64))
            }
            "quote" => {
                Command::ToggleBlockType(Block::new(builtin::PARAGRAPH).within(builtin::BLOCKQUOTE))
            }
            _ => Command::Undo,
        };
        ed.execute(cmd.clone())
            .map_err(|e| format!("the other replica's {cmd:?}: {e}"))?;
    }
    *other = ed.into_document();
    Ok(())
}

fn check_merged(ed: &mut Editor, others: &mut [Document]) -> Result<(), String> {
    let spans = ed.document().spans();
    for other in others.iter() {
        if other.spans() != spans {
            return Err("the replicas did not converge".into());
        }
    }
    let persist = testing::capabilities().persist;
    for doc in std::iter::once(ed.document_mut()).chain(others.iter_mut()) {
        doc.verify_cache().map_err(|e| format!("cache: {e}"))?;
        if persist {
            let loaded =
                testing::reload(&doc.save().unwrap(), proseframe::model::Schema::builtin())
                    .map_err(|e| format!("the merged document does not load: {e}"))?;
            if loaded.spans() != spans {
                return Err("the merged document loads as another document".into());
            }
        }
    }
    Ok(())
}

fn malformed(doc: &Document) -> Vec<String> {
    doc.validate().iter().map(|m| m.to_string()).collect()
}

fn check(ed: &Editor) -> Result<(), String> {
    let doc = ed.document();
    let len = doc.len();
    let sel = ed.selection();
    let atom_block = |pos: usize| {
        let block = doc.block_at(pos);
        doc.schema()
            .block(&block.block.type_name)
            .is_some_and(|spec| spec.content == proseframe::model::BlockContent::Atom)
    };
    match &sel {
        Selection::Text { anchor, head, .. } => {
            for end in [*anchor, *head] {
                if end < 1 || end > len {
                    return Err(format!("{sel:?} outside 1..={len}"));
                }
                if atom_block(end - 1) {
                    return Err(format!("{sel:?} rests inside a block atom"));
                }
            }
        }
        Selection::Node { pos, .. } => {
            let names_an_atom = *pos < len
                && if doc.is_block(*pos) {
                    atom_block(*pos)
                } else {
                    doc.is_atom_at(*pos)
                };
            if !names_an_atom {
                return Err(format!("{sel:?} names no atom"));
            }
        }
        Selection::Cells(cells) => {
            let map = doc
                .table(&cells.table)
                .ok_or_else(|| format!("{sel:?}: no such table"))?;
            if map.cell(&cells.anchor).is_none() || map.cell(&cells.head).is_none() {
                return Err(format!("{sel:?}: its cells are gone"));
            }
        }
        Selection::All { end } => {
            if *end != len {
                return Err(format!("{sel:?} with the document {len} long"));
            }
        }
        Selection::Gap { pos, .. } => {
            if *pos > len || ed.gap_cursor_context().is_none() {
                return Err(format!("{sel:?} is not a valid gap"));
            }
        }
    }
    doc.verify_cache().map_err(|e| format!("cache: {e}"))?;
    let bad = malformed(doc);
    if !bad.is_empty() {
        return Err(format!("malformed: {bad:?}"));
    }
    Ok(())
}

fn shape(doc: &Document) -> Vec<(Block, String)> {
    doc.blocks()
        .map(|b| (b.block.clone(), doc.block_text(b.index).unwrap_or_default()))
        .collect()
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>()
        .cloned()
        .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default()
}

fn run(which: usize, ops: &[Op]) -> Result<(), String> {
    let mut ed = editor(which);
    check(&ed).map_err(|e| format!("the start document: {e}"))?;
    let mut others: Vec<Document> = if testing::capabilities().merge {
        (0..REPLICAS)
            .map(|_| ed.document_mut().fork().unwrap())
            .collect()
    } else {
        Vec::new()
    };
    let mut clock = 10_000u64;
    for (i, op) in ops.iter().enumerate() {
        clock += 5_000;
        ed.set_time_ms(clock);
        let before = shown(&ed);
        let context = |what: &str| format!("step {i} {op:?}: {what}\n  before: {before}");
        if let Op::Merge(edits) = op {
            if others.is_empty() {
                continue;
            }
            let merged = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
                for (n, other) in others.iter_mut().enumerate() {
                    let mine: Vec<(u16, u8)> = edits
                        .iter()
                        .filter(|(replica, ..)| *replica as usize == n)
                        .map(|(_, raw, which)| (*raw, *which))
                        .collect();
                    remote_edits(other, &mine)?;
                }
                for other in others.iter_mut() {
                    ed.merge(other).map_err(|e| format!("merge: {e}"))?;
                }
                for other in others.iter_mut() {
                    other
                        .merge(ed.document_mut())
                        .map_err(|e| format!("merge back: {e}"))?;
                }
                check_merged(&mut ed, &mut others)
            }));
            match merged {
                Err(p) => return Err(context(&format!("panic: {}", panic_text(p)))),
                Ok(Err(e)) => return Err(context(&format!("{e}\n  after: {}", shown(&ed)))),
                Ok(Ok(())) => {}
            }
            check(&ed).map_err(|e| context(&format!("{e}\n  after: {}", shown(&ed))))?;
            continue;
        }
        let Some(cmd) = command(&ed, op) else {
            continue;
        };
        let start = shape(ed.document());
        let out = catch_unwind(AssertUnwindSafe(|| ed.execute(cmd.clone())));
        let out = match out {
            Err(p) => return Err(context(&format!("{cmd:?} panicked: {}", panic_text(p)))),
            Ok(Err(e)) => return Err(context(&format!("{cmd:?} failed: {e}"))),
            Ok(Ok(out)) => out,
        };
        check(&ed).map_err(|e| context(&format!("{cmd:?}: {e}\n  after: {}", shown(&ed))))?;
        if matches!(out, Outcome::Rejected(_)) && shape(ed.document()) != start {
            return Err(context(&format!(
                "{cmd:?} was refused and changed the document"
            )));
        }
    }
    Ok(())
}

fn run_within_deadline(which: usize, ops: Vec<Op>) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run(which, &ops));
    });
    match rx.recv_timeout(DEADLINE) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => Err(format!("no answer within {DEADLINE:?}")),
        Err(RecvTimeoutError::Disconnected) => Err("the session's thread died".into()),
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        max_shrink_iters: 400,
        ..props::config(96)
    })]

    #[test]
    fn random_structural_edits_keep_documents_well_formed(
        which in 0usize..2,
        ops in prop::collection::vec(op(), 1..40),
    ) {
        let result = run_within_deadline(which, ops);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }
}

const RUNS: usize = 8;

fn replay(which: usize, ops: &[Op]) {
    for _ in 0..RUNS {
        if let Err(e) = run(which, ops) {
            panic!("{e}");
        }
    }
}

#[test]
fn undo_after_merges_leaves_no_text_in_a_rule_or_an_image() {
    replay(
        1,
        &[
            Op::SelectAll,
            Op::Type(0),
            Op::Merge(vec![(0, 0, 2)]),
            Op::Merge(vec![(0, 0, 0)]),
            Op::Undo,
        ],
    );
    replay(
        0,
        &[
            Op::MoveTo {
                pos: 13679,
                extend: true,
            },
            Op::Backspace(false),
            Op::Delete(false),
            Op::Arrow {
                kind: 2,
                forward: true,
                extend: false,
            },
            Op::Type(0),
            Op::SelectAll,
            Op::Type(0),
            Op::Redo,
            Op::Merge(vec![(0, 0, 0)]),
            Op::Undo,
        ],
    );
}

#[test]
fn undo_after_merges_leaves_no_block_naming_a_table_it_removed() {
    replay(
        0,
        &[
            Op::Type(0),
            Op::SelectAll,
            Op::Paste(2),
            Op::Arrow {
                kind: 0,
                forward: false,
                extend: false,
            },
            Op::Merge(vec![(0, 0, 2)]),
            Op::Merge(vec![(0, 11685, 5)]),
            Op::Undo,
        ],
    );
}

#[test]
fn undo_after_merges_leaves_no_orphan() {
    replay(
        1,
        &[
            Op::Type(7),
            Op::MoveTo {
                pos: 25397,
                extend: false,
            },
            Op::SelectNode(4385),
            Op::Link(1),
            Op::Type(6),
            Op::Backspace(true),
            Op::ClickGap(37431),
            Op::Link(0),
            Op::MoveTo {
                pos: 37613,
                extend: true,
            },
            Op::SetBlock(0),
            Op::Backspace(false),
            Op::SetBlock(1),
            Op::ClickGap(50175),
            Op::Merge(vec![(0, 62046, 7), (0, 52237, 3)]),
            Op::Undo,
            Op::Undo,
            Op::Type(0),
            Op::Enter,
        ],
    );
}

#[test]
fn merges_leave_none_of_the_shapes_only_concurrent_edits_make() {
    replay(
        1,
        &[
            Op::Merge(vec![(0, 4631, 2)]),
            Op::Lift,
            Op::Merge(vec![(0, 6096, 8)]),
        ],
    );
    replay(
        1,
        &[
            Op::Delete(false),
            Op::Enter,
            Op::MoveTo {
                pos: 2108,
                extend: true,
            },
            Op::Type(0),
            Op::Merge(vec![(0, 61873, 5)]),
        ],
    );
    replay(
        1,
        &[
            Op::Delete(false),
            Op::Enter,
            Op::MoveTo {
                pos: 2710,
                extend: false,
            },
            Op::Arrow {
                kind: 0,
                forward: true,
                extend: false,
            },
            Op::Type(0),
            Op::Undo,
            Op::Type(0),
            Op::Merge(vec![(0, 61874, 5)]),
        ],
    );
    replay(
        1,
        &[
            Op::SelectAll,
            Op::Type(0),
            Op::Undo,
            Op::Lift,
            Op::Merge(vec![(0, 14958, 5)]),
        ],
    );
}

#[test]
fn a_merge_cutting_a_table_between_its_cells_leaves_every_cell_a_block() {
    replay(
        0,
        &[Op::SelectAll, Op::Paste(2), Op::Merge(vec![(0, 2011, 5)])],
    );
}

#[test]
fn a_block_a_peer_made_in_a_column_this_replica_removed_leaves_the_table() {
    replay(
        1,
        &[
            Op::MoveTo {
                pos: 1367,
                extend: false,
            },
            Op::Type(2),
            Op::Paste(3),
            Op::InsertRule,
            Op::Undo,
            Op::MoveTo {
                pos: 26656,
                extend: true,
            },
            Op::Type(0),
            Op::Merge(vec![(0, 50723, 1)]),
        ],
    );
}

#[test]
fn a_table_pasted_where_a_peer_quoted_the_paragraph_keeps_every_cell() {
    let session = |peer: Vec<(u8, u16, u8)>| {
        vec![
            Op::SelectAll,
            Op::Backspace(false),
            Op::Merge(vec![(1, 48641, 7)]),
            Op::Paste(2),
            Op::Merge(peer),
        ]
    };
    replay(1, &session(vec![(0, 19173, 8)]));
    let mut busy = vec![(0, 0, 0); 20];
    busy.push((0, 0, 8));
    replay(1, &session(busy));
}

#[test]
fn a_table_pasted_into_a_list_twice_around_a_redo_leaves_it_well_formed() {
    replay(
        0,
        &[
            Op::ToggleList(false),
            Op::Paste(2),
            Op::Arrow {
                kind: 4,
                forward: false,
                extend: false,
            },
            Op::Redo,
            Op::Paste(2),
            Op::Arrow {
                kind: 0,
                forward: false,
                extend: false,
            },
            Op::Type(0),
        ],
    );
}
