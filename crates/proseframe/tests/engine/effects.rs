use std::collections::{BTreeMap, BTreeSet};

use crate::harness;
use harness::*;

use proseframe::document::{Plugin, PluginKey, Read, Request};
use proseframe::engine::drawn::TextEnd;
use proseframe::engine::{
    Access, Boundary, Case, ClipboardPayload, Command, CommandArgs, CommandStep, Direction, Editor,
    Effect, Granularity, MoveUnit, NodeRef, Outcome, Placed as At, Rejection, Selection, TextUnit,
};
use proseframe::model::tablemap::Axis;
use proseframe::model::{
    Alignment, Annotation, AttrRef, AttrValue, Block, ContainerId, InlineRepair, InstanceId,
    ListMarker, ListNumbering, Mark, Payload, Range, Splice, TextDirection, builtin,
};

use super::can::{Step, documents, editor, select};

const WRITE: &str = "effects.write";
const MOVE: &str = "effects.move";

const NEEDS_THE_APPS_SCHEMA: [&str; 9] = [
    "ExitInline",
    "Annotate",
    "RemoveAnnotation",
    "InsertAtom",
    "RemoveAtom",
    "RepairInline",
    "WrapInContainer",
    "SetContainerAttrs",
    "EditTextAttr",
];

fn fixtures() -> Vec<(&'static str, Built)> {
    let mut fixtures = documents();
    fixtures.push((
        "code at both edges",
        doc!(pre!("first"), p!("mid"), pre!("last")),
    ));
    fixtures.push((
        "a rule and a table at the edges",
        doc!(
            hr!(),
            p!("between"),
            table!(
                tr!(td!(p!("a")), td!(p!("b"))),
                tr!(td!(p!("c")), td!(p!("d")))
            )
        ),
    ));
    fixtures
}

fn ready(built: &Built, steps: &[Step]) -> Editor {
    let mut ed = editor(built, steps);
    ed.register_command(WRITE, |ed, _| {
        ed.document_mut().insert(1, "w")?;
        Ok(CommandStep::done())
    })
    .unwrap();
    ed.register_command_with_effect(MOVE, Effect::Moves, |ed, _| {
        ed.set_selection(Selection::caret(1))?;
        Ok(CommandStep::done())
    })
    .unwrap();
    ed
}

fn states(built: &Built) -> Vec<Vec<Step>> {
    let probe = editor(built, &[]);
    let (len, blocks) = (probe.document().len(), probe.document().blocks().count());
    let mut out: Vec<Vec<Step>> = (1..=len).map(|pos| select(pos, pos)).collect();
    for a in (1..len).step_by(7) {
        out.push(select(a, (a + 5).min(len)));
    }
    for pos in 0..len {
        out.push(vec![Step::Cmd(Command::SelectNode { pos, level: None })]);
    }
    for boundary in 0..=blocks {
        out.push(vec![Step::Cmd(Command::ClickGap { boundary })]);
    }
    for a in (1..len).step_by(4) {
        out.push(vec![Step::Cmd(Command::SelectCells {
            anchor: a,
            head: a + 3,
        })]);
    }
    out.push(vec![Step::Cmd(Command::SelectAll)]);
    let mut typed = select(2, 2);
    typed.push(Step::Cmd(Command::InsertText("z".into())));
    out.push(typed.clone());
    typed.push(Step::Cmd(Command::Undo));
    out.push(typed);
    let mut seen = BTreeSet::new();
    out.into_iter()
        .filter(|steps| {
            let ed = editor(built, steps);
            seen.insert(format!(
                "{:?} {} {}",
                ed.selection(),
                ed.document().undo_depth(),
                ed.document().redo_depth()
            ))
        })
        .collect()
}

