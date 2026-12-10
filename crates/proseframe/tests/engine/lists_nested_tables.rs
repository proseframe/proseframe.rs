use crate::harness;
use harness::*;

use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use proseframe::engine::{
    Command, Direction, Editor, Granularity, Keystroke, Outcome, Platform, Rejection,
};
use proseframe::model::builtin;
use proseframe::model::tablemap::Axis;

const DEADLINE: Duration = Duration::from_secs(30);

fn within_deadline<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(DEADLINE) {
        Ok(value) => value,
        Err(RecvTimeoutError::Timeout) => panic!("{what}: no answer within {DEADLINE:?}"),
        Err(RecvTimeoutError::Disconnected) => panic!("{what}: panicked"),
    }
}

fn malformed(ed: &Editor) -> Vec<String> {
    ed.document()
        .validate()
        .iter()
        .map(|m| m.to_string())
        .collect()
}

fn selecting(built: &Built, anchor: usize, head: usize) -> Editor {
    let mut ed = editor_for(built);
    ed.execute(Command::MoveTo {
        pos: anchor,
        extend: false,
    })
    .unwrap();
    ed.execute(Command::MoveTo {
        pos: head,
        extend: true,
    })
    .unwrap();
    ed
}

fn table_in_first_item() -> Built {
    doc!(
        ul!(li!(p!("one"), table!(tr!(td!(p!("a"))))), li!(p!("two"))),
        p!("after")
    )
}

fn table_in_only_item() -> Built {
    doc!(
        ul!(li!(p!("before"), table!(tr!(td!(p!("a")), td!(p!("b")))))),
        p!("after")
    )
}

#[test]
fn lift_from_an_item_paragraph_across_its_nested_table_lifts_both_items() {
    for cmd in [Command::Lift, Command::OutdentListItem] {
        let what = format!("{cmd:?}");
        let (can, out, after, bad) = within_deadline(&what, move || {
            let mut ed = selecting(&table_in_first_item(), 1, 8);
            let can = ed.can(&cmd);
            let out = ed
                .execute(cmd)
                .map(|o| o.is_applied())
                .map_err(|e| e.to_string());
            (can, out, shown(&ed), malformed(&ed))
        });
        assert!(can, "{what}: can");
        assert_eq!(out, Ok(true), "{what}");
        assert_eq!(
            after, r#"doc(p("<a>one"), table(tr(td(p("a")))), p("t<b>wo"), p("after"))"#,
            "{what}"
        );
        assert!(bad.is_empty(), "{what}: {bad:?}");
    }
}

#[test]
fn delete_from_an_item_paragraph_into_its_nested_table_finishes_as_at_the_top_level() {
    for (anchor, head, expected) in [
        (
            7,
            9,
            r#"doc(ul(li(p("before<a>"), table(tr(td(p("b")))))), p("after"))"#,
        ),
        (
            7,
            7,
            r#"doc(ul(li(p("before"), table(tr(td(p("a<anchor>")), td(p("b<head>")))))), p("after"))"#,
        ),
    ] {
        let what = format!("Delete over {anchor}..{head}");
        let (out, after, bad) = within_deadline(&what, move || {
            let mut ed = selecting(&table_in_only_item(), anchor, head);
            let out = ed
                .execute(Command::DeleteForward(Granularity::Grapheme))
                .map(|o| o.is_applied())
                .map_err(|e| e.to_string());
            (out, shown(&ed), malformed(&ed))
        });
        assert_eq!(out, Ok(true), "{what}");
        assert_eq!(after, expected, "{what}");
        assert!(bad.is_empty(), "{what}: {bad:?}");
    }
}

