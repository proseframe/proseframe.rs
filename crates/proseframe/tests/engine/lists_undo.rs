use crate::harness;
use harness::*;

use proseframe::engine::{Command, Editor, Selection};
use proseframe::model::Block;
use proseframe::model::Span;

const DOCUMENTS: [&str; 6] = [
    r#"doc(p("pp"), ul(li(p("aa"), ul(li(p("bb")), li(p("cc")), li(p("dd")))), li(p("ee"), ul(li(p("ff")))), li(p("gg"))), p("qq"))"#,
    r#"doc(p("pp"), ol(li(p("aa"), ol(li(p("bb")), li(p("cc")), li(p("dd")))), li(p("ee"), ol(li(p("ff")))), li(p("gg"))), p("qq"))"#,
    r#"doc(p("pp"), ul(li(p("aa"), ol(li(p("bb")), li(p("cc")), li(p("dd")))), li(p("ee"), ol(li(p("ff")))), li(p("gg"))), p("qq"))"#,
    r#"doc(p("pp"), ul(li(p("aa"), ul(li(p("bb"), ul(li(p("cc")), li(p("dd")), li(p("ee")))), li(p("ff"), ul(li(p("gg")))), li(p("hh")))), li(p("ii"), ul(li(p("jj")))), li(p("kk"))), p("qq"))"#,
    r#"doc(p("pp"), ol(li(p("aa"), ol(li(p("bb"), ol(li(p("cc")), li(p("dd")), li(p("ee")))), li(p("ff"), ol(li(p("gg")))), li(p("hh")))), li(p("ii"), ol(li(p("jj")))), li(p("kk"))), p("qq"))"#,
    r#"doc(p("pp"), ul(li(p("aa"), ol(li(p("bb"), ul(li(p("cc")), li(p("dd")), li(p("ee")))), li(p("ff"), ul(li(p("gg")))), li(p("hh")))), li(p("ii"), ol(li(p("jj")))), li(p("kk"))), p("qq"))"#,
];

const KEYS: [&str; 8] = [
    "backspace",
    "delete",
    "enter",
    "tab",
    "shift-tab",
    "mod-shift-8",
    "mod-shift-7",
    "mod-shift-9",
];

type Shape = Vec<(Block, Vec<Span>)>;

fn shape(ed: &Editor) -> Shape {
    let doc = ed.document();
    doc.blocks()
        .map(|b| {
            let runs = doc.block_runs(b.index).unwrap_or_default();
            (b.block, runs.iter().cloned().map(Span::Text).collect())
        })
        .collect()
}

fn well_formed(ed: &Editor, when: &str) {
    let found: Vec<String> = ed
        .document()
        .validate()
        .iter()
        .map(|m| m.to_string())
        .collect();
    assert!(
        found.is_empty(),
        "{when}: {found:?}\n  {}",
        render(ed.document(), Some(ed.selection()))
    );
}

fn act_and_undo(ed: &mut Editor, act: &Act, what: &str) -> bool {
    let start = shape(ed);
    let selection = ed.selection();
    ed.document_mut().close_history();
    let depth = ed.document().undo_depth();
    let shown = render(ed.document(), Some(selection.clone()));
    match act {
        Act::Key(k) => {
            let stroke =
                proseframe::engine::Keystroke::parse_for(k, proseframe::engine::Platform::Mac)
                    .expect("a keystroke");
            ed.handle_key(&stroke).expect("no error");
        }
        Act::Command(c) => {
            ed.execute(c.clone()).expect("no error");
        }
        Act::Seq(_) | Act::Clock(_) | Act::Remote(_) => unreachable!(),
    }
    let what = format!("{what} on {shown}");
    well_formed(ed, &format!("after {what}"));
    let after = shape(ed);
    let recorded = ed.document().undo_depth() - depth;
    assert!(recorded <= 1, "{what} recorded {recorded} undo entries");
    assert_eq!(
        recorded == 1,
        after != start,
        "{what}: an entry, and only then, for a change"
    );
    if recorded == 0 {
        return false;
    }
    ed.execute(Command::Undo).expect("undo");
    well_formed(ed, &format!("after undoing {what}"));
    assert_eq!(shape(ed), start, "undoing {what} gives the start back");
    assert_eq!(
        ed.selection(),
        selection,
        "undoing {what} gives the selection back"
    );
    ed.execute(Command::Redo).expect("redo");
    well_formed(ed, &format!("after redoing {what}"));
    assert_eq!(shape(ed), after, "redoing {what} gives the result back");
    ed.execute(Command::Undo).expect("undo");
    true
}

fn editor(notation: &str) -> Editor {
    let ed = editor_for(&Built::from_notation(notation));
    well_formed(&ed, "the start document");
    ed
}