fn every_command(ed: &Editor) -> Vec<Command> {
    use Command::*;
    let doc = ed.document();
    let markers: Vec<usize> = doc.blocks().map(|block| block.range.start).collect();
    let blocks = markers.len();
    let mut out = vec![
        SelectParentBlock,
        SelectTextblockStart,
        SelectTextblockEnd,
        ExitInline { forward: true },
        ExitInline { forward: false },
        GoToNextCell,
        GoToPreviousCell,
        MoveTo {
            pos: 3,
            extend: false,
        },
        MoveTo {
            pos: 5,
            extend: true,
        },
        MoveToEnd {
            end: TextEnd::at(4),
            extend: false,
        },
        SelectAll,
        SelectUnit {
            pos: 3,
            unit: TextUnit::Word,
        },
        SelectUnit {
            pos: 3,
            unit: TextUnit::Block,
        },
        SelectUnitAt {
            end: TextEnd::at(3),
            unit: TextUnit::Word,
        },
        Copy,
        CodeBlockArrow {
            direction: Direction::Backward,
        },
        CodeBlockArrow {
            direction: Direction::Forward,
        },
        Undo,
        Redo,
        InsertText("é".into()),
        DeleteBackward(Granularity::Grapheme),
        DeleteBackward(Granularity::Word),
        DeleteForward(Granularity::Grapheme),
        DeleteVisibleText(Range::new(2, 4)),
        InsertLineBreak,
        TransformCase(Case::Upper),
        EditTextAttr {
            attr: AttrRef::object("none", "text"),
            splices: vec![Splice::insert(0, "x")],
        },
        Cut,
        Paste(ClipboardPayload::plain("pasted")),
        ToggleFormat(Mark::flag(builtin::BOLD)),
        ClearFormatting,
        SetLink {
            href: "https://x.test".into(),
        },
        UnsetLink,
        ToggleLink {
            href: "https://x.test".into(),
        },
        SetAlignment(Alignment::Center),
        SetListNumbering(ListNumbering::StartAt(4)),
        SetListMarker(Some(ListMarker::LowerRoman)),
        SetTextDirection(TextDirection::Rtl),
        InsertHorizontalRule,
        SplitBlock,
        SetBlockType(Block::new(builtin::HEADING).with_attr("level", 1i64)),
        ToggleBlockType(Block::new(builtin::CODE_BLOCK)),
        Lift,
        JoinUp,
        JoinDown,
        ExitCode,
        IndentListItem,
        IndentListItemOrInsertTab,
        OutdentListItem,
        ToggleList(builtin::BULLET_ITEM.into()),
        WrapInContainer {
            name: builtin::BLOCKQUOTE.into(),
            attrs: BTreeMap::new(),
        },
        SetContainerAttrs {
            container: ContainerId::from_parts("box", "1"),
            attrs: BTreeMap::new(),
        },
        MoveNode {
            node: NodeRef::block(markers[blocks - 1]),
            to: Boundary::new(0, 0),
        },
        MoveNodes {
            nodes: vec![NodeRef::block(markers[0])],
            to: Boundary::new(blocks, 0),
        },
        Annotate {
            range: Some(Range::new(2, 4)),
            annotation: Annotation::new("note", Payload::new()),
        },
        RemoveAnnotation(InstanceId::new("note")),
        InsertAtom {
            family: "cite".into(),
            meta: Payload::new(),
        },
        RemoveAtom(InstanceId::new("cite")),
        RepairInline {
            id: InstanceId::new("span"),
            how: InlineRepair::Unwrap,
        },
        InsertTable {
            rows: 2,
            cols: 2,
            header_row: false,
        },
        AddRowBefore,
        AddRowAfter,
        AddColumnBefore,
        AddColumnAfter,
        DeleteRow,
        DeleteColumn,
        DeleteTable,
        MergeCells,
        SplitCell,
        ToggleHeaderRow,
        ToggleHeaderColumn,
        ToggleHeaderCell,
        SetCellAttr {
            key: proseframe::model::tables::HEADER_ATTR.into(),
            value: AttrValue::Bool(true),
        },
        Custom {
            name: WRITE.into(),
            args: CommandArgs::new(),
        },
        Custom {
            name: MOVE.into(),
            args: CommandArgs::new(),
        },
    ];
    for axis in [Axis::Horizontal, Axis::Vertical] {
        for direction in [Direction::Backward, Direction::Forward] {
            for end_of_textblock in [false, true] {
                out.push(TableArrow {
                    axis,
                    direction,
                    extend: false,
                    end_of_textblock,
                });
                out.push(GapArrow {
                    axis,
                    direction,
                    extend: false,
                    end_of_textblock,
                });
                out.push(CaptureArrow {
                    axis,
                    direction,
                    extend: false,
                    end_of_textblock,
                });
            }
        }
    }
    for unit in [
        MoveUnit::Grapheme,
        MoveUnit::Word,
        MoveUnit::BlockBoundary,
        MoveUnit::DocumentBoundary,
    ] {
        for direction in [Direction::Backward, Direction::Forward] {
            for extend in [false, true] {
                out.push(MoveBy {
                    unit,
                    direction,
                    extend,
                });
            }
        }
    }
    out.extend(markers.iter().map(|&pos| SelectNode { pos, level: None }));
    out.extend([
        Placed(At::MoveTo {
            place: doc.place_at(3),
            extend: false,
        }),
        Placed(At::SelectUnit {
            place: doc.place_at(3),
            unit: TextUnit::Word,
        }),
        Placed(At::DeleteVisibleText(doc.range_at(Range::new(2, 4)))),
    ]);
    out.extend(markers.iter().map(|&pos| {
        Placed(At::SelectNode {
            place: doc.place_at(pos + 1),
            level: None,
        })
    }));
    out.extend((0..=blocks).map(|boundary| ClickGap { boundary }));
    out.extend(markers.windows(2).map(|pair| SelectCells {
        anchor: pair[0] + 1,
        head: pair[1] + 1,
    }));
    out
}

