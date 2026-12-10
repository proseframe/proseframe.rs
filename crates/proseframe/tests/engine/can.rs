use crate::harness;
use harness::*;

use std::collections::BTreeSet;

use proseframe::engine::{Command, Editor, Outcome, Platform, Selection, SurfaceConfig, TextUnit};
use proseframe::model::testing;
use proseframe::model::{Alignment, Block, Document, ListMarker, ListNumbering, Mark, builtin};
use proseframe::model::{AttrValue, Range};

#[derive(Clone, Debug)]
pub(super) enum Step {
    Cmd(Command),
    Compose(&'static str),
}

pub(super) fn documents() -> Vec<(&'static str, Built)> {
    vec![
        (
            "mixed",
            doc!(
                p!("plain ", strong!("bold"), " end", br!(), "x"),
                h2!("heading"),
                blockquote!(p!("quoted"), p!("more")),
                ul!(li!(p!("one")), li!(p!("two"), ul!(li!(p!("three"))))),
                ol!(li!(p!("first"))),
                pre!("code"),
                hr!(),
                p!("tail ", a!("link"), " ", em!("it"), code!("c"))
            ),
        ),
        (
            "table",
            doc!(
                p!("before"),
                table!(
                    tr!(td!(p!("a")), td!(p!("b")), td!(p!("c"))),
                    tr!(td!({colspan: 2}, p!("d")), td!(p!("e")))
                ),
                p!("after")
            ),
        ),
    ]
}

fn fresh(built: &Built) -> Editor {
    if !testing::capabilities().persist {
        let schema = built.schema();
        let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
        config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
        let doc = testing::reload_with_schema(&mut built.document(), schema);
        return Editor::with_document(doc, config);
    }
    thread_local! {
        static SAVED: std::cell::RefCell<Vec<(usize, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let key = built as *const Built as usize;
    let bytes = SAVED.with(|saved| {
        let mut saved = saved.borrow_mut();
        if let Some((_, b)) = saved.iter().find(|(k, _)| *k == key) {
            return b.clone();
        }
        let b = built.document().save().unwrap();
        saved.push((key, b.clone()));
        b
    });
    let schema = built.schema();
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
    let doc = testing::reload(&bytes, schema).expect("load");
    Editor::with_document(doc, config)
}

pub(super) fn editor(built: &Built, steps: &[Step]) -> Editor {
    let mut ed = fresh(built);
    for step in steps {
        match step {
            Step::Cmd(cmd) => {
                let _ = ed.execute(cmd.clone()).expect("a setup step runs");
            }
            Step::Compose(text) => {
                ed.begin_composition().expect("composition");
                ed.update_composition(text, text.chars().count())
                    .expect("composition text");
            }
        }
    }
    ed
}

pub(super) fn select(anchor: usize, head: usize) -> Vec<Step> {
    vec![
        Step::Cmd(Command::MoveTo {
            pos: anchor,
            extend: false,
        }),
        Step::Cmd(Command::MoveTo {
            pos: head,
            extend: true,
        }),
    ]
}

fn states(len: usize, blocks: usize) -> Vec<Vec<Step>> {
    let mut out = Vec::new();
    for pos in 1..=len {
        out.push(select(pos, pos));
    }
    for a in (1..=len).step_by(4) {
        for b in (a + 1..=len).step_by(6) {
            out.push(select(a, b));
            out.push(select(b, a));
        }
    }
    for pos in 0..len {
        out.push(vec![Step::Cmd(Command::SelectNode { pos, level: None })]);
    }
    for boundary in 0..=blocks {
        out.push(vec![Step::Cmd(Command::ClickGap { boundary })]);
    }
    for a in (1..=len).step_by(3) {
        for b in (1..=len).step_by(5) {
            out.push(vec![Step::Cmd(Command::SelectCells { anchor: a, head: b })]);
        }
    }
    out.push(vec![Step::Cmd(Command::SelectAll)]);
    for pos in (1..=len).step_by(5) {
        let mut s = select(pos, pos);
        s.push(Step::Cmd(Command::ToggleFormat(Mark::flag(builtin::BOLD))));
        out.push(s);
    }
    out.push(vec![Step::Cmd(Command::SelectUnit {
        pos: 3,
        unit: TextUnit::Word,
    })]);
    out.push({
        let mut s = select(3, 3);
        s.push(Step::Compose("ni"));
        s
    });
    out.push({
        let mut s = select(2, 2);
        s.push(Step::Cmd(Command::InsertText("z".into())));
        s
    });
    out.push({
        let mut s = select(2, 2);
        s.push(Step::Cmd(Command::InsertText("z".into())));
        s.push(Step::Cmd(Command::Undo));
        s
    });
    out
}

fn distinct_states(built: &Built) -> Vec<(Vec<Step>, Editor)> {
    let probe = editor_for(built);
    let (len, blocks) = (probe.document().len(), probe.document().blocks().count());
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for steps in states(len, blocks) {
        let ed = editor(built, &steps);
        let key = format!(
            "{:?} {:?} {:?} {} {}",
            ed.selection(),
            ed.stored_marks(),
            ed.composition_range(),
            ed.document().undo_depth(),
            ed.document().redo_depth(),
        );
        if seen.insert(key) {
            out.push((steps, ed));
        }
    }
    out
}

fn commands() -> Vec<Command> {
    let heading2 = Block::new(builtin::HEADING).with_attr("level", 2i64);
    let quote = Block::new(builtin::PARAGRAPH).with_parents(vec![builtin::BLOCKQUOTE.to_owned()]);
    vec![
        Command::ToggleFormat(Mark::flag(builtin::BOLD)),
        Command::ToggleFormat(Mark::flag(builtin::ITALIC)),
        Command::ToggleFormat(Mark::flag(builtin::CODE)),
        Command::ToggleFormat(Mark::with_attr(builtin::LINK, "href", "https://x.test")),
        Command::ToggleFormat(Mark::with_attr(builtin::LINK, "href", "javascript:x()")),
        Command::ToggleFormat(Mark::flag("no-such-mark")),
        Command::ClearFormatting,
        Command::SetAlignment(Alignment::Center),
        Command::SetAlignment(Alignment::Start),
        Command::SetListNumbering(ListNumbering::Continue),
        Command::SetListNumbering(ListNumbering::Counted),
        Command::SetListMarker(Some(ListMarker::Square)),
        Command::SetListMarker(None),
        Command::SetLink {
            href: "https://x.test".into(),
        },
        Command::SetLink {
            href: String::new(),
        },
        Command::SetLink {
            href: "javascript:x()".into(),
        },
        Command::UnsetLink,
        Command::ToggleLink {
            href: String::new(),
        },
        Command::ToggleLink {
            href: "https://x.test".into(),
        },
        Command::ToggleLink {
            href: "data:text/html,x".into(),
        },
        Command::SetBlockType(Block::new(builtin::HEADING).with_attr("level", 1i64)),
        Command::SetBlockType(Block::new("no-such-block")),
        Command::ToggleBlockType(heading2),
        Command::ToggleBlockType(Block::new(builtin::PARAGRAPH)),
        Command::ToggleBlockType(Block::new(builtin::CODE_BLOCK)),
        Command::ToggleBlockType(quote),
        Command::ToggleBlockType(Block::new(builtin::BULLET_ITEM)),
        Command::ToggleList(builtin::BULLET_ITEM.into()),
        Command::ToggleList(builtin::ORDERED_ITEM.into()),
        Command::IndentListItem,
        Command::OutdentListItem,
        Command::Lift,
        Command::Undo,
        Command::Redo,
        Command::InsertTable {
            rows: 2,
            cols: 2,
            header_row: true,
        },
        Command::InsertTable {
            rows: 0,
            cols: 2,
            header_row: false,
        },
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
        Command::SetCellAttr {
            key: "colspan".into(),
            value: AttrValue::Int(1),
        },
        Command::InsertHorizontalRule,
        Command::JoinUp,
        Command::JoinDown,
        Command::SelectParentBlock,
        Command::TransformCase(proseframe::engine::Case::Upper),
        Command::DeleteBackward(proseframe::engine::Granularity::Grapheme),
        Command::Cut,
    ]
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    bytes: Vec<u8>,
    undo: usize,
    redo: usize,
    selection: Selection,
    stored: Option<BTreeSet<Mark>>,
    composition: Option<Range>,
}

fn state(doc: &mut Document) -> Vec<u8> {
    match doc.save() {
        Ok(bytes) => bytes,
        Err(_) => format!("{:?} {:?}", doc.version(), doc.spans()).into_bytes(),
    }
}

fn snapshot(ed: &mut Editor) -> Snapshot {
    Snapshot {
        undo: ed.document().undo_depth(),
        redo: ed.document().redo_depth(),
        selection: ed.selection(),
        stored: ed.stored_marks().cloned(),
        composition: ed.composition_range(),
        bytes: state(ed.document_mut()),
    }
}

#[test]
fn can_and_do_cannot_drift() {
    let commands = commands();
    let mut failures = Vec::new();
    let mut asked = 0;
    let documents = documents();
    for (name, built) in &documents {
        for (steps, mut ed) in distinct_states(built) {
            let before = snapshot(&mut ed);
            for cmd in &commands {
                let answer = ed.can(cmd);
                asked += 1;
                let after = snapshot(&mut ed);
                assert_eq!(
                    after, before,
                    "{name} {steps:?}: can({cmd:?}) changed the editor"
                );
                let mut fresh = editor(built, &steps);
                let outcome = fresh.execute(cmd.clone());
                let did = matches!(outcome, Ok(Outcome::Applied(_)));
                if answer != did {
                    failures.push(format!(
                        "{name} {steps:?} {cmd:?}: can said {answer}, execute said {outcome:?}"
                    ));
                }
            }
        }
    }
    assert!(asked > 10_000, "the sweep asked only {asked} questions");
    assert!(
        failures.is_empty(),
        "{} of {asked} answers drifted:\n{}",
        failures.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}

#[test]
fn the_pressed_state_is_what_the_toggle_does() {
    let flags = [builtin::BOLD, builtin::ITALIC, builtin::CODE];
    let mut checked = 0;
    let documents = documents();
    for (name, built) in &documents {
        for (steps, ed) in distinct_states(built) {
            let active = ed.active_marks();
            for mark in &active {
                assert!(
                    ed.is_mark_active(mark),
                    "{name} {steps:?}: {mark:?} is in active_marks but not active"
                );
            }
            for flag in flags {
                let mark = Mark::flag(flag);
                let pressed = ed.is_mark_active(&mark);
                assert_eq!(
                    pressed,
                    active.contains(&mark),
                    "{name} {steps:?}: active_marks and is_mark_active disagree on {flag}"
                );
                let mut fresh = editor(built, &steps);
                if !fresh.can(&Command::ToggleFormat(mark.clone())) {
                    continue;
                }
                let before = state(fresh.document_mut());
                fresh
                    .execute(Command::ToggleFormat(mark.clone()))
                    .expect("toggle");
                let wrote = state(fresh.document_mut()) != before;
                let after = fresh.is_mark_active(&mark);
                if pressed {
                    assert!(
                        !after,
                        "{name} {steps:?}: {flag} showed pressed and the toggle left it on"
                    );
                    checked += 1;
                } else if fresh.selection().is_collapsed() || (wrote && !only_code(&fresh)) {
                    assert!(
                        after,
                        "{name} {steps:?}: {flag} showed unpressed and the toggle left it off"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1_000, "only {checked} toggles checked");
}

fn only_code(ed: &Editor) -> bool {
    let doc = ed.document();
    let r = ed.range();
    (r.start..r.end)
        .filter(|&p| !doc.is_block(p))
        .all(|p| doc.block_at(p).block.type_name == builtin::CODE_BLOCK)
}

fn half_bold(backward: bool) -> Editor {
    let built = doc!(p!("pla<a>in ", strong!("bo<b>ld")));
    let mut ed = editor_for(&built);
    let sel = ed.selection();
    let (from, to) = (sel.from(), sel.to());
    let s = if backward {
        Selection::new(to, from)
    } else {
        Selection::new(from, to)
    };
    ed.set_selection(s).unwrap();
    ed
}

#[test]
fn half_bold_text_is_not_bold_wherever_the_head_is() {
    for backward in [false, true] {
        let mut ed = half_bold(backward);
        let bold = Mark::flag(builtin::BOLD);
        assert!(!ed.is_mark_active(&bold), "backward: {backward}");
        assert!(!ed.active_marks().contains(&bold), "backward: {backward}");
        ed.execute(Command::ToggleFormat(bold.clone())).unwrap();
        assert!(ed.is_mark_active(&bold));
        assert!(ed.active_marks().contains(&bold));
        let range = ed.range();
        assert!(
            (range.start..range.end).all(|p| ed.document().marks_at(p).contains(&bold)),
            "the whole selection is bold now"
        );
        ed.execute(Command::ToggleFormat(bold.clone())).unwrap();
        assert!(!ed.is_mark_active(&bold));
        assert!((range.start..range.end).all(|p| !ed.document().marks_at(p).contains(&bold)));
    }
}

#[test]
fn a_caret_reads_the_stored_marks_then_the_position() {
    let bold = Mark::flag(builtin::BOLD);
    let mut ed = editor_for(&doc!(p!("pl<a>ain ", strong!("bold"))));
    assert!(!ed.is_mark_active(&bold));
    ed.execute(Command::ToggleFormat(bold.clone())).unwrap();
    assert!(ed.is_mark_active(&bold));
    assert_eq!(ed.active_marks(), [bold.clone()].into());
    let mut ed = editor_for(&doc!(p!("plain ", strong!("bo<a>ld"))));
    assert!(ed.is_mark_active(&bold));
    ed.execute(Command::ToggleFormat(bold.clone())).unwrap();
    assert!(!ed.is_mark_active(&bold));
}

#[test]
fn a_mark_query_filters_by_the_attributes_it_names() {
    let ed = editor_for(&doc!(p!(a!({href: "/x"}, "l<a>in<b>k"))));
    assert!(ed.is_mark_active(&Mark::flag(builtin::LINK)), "any link");
    assert!(ed.is_mark_active(&Mark::with_attr(builtin::LINK, "href", "/x")));
    assert!(!ed.is_mark_active(&Mark::with_attr(builtin::LINK, "href", "/y")));
    assert_eq!(
        ed.active_marks(),
        [Mark::with_attr(builtin::LINK, "href", "/x")].into()
    );
}

#[test]
fn text_that_cannot_carry_the_mark_is_not_counted() {
    let bold = Mark::flag(builtin::BOLD);
    let ed = editor_for(&doc!(p!(strong!("b<a>old")), pre!("co<b>de")));
    assert!(ed.is_mark_active(&bold));
    let ed = editor_for(&doc!(p!(strong!("<a>one"), br!(), strong!("two<b>"))));
    assert!(ed.is_mark_active(&bold));
    let ed = editor_for(&doc!(pre!("<a>code<b>")));
    assert!(!ed.is_mark_active(&bold));
}

#[test]
fn block_queries_follow_the_block_toggles() {
    let heading = |level: i64| Block::new(builtin::HEADING).with_attr("level", level);
    let quote = Block::new(builtin::PARAGRAPH).with_parents(vec![builtin::BLOCKQUOTE.to_owned()]);
    let bullet = Block::new(builtin::BULLET_ITEM);
    let ordered = Block::new(builtin::ORDERED_ITEM);

    let ed = editor_for(&doc!(h2!("he<a>ading"), p!("para")));
    assert!(ed.is_block_active(&heading(2)));
    assert!(!ed.is_block_active(&heading(1)));
    assert!(!ed.is_block_active(&Block::new(builtin::PARAGRAPH)));

    let ed = editor_for(&doc!(h2!("he<a>ading"), p!("pa<b>ra")));
    assert!(!ed.is_block_active(&heading(2)));
    assert!(!ed.is_block_active(&Block::new(builtin::PARAGRAPH)));

    let ed = editor_for(&doc!(blockquote!(p!("o<a>ne"), h1!("tw<b>o")), p!("out")));
    assert!(ed.is_block_active(&quote));
    let ed = editor_for(&doc!(blockquote!(p!("o<a>ne")), p!("o<b>ut")));
    assert!(!ed.is_block_active(&quote));

    let ed = editor_for(&doc!(ul!(li!(p!("a"), ol!(li!(p!("b<a>")))))));
    assert!(ed.is_block_active(&bullet));
    assert!(ed.is_block_active(&ordered));
    let ed = editor_for(&doc!(p!("pl<a>ain")));
    assert!(!ed.is_block_active(&bullet));

    for (built, block) in [
        (doc!(h2!("he<a>ading")), heading(2)),
        (doc!(p!("pa<a>ra")), heading(2)),
        (doc!(blockquote!(p!("o<a>ne"))), quote.clone()),
        (doc!(p!("o<a>ne")), quote.clone()),
    ] {
        let mut ed = editor_for(&built);
        let pressed = ed.is_block_active(&block);
        ed.execute(Command::ToggleBlockType(block.clone())).unwrap();
        assert_eq!(ed.is_block_active(&block), !pressed, "{block:?}");
    }
}

#[test]
fn indent_and_outdent_are_grayed_out_where_they_would_do_nothing() {
    let first = editor_for(&doc!(ul!(li!(p!("o<a>ne")), li!(p!("two")))));
    let second = editor_for(&doc!(ul!(li!(p!("one")), li!(p!("t<a>wo")))));
    let nested = editor_for(&doc!(ul!(li!(p!("one"), ul!(li!(p!("t<a>wo")))))));
    let paragraph = editor_for(&doc!(p!("pl<a>ain")));
    assert!(!first.can(&Command::IndentListItem));
    assert!(second.can(&Command::IndentListItem));
    assert!(!nested.can(&Command::IndentListItem));
    assert!(!paragraph.can(&Command::IndentListItem));
    assert!(first.can(&Command::OutdentListItem));
    assert!(nested.can(&Command::OutdentListItem));
    assert!(!paragraph.can(&Command::OutdentListItem));

    let mut first = first;
    assert_eq!(
        first.execute(Command::IndentListItem).unwrap(),
        Outcome::Rejected(proseframe::engine::Rejection::NothingToIndent)
    );
    let mut paragraph = paragraph;
    assert_eq!(
        paragraph.execute(Command::OutdentListItem).unwrap(),
        Outcome::Rejected(proseframe::engine::Rejection::NotAListItem)
    );
    assert!(second.can_without_copy(&Command::IndentListItem));
    assert!(second.can_without_copy(&Command::OutdentListItem));
}

#[test]
fn undo_and_redo_are_grayed_out_with_no_history() {
    let mut ed = editor_for(&doc!(p!("a<a>b")));
    assert!(!ed.can(&Command::Undo));
    assert!(!ed.can(&Command::Redo));
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert!(ed.can(&Command::Undo));
    assert!(!ed.can(&Command::Redo));
    let depth = ed.document().undo_depth();
    for _ in 0..3 {
        assert!(ed.can(&Command::Undo));
        assert!(ed.can(&Command::ToggleFormat(Mark::flag(builtin::BOLD))));
        assert!(ed.can(&Command::InsertHorizontalRule));
    }
    assert_eq!(ed.document().undo_depth(), depth);
    ed.execute(Command::Undo).unwrap();
    assert!(ed.can(&Command::Redo));
}

#[test]
fn a_link_to_a_target_no_link_may_have_is_refused() {
    use proseframe::engine::Rejection;
    let refused = |href: &str| {
        [
            Command::SetLink { href: href.into() },
            Command::ToggleLink { href: href.into() },
            Command::ToggleFormat(Mark::with_attr(builtin::LINK, "href", href)),
        ]
    };
    for built in [
        doc!(p!("<a>click<b> here")),
        doc!(p!(a!({href: "https://a.test"}, "<a>click<b>"), " here")),
    ] {
        for href in [
            "javascript:alert(document.cookie)",
            "JaVaScRiPt:alert(1)",
            "data:text/html,x",
            "vbscript:msgbox(1)",
            "file:///etc/passwd",
        ] {
            for cmd in refused(href) {
                let mut ed = editor_for(&built);
                let before = ed.document().spans();
                assert!(!ed.can(&cmd), "can({cmd:?})");
                let outcome = ed.execute(cmd.clone()).unwrap();
                assert_eq!(
                    outcome.rejection(),
                    Some(&Rejection::LinkTargetNotAllowed),
                    "{cmd:?}"
                );
                assert_eq!(ed.document().spans(), before, "{cmd:?} wrote");
            }
        }
    }
    let mut ed = editor_for(&doc!(p!("<a>click<b> here")));
    for href in ["https://a.test", "mailto:a@b.test", "tel:+1", "/x", "#top"] {
        assert!(ed.can(&Command::SetLink { href: href.into() }), "{href}");
    }
    let outcome = ed
        .execute(Command::SetLink {
            href: "https://a.test".into(),
        })
        .unwrap();
    assert!(outcome.is_applied());
}

#[test]
fn toolbar_commands_are_decided_without_a_copy() {
    let decided = [
        Command::ToggleFormat(Mark::flag(builtin::BOLD)),
        Command::ClearFormatting,
        Command::SetAlignment(Alignment::Justify),
        Command::SetListNumbering(ListNumbering::StartAt(4)),
        Command::SetListMarker(Some(ListMarker::UpperAlpha)),
        Command::SetLink { href: "/x".into() },
        Command::UnsetLink,
        Command::ToggleLink {
            href: String::new(),
        },
        Command::SetBlockType(Block::new(builtin::HEADING).with_attr("level", 1i64)),
        Command::ToggleBlockType(Block::new(builtin::HEADING).with_attr("level", 1i64)),
        Command::ToggleBlockType(Block::new(builtin::CODE_BLOCK)),
        Command::IndentListItem,
        Command::OutdentListItem,
        Command::Lift,
        Command::Undo,
        Command::Redo,
        Command::InsertTable {
            rows: 3,
            cols: 3,
            header_row: true,
        },
        Command::AddRowAfter,
        Command::DeleteRow,
        Command::DeleteTable,
        Command::MergeCells,
        Command::SplitCell,
        Command::ToggleHeaderRow,
        Command::GoToNextCell,
    ];
    for built in [
        doc!(p!("pl<a>ain")),
        doc!(p!("pl<a>ai<b>n"), p!("more")),
        doc!(ul!(li!(p!("one")), li!(p!("t<a>wo")))),
        doc!(p!("x"), table!(tr!(td!(p!("a<a>")), td!(p!("b"))))),
    ] {
        let ed = editor_for(&built);
        for cmd in &decided {
            assert!(ed.can_without_copy(cmd), "{cmd:?} went to the copy");
        }
        assert!(!ed.can_without_copy(&Command::InsertHorizontalRule));
    }
    let ed = editor_for(&doc!(p!("pl<a>ain")));
    assert!(!ed.can_without_copy(&Command::ToggleList(builtin::BULLET_ITEM.into())));
    assert!(ed.can(&Command::ToggleList(builtin::BULLET_ITEM.into())));
    let ed = editor_for(&doc!(ul!(li!(p!("o<a>ne")))));
    assert!(ed.can_without_copy(&Command::ToggleList(builtin::BULLET_ITEM.into())));
}