fn every_key_at_every_caret_of(notation: &str) {
    let mut changed = 0;
    let blocks = editor(notation).document().block_count();
    for emptied in std::iter::once(None).chain((0..blocks).map(Some)) {
        let mut ed = editor(notation);
        if let Some(b) = emptied {
            let text = ed.document().block(b).unwrap().text_range();
            ed.set_selection(Selection::new(text.start, text.end))
                .unwrap();
            ed.execute(Command::DeleteBackward(
                proseframe::engine::Granularity::Grapheme,
            ))
            .unwrap();
        }
        for caret in 1..=ed.document().len() {
            for k in KEYS {
                ed.set_selection(Selection::caret(caret)).unwrap();
                changed += usize::from(act_and_undo(&mut ed, &key(k), k));
            }
        }
    }
    assert!(
        changed > 5000 / DOCUMENTS.len(),
        "only {changed} keys changed anything"
    );
}

mod every_key_at_every_caret_is_one_undoable_well_formed_step {
    use super::*;

    #[test]
    fn in_bullets_nested_once() {
        every_key_at_every_caret_of(DOCUMENTS[0]);
    }

    #[test]
    fn in_numbers_nested_once() {
        every_key_at_every_caret_of(DOCUMENTS[1]);
    }

    #[test]
    fn in_numbers_nested_once_in_bullets() {
        every_key_at_every_caret_of(DOCUMENTS[2]);
    }

    #[test]
    fn in_bullets_nested_twice() {
        every_key_at_every_caret_of(DOCUMENTS[3]);
    }

    #[test]
    fn in_numbers_nested_twice() {
        every_key_at_every_caret_of(DOCUMENTS[4]);
    }

    #[test]
    fn in_bullets_and_numbers_nested_twice() {
        every_key_at_every_caret_of(DOCUMENTS[5]);
    }
}

#[test]
fn replacing_a_range_into_a_nested_item_keeps_its_sublist_owned() {
    let notation = r#"doc(ul(li(p("one"), p("one ")), li(p("two"), ul(li(p("three"), ol(li(p("four"))))))), p("after"))"#;
    let acts: [(&str, Act); 6] = [
        ("typing x", Command::InsertText("x".into()).into()),
        ("backspace", key("backspace")),
        ("delete", key("delete")),
        ("cut", Command::Cut.into()),
        ("enter", key("enter")),
        (
            "a plain paste",
            Command::Paste(proseframe::engine::ClipboardPayload::plain("p")).into(),
        ),
    ];
    for (name, act) in &acts {
        let mut ed = editor(notation);
        ed.set_selection(Selection::new(9, 14)).unwrap();
        assert!(
            act_and_undo(&mut ed, act, &format!("{name} over 9..14")),
            "{name} changed nothing"
        );
    }
}

#[test]
fn a_rule_inserted_at_the_start_of_a_list_item_splits_the_item() {
    let cases: [(Built, &str); 6] = [
        (
            doc!(ul!(li!(p!("<a>before"))), p!("after")),
            r#"doc(ul(li(p(), hr, p("<a>before"))), p("after"))"#,
        ),
        (
            doc!(p!("x"), ul!(li!(p!("<a>a")), li!(p!("b")))),
            r#"doc(p("x"), ul(li(p(), hr, p("<a>a")), li(p("b"))))"#,
        ),
        (
            doc!(p!("x"), ul!(li!(p!("a")), li!(p!("<a>b")))),
            r#"doc(p("x"), ul(li(p("a")), li(p(), hr, p("<a>b"))))"#,
        ),
        (
            doc!(ul!(li!(p!("a"), ul!(li!(p!("<a>n")))))),
            r#"doc(ul(li(p("a"), ul(li(p(), hr, p("<a>n"))))))"#,
        ),
        (
            doc!(blockquote!(ul!(li!(p!("<a>q"))))),
            r#"doc(blockquote(ul(li(p(), hr, p("<a>q")))))"#,
        ),
        (
            doc!(
                table!(tr!(td!(ul!(li!(p!("<a>c")))), td!(p!("d")))),
                p!("z")
            ),
            r#"doc(table(tr(td(ul(li(p(), hr, p("<a>c")))), td(p("d")))), p("z"))"#,
        ),
    ];
    let rule = Act::from(Command::InsertHorizontalRule);
    for (start, expected) in cases {
        let mut ed = editor_for(&start);
        let what = render(ed.document(), Some(ed.selection()));
        assert!(
            act_and_undo(&mut ed, &rule, &what),
            "{what}: nothing changed"
        );
        perform(&mut ed, &rule).unwrap();
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            expected,
            "{what}"
        );
    }
}