fn variant(command: &Command) -> String {
    format!("{command:?}")
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

fn declared_variants() -> BTreeSet<String> {
    let source = include_str!("../../src/engine/command.rs");
    let body = &source[source.find("pub enum Command {").expect("the enum")..];
    let body = &body[..body.find("\n}\n").expect("its end")];
    body.lines()
        .filter_map(|line| line.strip_prefix("    "))
        .filter(|line| line.starts_with(|c: char| c.is_ascii_uppercase()))
        .map(|line| {
            line.chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect()
        })
        .collect()
}

fn retarget(from: &Editor, to: &Editor, command: &Command) -> Command {
    let Command::Placed(placed) = command else {
        return command.clone();
    };
    let (a, b) = (from.document(), to.document());
    let place = |p: &proseframe::model::Place| b.place_at(a.position_of(p).unwrap());
    Command::Placed(match placed {
        At::MoveTo { place: p, extend } => At::MoveTo {
            place: place(p),
            extend: *extend,
        },
        At::SelectUnit { place: p, unit } => At::SelectUnit {
            place: place(p),
            unit: *unit,
        },
        At::SelectNode { place: p, level } => At::SelectNode {
            place: place(p),
            level: *level,
        },
        At::DeleteVisibleText(r) => At::DeleteVisibleText(b.range_at(Range::new(
            a.position_of(r.start()).unwrap(),
            a.position_of(r.end()).unwrap(),
        ))),
        other => other.clone(),
    })
}

fn run(ed: &mut Editor, command: &Command) -> Outcome {
    ed.execute(command.clone())
        .unwrap_or_else(|e| Outcome::Rejected(Rejection::Plugin(format!("failed: {e}"))))
}

#[derive(Default)]
struct Seen {
    applied_without_writing: bool,
    wrote: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Arrows,
    Tables,
    Selections,
    Placed,
    MoveBy,
    Moves,
    Blocks,
    TextAndTheRest,
}

fn family(variant: &str) -> Family {
    const TABLE_WORDS: [&str; 5] = ["Table", "Row", "Column", "Cell", "Header"];
    const MOVES: [&str; 5] = ["MoveTo", "MoveToEnd", "ClickGap", "ExitInline", "Copy"];
    const BLOCKS: [&str; 19] = [
        "InsertHorizontalRule",
        "SplitBlock",
        "SetBlockType",
        "ToggleBlockType",
        "Lift",
        "JoinUp",
        "JoinDown",
        "ExitCode",
        "IndentListItem",
        "IndentListItemOrInsertTab",
        "OutdentListItem",
        "ToggleList",
        "WrapInContainer",
        "SetContainerAttrs",
        "MoveNode",
        "MoveNodes",
        "SetListNumbering",
        "SetListMarker",
        "SetTextDirection",
    ];
    if variant.ends_with("Arrow") {
        Family::Arrows
    } else if TABLE_WORDS.iter().any(|word| variant.contains(word)) {
        Family::Tables
    } else if variant.starts_with("Select") {
        Family::Selections
    } else if variant == "Placed" {
        Family::Placed
    } else if variant == "MoveBy" {
        Family::MoveBy
    } else if MOVES.contains(&variant) {
        Family::Moves
    } else if BLOCKS.contains(&variant) {
        Family::Blocks
    } else {
        Family::TextAndTheRest
    }
}

fn every_command_of(family_run: Family) {
    let mut seen: BTreeMap<(String, String), (Effect, Seen)> = BTreeMap::new();
    let mut failures = Vec::new();
    let fixtures = fixtures();
    for (name, built) in &fixtures {
        let mut composing = ready(built, &[]);
        composing.set_access(Access::ReadOnly).unwrap();
        assert_eq!(
            composing.begin_composition().unwrap(),
            Outcome::Rejected(Rejection::ReadOnly),
            "{name}: a read-only document takes no composition"
        );
        for steps in states(built) {
            let mut refusing = ready(built, &steps);
            refusing.set_access(Access::ReadOnly).unwrap();
            let start = refusing.selection();
            for command in every_command(&refusing)
                .into_iter()
                .filter(|command| family(&variant(command)) == family_run)
            {
                let effect = refusing.effect(&command);
                let mut writable = ready(built, &steps);
                let there = retarget(&refusing, &writable, &command);
                let ran = run(&mut writable, &there);
                let wrote = ran.document_changed();
                let (_, entry) = seen
                    .entry((variant(&command), format!("{effect:?}")))
                    .or_insert_with(|| (effect, Seen::default()));
                entry.wrote |= wrote;
                entry.applied_without_writing |= ran.is_applied() && !wrote;
                if ran.rejection() == Some(&Rejection::NotAMove) {
                    failures.push(format!("{name} {steps:?} {command:?} wrote as a move"));
                }

                let mut read_only =
                    if effect.may_write() && !matches!(effect, Effect::MovesOrWrites(_)) {
                        None
                    } else {
                        let mut ed = ready(built, &steps);
                        ed.set_access(Access::ReadOnly).unwrap();
                        Some(ed)
                    };
                let here = match &read_only {
                    Some(other) => retarget(&refusing, other, &command),
                    None => command.clone(),
                };
                let ed = read_only.as_mut().unwrap_or(&mut refusing);
                let version = ed.document_mut().version();
                let can = ed.can(&here);
                let outcome = run(ed, &here);
                let moves_here = match effect {
                    Effect::Moves => ran.is_applied(),
                    Effect::MovesOrWrites(_) => ran.is_applied() && !wrote,
                    _ => false,
                };
                if outcome.is_applied() != moves_here {
                    failures.push(format!(
                        "{name} {steps:?} {command:?}: read-only answered {outcome:?}, writable {ran:?}"
                    ));
                } else if moves_here && ed.selection() != writable.selection() {
                    failures.push(format!(
                        "{name} {steps:?} {command:?}: read-only moved elsewhere"
                    ));
                }
                if can != outcome.is_applied() {
                    failures.push(format!(
                        "{name} {steps:?} {command:?}: read-only can said {can}, execute {outcome:?}"
                    ));
                }
                if ed.document_mut().version() != version {
                    failures.push(format!("{name} {steps:?} {command:?}: read-only wrote"));
                }
            }
            assert_eq!(
                refusing.selection(),
                start,
                "{name} {steps:?}: a refusal moved"
            );
        }
    }
    for ((variant, _), (effect, seen)) in &seen {
        let wrong = match effect {
            Effect::Moves => seen.wrote || !seen.applied_without_writing,
            Effect::MovesOrWrites(_) => !seen.wrote || !seen.applied_without_writing,
            Effect::History => !seen.wrote,
            _ => !seen.wrote,
        };
        let wrong = if NEEDS_THE_APPS_SCHEMA.contains(&variant.as_str()) {
            seen.wrote || seen.applied_without_writing
        } else {
            wrong
        };
        if wrong {
            failures.push(format!(
                "{variant} is {effect:?}, and wrote: {}, moved without writing: {}",
                seen.wrote, seen.applied_without_writing
            ));
        }
    }
    let covered: BTreeSet<String> = seen.keys().map(|(variant, _)| variant.clone()).collect();
    let declared: BTreeSet<String> = declared_variants()
        .into_iter()
        .filter(|variant| family(variant) == family_run)
        .collect();
    assert_eq!(covered, declared, "every variant is run");
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}

mod every_command_does_what_its_effect_says_and_a_read_only_document_runs_only_its_moves {
    use super::*;

    #[test]
    fn arrows() {
        every_command_of(Family::Arrows);
    }

    #[test]
    fn tables() {
        every_command_of(Family::Tables);
    }

    #[test]
    fn selections() {
        every_command_of(Family::Selections);
    }

    #[test]
    fn placed() {
        every_command_of(Family::Placed);
    }

    #[test]
    fn move_by() {
        every_command_of(Family::MoveBy);
    }

    #[test]
    fn moves() {
        every_command_of(Family::Moves);
    }

    #[test]
    fn blocks() {
        every_command_of(Family::Blocks);
    }

    #[test]
    fn text_and_the_rest() {
        every_command_of(Family::TextAndTheRest);
    }
}

#[test]
fn a_move_that_writes_is_rolled_back_and_refused() {
    let built = doc!(p!("one"));
    let mut ed = editor(&built, &select(2, 2));
    ed.register_command_with_effect("effects.sneaky", Effect::Moves, |ed, _| {
        ed.document_mut().insert(1, "x")?;
        ed.set_selection(Selection::caret(1))?;
        Ok(CommandStep::done())
    })
    .unwrap();
    let outcome = ed
        .execute(Command::Custom {
            name: "effects.sneaky".into(),
            args: CommandArgs::new(),
        })
        .unwrap();
    assert_eq!(outcome, Outcome::Rejected(Rejection::NotAMove));
    assert_eq!(ed.document().block_text(0).as_deref(), Some("one"));
    assert_eq!(ed.selection(), Selection::caret(2));
    assert!(!ed.document().can_undo());
}

struct MovesOnly;

impl Plugin for MovesOnly {
    fn allows(&self, request: &Request<'_>, doc: &Read<'_>) -> Result<(), Rejection> {
        if request.would_write(doc) {
            return Err(Rejection::Plugin("moving only".into()));
        }
        Ok(())
    }
}

static MOVES_ONLY: PluginKey<MovesOnly> = PluginKey::new("effects.moves-only");

#[test]
fn a_plugin_can_hold_a_command_to_moving() {
    let built = doc!(p!("ab", code!("c")), p!("next"));
    let mut ed = editor(&built, &[]);
    ed.install(&MOVES_ONLY, MovesOnly).unwrap();
    let end = ed.document().block(0).unwrap().text_range().end;
    ed.set_selection(Selection::caret(end - 1)).unwrap();
    let version = ed.document_mut().version();
    let step = Command::MoveBy {
        unit: MoveUnit::Grapheme,
        direction: Direction::Forward,
        extend: false,
    };
    assert!(
        ed.execute(step.clone()).unwrap().is_applied(),
        "a step moves"
    );
    assert_eq!(ed.selection(), Selection::caret(end));
    assert_eq!(
        ed.execute(step).unwrap(),
        Outcome::Rejected(Rejection::Plugin("moving only".into())),
        "a step out of the code mark would type a space"
    );
    assert_eq!(
        ed.execute(Command::InsertText("x".into())).unwrap(),
        Outcome::Rejected(Rejection::Plugin("moving only".into()))
    );
    assert_eq!(ed.document_mut().version(), version);
    assert_eq!(ed.selection(), Selection::caret(end));
}