#[test]
fn a_bullet_list_toggled_over_a_paragraph_and_a_table_toggles_off_again() {
    let (first, second, after, bad) = within_deadline("toggle twice", || {
        let start = doc!(
            p!("<a>before"),
            table!(tr!(td!(p!("a")), td!(p!("b<b>")))),
            p!("after")
        );
        let mut ed = editor_for(&start);
        let toggle = || Command::ToggleList(builtin::BULLET_ITEM.into());
        let first = ed
            .execute(toggle())
            .map(|o| o.is_applied())
            .map_err(|e| e.to_string());
        let nested = shown(&ed);
        let second = ed
            .execute(toggle())
            .map(|o| o.is_applied())
            .map_err(|e| e.to_string());
        ((first, nested), second, shown(&ed), malformed(&ed))
    });
    assert_eq!(first.0, Ok(true));
    assert_eq!(
        first.1,
        r#"doc(ul(li(p("<a>before"), table(tr(td(p("a")), td(p("b<b>")))))), p("after"))"#
    );
    assert_eq!(second, Ok(true), "the second press lifts the item again");
    assert_eq!(
        after,
        r#"doc(p("<a>before"), table(tr(td(p("a")), td(p("b<b>")))), p("after"))"#
    );
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn toggle_list_from_an_item_holding_a_table_to_the_paragraph_after_it_keeps_the_document_whole() {
    let (can, out, after, bad) = within_deadline("ToggleList", || {
        let mut ed = selecting(&table_in_only_item(), 1, 14);
        let cmd = Command::ToggleList(builtin::BULLET_ITEM.into());
        let can = ed.can(&cmd);
        let out = ed
            .execute(cmd)
            .map(|o| o.rejection().cloned())
            .map_err(|e| e.to_string());
        (can, out, shown(&ed), malformed(&ed))
    });
    assert_eq!(can, matches!(out, Ok(None)), "{out:?}");
    assert!(out.is_ok(), "{out:?}");
    assert!(bad.is_empty(), "{bad:?}\n{after}");
}

#[test]
fn arrows_past_a_table_nested_in_an_item_reach_the_gap_cursors_after_it() {
    let (steps, typed, bad) = within_deadline("Right, Right, type", || {
        let mut ed = editor_for(&doc!(ol!(li!(p!("a"), table!(tr!(td!(p!("x<a>"))))))));
        let right = Keystroke::parse_for("right", Platform::Mac).unwrap();
        let mut steps = Vec::new();
        for _ in 0..2 {
            let out = ed
                .handle_key(&right)
                .map(|o| o.is_applied())
                .map_err(|e| e.to_string());
            steps.push((out, shown(&ed)));
        }
        let typed = ed
            .execute(Command::InsertText("q".into()))
            .map(|o| o.is_applied())
            .map_err(|e| e.to_string());
        (steps, (typed, shown(&ed)), malformed(&ed))
    });
    assert_eq!(
        steps,
        vec![
            (
                Ok(true),
                r#"doc(ol(li(p("a"), table(tr(c11))))) GAP-CURSOR@4/2"#.to_owned()
            ),
            (
                Ok(true),
                r#"doc(ol(li(p("a"), table(tr(c11))))) GAP-CURSOR@4/0"#.to_owned()
            ),
        ]
    );
    assert_eq!(
        typed,
        (
            Ok(true),
            r#"doc(ol(li(p("a"), table(tr(c11)))), p("q<a>"))"#.to_owned()
        )
    );
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn gap_arrow_from_an_item_paragraph_into_its_nested_table_answers() {
    let out = within_deadline("GapArrow", || {
        let mut ed = selecting(&table_in_only_item(), 1, 11);
        let out = ed.execute(Command::GapArrow {
            axis: Axis::Vertical,
            direction: Direction::Forward,
            extend: false,
            end_of_textblock: true,
        });
        out.map(|o| match o {
            Outcome::Rejected(r) => Some(r),
            Outcome::Applied(_) | Outcome::Forward(_) => None,
        })
        .map_err(|e| e.to_string())
    });
    assert_eq!(out, Ok(Some(Rejection::NotThisHandler)));
}

#[test]
fn replacing_a_range_into_an_item_that_holds_a_table_keeps_the_table_owned() {
    for (name, cmd) in [
        ("typing", Command::InsertText("x".into())),
        ("backspace", Command::DeleteBackward(Granularity::Grapheme)),
        ("delete", Command::DeleteForward(Granularity::Grapheme)),
        (
            "a paste",
            Command::Paste(proseframe::engine::ClipboardPayload::plain("x")),
        ),
    ] {
        let (out, after, bad) = within_deadline(name, move || {
            let mut ed = editor_for(&doc!(
                p!("<a>intro"),
                ul!(
                    li!(p!("<b>one"), table!(tr!(td!(p!("a")), td!(p!("b"))))),
                    li!(p!("two"))
                ),
                p!("after")
            ));
            let out = ed
                .execute(cmd)
                .map(|o| o.is_applied())
                .map_err(|e| e.to_string());
            (out, shown(&ed), malformed(&ed))
        });
        assert_eq!(out, Ok(true), "{name}");
        assert!(bad.is_empty(), "{name}: {bad:?}\n{after}");
    }
}

#[test]
fn backspace_after_a_list_ending_in_a_table_joins_into_the_last_item_in_its_cell() {
    let (out, after, bad) = within_deadline("Backspace", || {
        let mut ed = editor_for(&doc!(
            ol!(li!(
                p!(""),
                table!(tr!(td!(p!("p")), td!(p!("qm"), ul!(li!(p!("n"))))))
            )),
            p!("<a>")
        ));
        let out = ed
            .execute(Command::DeleteBackward(Granularity::Grapheme))
            .map(|o| o.is_applied())
            .map_err(|e| e.to_string());
        (out, shown(&ed), malformed(&ed))
    });
    assert_eq!(out, Ok(true));
    assert_eq!(
        after,
        r#"doc(ol(li(p(), table(tr(td(p("p")), td(p("qm"), ul(li(p("n<a>")))))))))"#
    );
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn changing_the_kind_of_a_list_carries_the_table_nested_in_its_item() {
    let (out, after, bad) = within_deadline("ToggleList(ordered)", || {
        let mut ed = editor_for(&doc!(
            ul!(li!(
                p!("be<a>fore"),
                table!(tr!(td!(p!("a")), td!(p!("b"))))
            )),
            p!("after")
        ));
        let out = ed
            .execute(Command::ToggleList(builtin::ORDERED_ITEM.into()))
            .map(|o| o.is_applied())
            .map_err(|e| e.to_string());
        (out, shown(&ed), malformed(&ed))
    });
    assert_eq!(out, Ok(true));
    assert_eq!(
        after,
        r#"doc(ol(li(p("be<a>fore"), table(tr(td(p("a")), td(p("b")))))), p("after"))"#
    );
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn bound_to_tab_it_types_a_tab_at_a_caret_outside_lists_and_is_the_default_tab_elsewhere() {
    let tab = Keystroke::parse_for("tab", Platform::Mac).unwrap();
    let press = |built: &Built, bound: Option<Command>| {
        let mut ed = editor_for(built);
        if let Some(command) = bound {
            ed.config_mut().keymap.bind(tab.clone(), command);
        }
        ed.handle_key(&tab).unwrap();
        (shown(&ed), ed.cell_selection().cloned())
    };
    let typed = |built: &Built| {
        let mut ed = editor_for(built);
        ed.execute(Command::InsertText("\t".into())).unwrap();
        (shown(&ed), ed.cell_selection().cloned())
    };
    let bound = Some(Command::IndentListItemOrInsertTab);
    for built in [
        doc!(ul!(li!(p!("A")), li!(p!("<a>B")))),
        doc!(ul!(li!(p!("A")), li!(p!("B<a>")), li!(p!("C")))),
        doc!(table!(tr!(td!(p!("<a>a")), td!(p!("b"))))),
        doc!(table!(tr!(
            td!(ul!(li!(p!("x")), li!(p!("<a>y")))),
            td!(p!("b"))
        ))),
    ] {
        let unbound = press(&built, None);
        assert_ne!(unbound.0, shown(&editor_for(&built)), "{built:?}");
        assert_eq!(press(&built, bound.clone()), unbound, "{built:?}");
    }
    for built in [
        doc!(p!("A<a>B<b>C")),
        doc!(p!("A<a>B"), ul!(li!(p!("C<b>D")))),
    ] {
        assert_eq!(
            press(&built, bound.clone()),
            press(&built, None),
            "{built:?}"
        );
    }
    for built in [
        doc!(p!("A<a>B")),
        doc!(ul!(li!(p!("A"))), p!("<a>B")),
        doc!(ul!(li!(p!("A"))), p!("<a>")),
        doc!(blockquote!(p!("<a>q"))),
    ] {
        let after = press(&built, bound.clone());
        assert_eq!(after, typed(&built), "{built:?}");
        assert_ne!(after, press(&built, None), "{built:?}");
    }
}