#[test]
fn a_rule_inserted_where_nothing_follows_it_in_its_parent_gets_a_paragraph_after_it() {
    let cases: [(Built, &str); 11] = [
        (
            doc!(ul!(li!(p!("<a>")), li!(p!("dos")))),
            r#"doc(ul(li(p(), hr, p("<a>")), li(p("dos"))))"#,
        ),
        (
            doc!(ul!(li!(p!("uno")), li!(p!("<a>")))),
            r#"doc(ul(li(p("uno")), li(p(), hr, p("<a>"))))"#,
        ),
        (
            doc!(ul!(li!(p!("uno<a>")), li!(p!("dos")))),
            r#"doc(ul(li(p("uno"), hr, p("<a>")), li(p("dos"))))"#,
        ),
        (
            doc!(ul!(li!(p!("uno")), li!(p!("dos<a>")))),
            r#"doc(ul(li(p("uno")), li(p("dos"), hr, p("<a>"))))"#,
        ),
        (
            doc!(ul!(li!(p!("uno"), p!("<a>")))),
            r#"doc(ul(li(p("uno"), hr, p("<a>"))))"#,
        ),
        (
            doc!(ul!(li!(p!("uno"), p!("<a>dos")))),
            r#"doc(ul(li(p("uno"), hr, p("<a>dos"))))"#,
        ),
        (
            doc!(blockquote!(p!("quote<a>")), p!("after")),
            r#"doc(blockquote(p("quote"), hr, p("<a>")), p("after"))"#,
        ),
        (
            doc!(blockquote!(p!("<a>"))),
            r#"doc(blockquote(hr, p("<a>")))"#,
        ),
        (
            doc!(p!("abcd<a>"), p!("next")),
            r#"doc(p("abcd"), hr, p("<a>next"))"#,
        ),
        (
            doc!(table!(tr!(td!(p!("c<a>")), td!(p!("d")))), p!("z")),
            r#"doc(table(tr(td(p("c"), hr, p("<a>")), td(p("d")))), p("z"))"#,
        ),
        (
            doc!(table!(tr!(td!(p!("<a>")), td!(p!("d")))), p!("z")),
            r#"doc(table(tr(td(hr, p("<a>")), td(p("d")))), p("z"))"#,
        ),
    ];
    let rule = Act::from(Command::InsertHorizontalRule);
    for (start, expected) in cases {
        let mut ed = editor_for(&start);
        let what = render(ed.document(), Some(ed.selection()));
        assert!(
            act_and_undo(&mut ed, &rule, &what),
            "{what}: nothing changed"
        );
        perform(&mut ed, &rule).unwrap();
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            expected,
            "{what}"
        );
    }
}

#[test]
fn a_table_inserted_at_the_start_of_a_lists_first_item_goes_in_front_of_the_list() {
    let table = || table!(tr!(td!(p!("<a>")), td!(p!())));
    let cases: [(Built, Built); 4] = [
        (
            doc!(ul!(li!(p!("<a>uno")), li!(p!("dos")))),
            doc!(table(), ul!(li!(p!("uno")), li!(p!("dos")))),
        ),
        (
            doc!(ul!(li!(p!("uno"), ul!(li!(p!("<a>sub")))))),
            doc!(ul!(li!(p!("uno"), table(), ul!(li!(p!("sub")))))),
        ),
        (
            doc!(ul!(li!(p!("uno")), li!(p!("<a>dos")))),
            doc!(ul!(li!(p!("uno")), li!(p!(), table(), p!("dos")))),
        ),
        (
            doc!(ul!(li!(p!("uno"), p!("<a>dos")))),
            doc!(ul!(li!(p!("uno"), table(), p!("dos")))),
        ),
    ];
    let insert = Act::from(Command::InsertTable {
        rows: 1,
        cols: 2,
        header_row: false,
    });
    for (start, expected) in cases {
        let mut ed = editor_for(&start);
        let what = render(ed.document(), Some(ed.selection()));
        assert!(
            act_and_undo(&mut ed, &insert, &what),
            "{what}: nothing changed"
        );
        perform(&mut ed, &insert).unwrap();
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            render(&expected.document(), Some(expected.selection())),
            "{what}"
        );
    }
}

#[test]
fn every_range_deleted_typed_over_or_split_is_one_undoable_well_formed_step() {
    let acts: [(&str, Act); 3] = [
        ("backspace", key("backspace")),
        ("typing x", Command::InsertText("x".into()).into()),
        ("enter", key("enter")),
    ];
    for notation in DOCUMENTS {
        let mut ed = editor(notation);
        let len = ed.document().len();
        for from in (1..=len).step_by(3) {
            for to in (from + 1..=len).step_by(3) {
                for (name, act) in &acts {
                    ed.set_selection(Selection::new(from, to)).unwrap();
                    act_and_undo(&mut ed, act, &format!("{name} over {from}..{to}"));
                }
            }
        }
    }
}
