use crate::harness;
use harness::*;

use crate::engine::common;

use proseframe::engine::{ClipboardPayload, Command, Keystroke, Platform, Rejection, Selection};
use proseframe::model::builtin;
use proseframe::model::testing;

fn key(ed: &mut proseframe::engine::Editor, k: &str) -> Option<Rejection> {
    let stroke = Keystroke::parse_for(k, Platform::Mac).unwrap();
    ed.handle_key(&stroke).unwrap().rejection().cloned()
}

#[test]
fn a_gap_is_valid_before_a_leading_rule_after_a_trailing_one_and_between_two() {
    let mut ed = editor_for(&doc!(hr!(), p!("<a>aa"), hr!(), hr!()));
    let len = ed.document().len();
    for (pos, depth, valid) in [
        (0, 0, true),
        (1, 0, false),
        (4, 0, false),
        (5, 0, true),
        (len, 0, true),
    ] {
        ed.set_selection(Selection::gap(pos, depth)).unwrap();
        assert_eq!(
            matches!(ed.selection(), Selection::Gap { .. }),
            valid,
            "gap at {pos}: {:?}",
            ed.selection()
        );
    }
    ed.set_selection(Selection::gap(1, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(2));
    ed.set_selection(Selection::gap(4, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::node(4));
    ed.set_selection(Selection::gap(3, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(3));
}

#[test]
fn no_gap_beside_a_textblock_at_either_end_of_the_document() {
    let mut ed = editor_for(&doc!(p!("<a>hi")));
    ed.set_selection(Selection::gap(0, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(1));
    let len = ed.document().len();
    ed.set_selection(Selection::gap(len, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(len));
}

#[test]
fn a_quote_that_holds_a_rule_has_a_gap_at_both_depths_and_typing_lands_at_the_gaps_depth() {
    let mut ed = editor_for(&doc!(blockquote!(hr!()), p!("<a>x")));
    ed.set_selection(Selection::gap(0, 1)).unwrap();
    assert_eq!(ed.selection(), Selection::gap(0, 1));
    ed.execute(Command::InsertText("a".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(blockquote(p("a<a>"), hr), p("x"))"#);
    let mut ed = editor_for(&doc!(blockquote!(hr!()), p!("<a>x")));
    ed.set_selection(Selection::gap(0, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::gap(0, 0));
    ed.execute(Command::InsertText("a".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(p("a<a>"), blockquote(hr), p("x"))"#);
}

#[test]
fn the_arrow_takes_the_first_valid_depth_in_its_direction() {
    let mut ed = editor_for(&doc!(hr!(), blockquote!(hr!()), p!("<a>x")));
    ed.set_selection(Selection::node(0)).unwrap();
    key(&mut ed, "right");
    assert_eq!(ed.selection(), Selection::gap(1, 0));
    ed.execute(Command::InsertText("a".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(hr, p("a<a>"), blockquote(hr), p("x"))"#);

    let mut ed = editor_for(&doc!(hr!(), blockquote!(hr!()), p!("<a>x")));
    ed.set_selection(Selection::node(1)).unwrap();
    key(&mut ed, "left");
    assert_eq!(ed.selection(), Selection::gap(1, 1));
    ed.execute(Command::InsertText("a".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(hr, blockquote(p("a<a>"), hr), p("x"))"#);
}

#[test]
fn a_list_item_that_ends_in_a_rule_has_a_gap_after_it_inside_the_item() {
    let mut ed = editor_for(&doc!(ul!(li!(p!("a<a>"), hr!()))));
    let len = ed.document().len();
    key(&mut ed, "right");
    assert!(matches!(ed.selection(), Selection::Node { .. }));
    key(&mut ed, "right");
    assert_eq!(ed.selection(), Selection::gap(len, 2));
    ed.execute(Command::InsertText("b".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(ul(li(p("a"), hr, p("b<a>"))))"#);
}

#[test]
fn a_cell_that_opens_with_a_rule_has_a_gap_before_it_inside_the_cell() {
    let mut ed = editor_for(&doc!(p!("<a>x"), table!(tr!(td!(hr!(), p!("c"))))));
    let rule = ed.document().block(1).unwrap().range.start;
    ed.set_selection(Selection::gap(rule, 2)).unwrap();
    assert_eq!(ed.selection(), Selection::gap(rule, 2));
    ed.execute(Command::InsertText("a".into())).unwrap();
    assert_eq!(
        shown(&ed),
        r#"doc(p("x"), table(tr(td(p("a<a>"), hr, p("c")))))"#
    );
    assert!(ed.document().validate().is_empty());
}

#[test]
fn no_gap_at_the_table_or_row_level_only_before_the_table() {
    let mut ed = editor_for(&doc!(
        table!(tr!(td!(p!("<a>t1")), td!(p!("t2")))),
        p!("aa")
    ));
    ed.set_selection(Selection::gap(0, 1)).unwrap();
    assert!(!matches!(ed.selection(), Selection::Gap { .. }));
    ed.set_selection(Selection::gap(0, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::gap(0, 0));
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(
        shown(&ed),
        r#"doc(p("x<a>"), table(tr(td(p("t1")), td(p("t2")))), p("aa"))"#
    );
    assert!(ed.document().validate().is_empty());
}

#[test]
fn backspace_at_a_gap_selects_the_node_before_it_and_delete_the_one_after() {
    let mut ed = editor_for(&doc!(p!("aa"), hr!(), hr!(), p!("<a>bb")));
    key(&mut ed, "left");
    key(&mut ed, "left");
    let second = ed.document().block(2).unwrap().range.start;
    assert_eq!(ed.selection(), Selection::gap(second, 0));
    key(&mut ed, "backspace");
    assert_eq!(
        ed.selection(),
        Selection::node(3),
        "`selectNodeBackward`: the first rule"
    );
    key(&mut ed, "right");
    assert_eq!(ed.selection(), Selection::gap(second, 0));
    key(&mut ed, "delete");
    assert_eq!(
        ed.selection(),
        Selection::node(second),
        "`selectNodeForward`: the second rule"
    );
}

#[test]
fn backspace_at_a_gap_after_a_table_selects_the_table() {
    let mut ed = editor_for(&doc!(p!("aa"), table!(tr!(td!(p!("t1<a>"))))));
    key(&mut ed, "right");
    let len = ed.document().len();
    assert_eq!(ed.selection(), Selection::gap(len, 0));
    key(&mut ed, "backspace");
    assert!(
        matches!(ed.selection(), Selection::Cells(_)),
        "a table is `NodeSelection.isSelectable`; here that is the cell selection of all its cells: {:?}",
        ed.selection()
    );
}

#[test]
fn a_paste_at_a_gap_lands_in_a_paragraph_opened_there() {
    let mut ed = editor_for(&doc!(hr!(), p!("<a>aa")));
    key(&mut ed, "left");
    key(&mut ed, "left");
    assert_eq!(ed.selection(), Selection::gap(0, 0));
    let payload = ClipboardPayload {
        text: "pasted".into(),
        ..ClipboardPayload::default()
    };
    ed.execute(Command::Paste(payload)).unwrap();
    assert_eq!(shown(&ed), r#"doc(p("pasted<a>"), hr, p("aa"))"#);
}

#[test]
fn a_formatting_command_at_a_gap_is_refused_and_the_gap_stays() {
    let mut ed = editor_for(&doc!(hr!(), p!("<a>aa")));
    key(&mut ed, "left");
    key(&mut ed, "left");
    assert_eq!(key(&mut ed, "cmd-b"), Some(Rejection::GapCursor));
    assert_eq!(key(&mut ed, "cmd-shift-8"), Some(Rejection::GapCursor));
    assert_eq!(ed.selection(), Selection::gap(0, 0));
}

#[test]
fn mod_and_shift_arrows_do_not_make_a_gap_but_leave_one_as_capture_key_down_does() {
    let mut ed = editor_for(&doc!(p!("aa<a>"), hr!(), p!("bb")));
    key(&mut ed, "alt-right");
    assert!(!matches!(ed.selection(), Selection::Gap { .. }));
    let mut ed = editor_for(&doc!(p!("aa<a>"), hr!(), hr!(), p!("bb")));
    key(&mut ed, "right");
    key(&mut ed, "right");
    assert!(matches!(ed.selection(), Selection::Gap { .. }));
    key(&mut ed, "shift-right");
    assert_eq!(ed.selection(), Selection::node(4));
}

#[test]
fn at_the_last_gap_of_the_document_a_further_arrow_changes_nothing() {
    let mut ed = editor_for(&doc!(p!("aa<a>"), hr!()));
    key(&mut ed, "right");
    key(&mut ed, "right");
    let len = ed.document().len();
    assert_eq!(ed.selection(), Selection::gap(len, 0));
    key(&mut ed, "right");
    assert_eq!(ed.selection(), Selection::gap(len, 0));
    key(&mut ed, "down");
    assert_eq!(ed.selection(), Selection::gap(len, 0));
}

#[test]
fn undo_redo_and_a_merge_carry_the_gap_by_its_bookmark() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut ed = editor_for(&doc!(hr!(), p!("<a>aa")));
    key(&mut ed, "left");
    key(&mut ed, "left");
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(p("x<a>"), hr, p("aa"))"#);
    key(&mut ed, "cmd-z");
    assert_eq!(ed.selection(), Selection::gap(0, 0));
    key(&mut ed, "cmd-shift-z");
    assert_eq!(shown(&ed), r#"doc(p("x<a>"), hr, p("aa"))"#);
    key(&mut ed, "cmd-z");
    assert_eq!(ed.selection(), Selection::gap(0, 0));
    let mut other = ed.document_mut().fork().unwrap();
    other.insert(2, "zz").unwrap();
    ed.merge(&mut other).unwrap();
    assert_eq!(shown(&ed), r#"doc(hr, p("zzaa")) GAP-CURSOR@0/0"#);
    let mut other = ed.document_mut().fork().unwrap();
    other
        .insert_block_at_start(proseframe::model::Block::new(builtin::PARAGRAPH))
        .unwrap();
    other.insert(1, "q").unwrap();
    ed.merge(&mut other).unwrap();
    assert!(
        !matches!(ed.selection(), Selection::Gap { .. }),
        "{:?}",
        ed.selection()
    );
}

#[test]
fn a_gap_that_a_command_makes_invalid_resolves_to_the_nearest_selection() {
    let mut ed = editor_for(&doc!(p!("aa<a>"), hr!()));
    key(&mut ed, "right");
    key(&mut ed, "right");
    let len = ed.document().len();
    assert_eq!(ed.selection(), Selection::gap(len, 0));
    ed.document_mut()
        .split_block(len, proseframe::model::Block::new(builtin::PARAGRAPH))
        .unwrap();
    ed.resync().unwrap();
    assert_eq!(ed.selection(), Selection::caret(len + 1));
}

#[test]
#[ignore = "run in a child process by typing_at_a_gap_the_document_changed_under_goes_to_the_nearest_caret"]
fn typing_at_a_gap_the_document_changed_under_body() {
    let mut ed = editor_for(&doc!(hr!(), hr!(), p!("x")));
    assert!(
        ed.execute(Command::ClickGap { boundary: 1 })
            .unwrap()
            .is_applied()
    );
    assert_eq!(ed.selection(), Selection::gap(1, 0));
    let doc = ed.document_mut();
    for index in [0, 1] {
        doc.set_block_type(index, proseframe::model::Block::new(builtin::PARAGRAPH))
            .unwrap();
    }
    assert!(
        ed.execute(Command::InsertText("a".into()))
            .unwrap()
            .is_applied()
    );
    assert_eq!(shown(&ed), r#"doc(p(), p("a<a>"), p("x"))"#);
}

#[test]
fn typing_at_a_gap_the_document_changed_under_goes_to_the_nearest_caret() {
    common::isolated::run_ignored_test(
        module_path!(),
        "typing_at_a_gap_the_document_changed_under_body",
    )
    .unwrap();
}

fn after_select_all(
    start: proseframe::engine::Editor,
    then: Command,
) -> proseframe::engine::Editor {
    let mut ed = start;
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(then).unwrap();
    ed
}

fn html_payload(html: &str) -> Command {
    Command::Paste(ClipboardPayload {
        html: Some(html.into()),
        ..ClipboardPayload::default()
    })
}

fn assert_caret_reaches_below_the_last_block(mut ed: proseframe::engine::Editor, what: &str) {
    let len = ed.document().len();
    ed.set_selection(Selection::gap(len, 0)).unwrap();
    assert_eq!(
        ed.selection(),
        Selection::gap(len, 0),
        "{what}: a click below the last block puts a gap there: {}",
        shown(&ed)
    );
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert!(
        shown(&ed).ends_with(r#"p("x<a>"))"#),
        "{what}: typing at the gap opens a paragraph: {}",
        shown(&ed)
    );
}

fn empty_cell_then_empty_paragraph() -> proseframe::engine::Editor {
    editor_for(&doc!(table!(tr!(td!(p!("<a>")))), p!("")))
}

#[test]
fn select_all_then_pasting_an_empty_paragraph_leaves_a_table_with_a_gap_to_type_below_it() {
    let ed = after_select_all(empty_cell_then_empty_paragraph(), html_payload("<p></p>"));
    assert_eq!(shown(&ed), r#"doc(table(tr(td(p("<a>")))))"#);
    assert_caret_reaches_below_the_last_block(ed, "paste");
}

#[test]
fn select_all_then_delete_or_cut_leaves_the_document_a_caret_can_type_in() {
    for (what, then) in [
        (
            "delete",
            Command::DeleteBackward(proseframe::engine::Granularity::Grapheme),
        ),
        ("cut", Command::Cut),
    ] {
        let ed = after_select_all(empty_cell_then_empty_paragraph(), then);
        let len = ed.document().len();
        let mut ed = ed;
        ed.set_selection(Selection::gap(len, 0)).unwrap();
        ed.execute(Command::InsertText("x".into())).unwrap();
        assert!(
            shown(&ed).contains(r#"p("x<a>")"#),
            "{what}: typing at the end of the document lands in a paragraph: {}",
            shown(&ed)
        );
    }
}

#[test]
fn the_right_arrow_from_the_last_cell_of_a_document_that_ends_in_a_table_reaches_the_gap_below_it()
{
    let mut ed = after_select_all(empty_cell_then_empty_paragraph(), html_payload("<p></p>"));
    ed.set_selection(Selection::caret(3)).unwrap();
    key(&mut ed, "right");
    let len = ed.document().len();
    assert_eq!(ed.selection(), Selection::gap(len, 0), "{}", shown(&ed));
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert!(shown(&ed).ends_with(r#"p("x<a>"))"#), "{}", shown(&ed));
}

#[test]
fn a_document_that_ends_in_another_isolating_or_atom_block_has_the_same_gap_below_it() {
    assert_caret_reaches_below_the_last_block(editor_for(&doc!(p!("a<a>"), hr!())), "rule");
    assert_caret_reaches_below_the_last_block(
        editor_for(&doc!(p!("a"), table!(tr!(td!(p!("<a>")))))),
        "table",
    );
}

#[test]
fn a_document_that_ends_in_a_code_block_keeps_the_caret_at_the_end_of_its_text() {
    let mut ed = editor_for(&doc!(p!("a"), pre!("<a>code")));
    let len = ed.document().len();
    ed.set_selection(Selection::gap(len, 0)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(len));
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(shown(&ed), r#"doc(p("a"), pre("codex<a>"))"#);
}
