use std::collections::BTreeMap;

use proseframe::engine::{
    Command, Editor, Granularity, Outcome, Rejection, Selection, SurfaceConfig,
};
use proseframe::model::testing;
use proseframe::model::{
    Document, InlineFragment, InlineSpec, MarkSpec, Payload, Schema, TokenRole, WhenEmpty,
};

fn schema(member: InlineSpec) -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("image").group("inline").atomic())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("ig")
                .group("inline")
                .content("text*")
                .unwrap(),
        )
        .unwrap();
    schema
        .add_inline(member.content("image text*").unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .group("inline")
                .content("(text* member)+")
                .unwrap(),
        )
        .unwrap();
    schema
}

fn editor_with(member: InlineSpec, caret: Selection) -> Editor {
    let mut d = testing::fresh_with_schema(schema(member));
    d.insert(1, "abcd").unwrap();
    let member = |text: &str| {
        InlineFragment::new()
            .atom("image", Payload::new().with("text", "img"))
            .text(text)
    };
    let content = InlineFragment::new()
        .text("s")
        .inline("member", BTreeMap::new(), member("x"))
        .inline("member", BTreeMap::new(), member(""));
    d.insert_inline_with(3, "group", &BTreeMap::new(), &content)
        .unwrap();
    let d = testing::without_history(&mut d);
    let mut ed = Editor::with_document(d, SurfaceConfig::rich_text());
    ed.set_selection(caret).unwrap();
    ed
}

fn editor(caret: Selection) -> Editor {
    editor_with(InlineSpec::container("member"), caret)
}

fn show(d: &Document) -> String {
    let block = d.block(0).unwrap();
    let mut out = String::new();
    for (k, ch) in d.block_text(0).unwrap_or_default().chars().enumerate() {
        let pos = block.range.start + 1 + k;
        match d.inline_token_at(pos) {
            Some(token) => {
                out.push(if token.role == TokenRole::Open {
                    '['
                } else {
                    ']'
                });
                out.push(token.id.family().chars().next().unwrap());
            }
            None if d.is_atom_at(pos) => out.push('◆'),
            None => out.push(ch),
        }
    }
    out
}

const DOC_B: &str = "ab[gs[m◆x]m[m◆]m]gcd";

fn refused_for(outcome: &Outcome, family: &str) -> bool {
    matches!(outcome, Outcome::Rejected(Rejection::InlineContent { family: f, id: Some(_) }) if f == family)
}

#[test]
fn typing_where_the_expression_takes_no_text_is_refused_and_changes_nothing() {
    for (caret, family) in [(6, "member"), (10, "member"), (12, "group")] {
        let mut ed = editor(Selection::caret(caret));
        let outcome = ed.execute(Command::InsertText("z".into())).unwrap();
        assert!(refused_for(&outcome, family), "at {caret}: {outcome:?}");
        assert_eq!(show(ed.document()), DOC_B);
        assert_eq!(ed.selection(), Selection::caret(caret));
        assert_eq!(ed.document().undo_depth(), 0, "nothing to undo");
    }
}

#[test]
fn typing_where_the_expression_takes_text_is_typing() {
    let mut ed = editor(Selection::caret(7));
    ed.execute(Command::InsertText("z".into())).unwrap();
    assert_eq!(show(ed.document()), "ab[gs[m◆zx]m[m◆]m]gcd");
    ed.set_selection(Selection::caret(10)).unwrap();
    ed.execute(Command::InsertText("y".into())).unwrap();
    assert_eq!(show(ed.document()), "ab[gs[m◆zx]my[m◆]m]gcd");
}

#[test]
fn a_line_break_is_refused_where_the_expression_takes_none() {
    let mut ed = editor(Selection::caret(7));
    let outcome = ed.execute(Command::InsertLineBreak).unwrap();
    assert!(refused_for(&outcome, "member"), "{outcome:?}");
    assert_eq!(show(ed.document()), DOC_B);
}

#[test]
fn an_input_method_is_refused_where_typing_is() {
    let mut ed = editor(Selection::caret(6));
    let outcome = ed.begin_composition().unwrap();
    assert!(refused_for(&outcome, "member"), "{outcome:?}");
    assert!(!ed.is_composing());
    let mut ed = editor(Selection::caret(7));
    ed.begin_composition().unwrap();
    ed.update_composition("é", 1).unwrap();
    ed.end_composition().unwrap();
    assert_eq!(show(ed.document()), "ab[gs[m◆éx]m[m◆]m]gcd");
}

#[test]
fn an_atom_is_refused_where_the_expression_takes_none() {
    let mut ed = editor(Selection::caret(4));
    let outcome = ed
        .execute(Command::InsertAtom {
            family: "image".into(),
            meta: Payload::new(),
        })
        .unwrap();
    assert!(refused_for(&outcome, "group"), "{outcome:?}");
    assert_eq!(show(ed.document()), DOC_B);
}

#[test]
fn backspace_that_would_empty_a_member_takes_the_member() {
    let mut ed = editor(Selection::caret(11));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(show(ed.document()), DOC_B);
    assert_eq!(ed.selection().node_pos(), Some(10));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(show(ed.document()), "ab[gs[m◆x]m]gcd");
    assert_eq!(ed.selection(), Selection::caret(9));
    ed.execute(Command::Undo).unwrap();
    assert_eq!(show(ed.document()), DOC_B);
}

#[test]
fn delete_that_would_empty_a_member_takes_the_member() {
    let mut ed = editor(Selection::caret(10));
    ed.execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.selection().node_pos(), Some(10));
    ed.execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(show(ed.document()), "ab[gs[m◆x]m]gcd");
    assert_eq!(ed.selection(), Selection::caret(9));
}

#[test]
fn backspace_over_what_a_member_cannot_do_without_is_refused() {
    let mut ed = editor(Selection::caret(7));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.selection().node_pos(), Some(6));
    let outcome = ed
        .execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert!(refused_for(&outcome, "member"), "{outcome:?}");
    assert_eq!(show(ed.document()), DOC_B);
    assert_eq!(ed.selection().node_pos(), Some(6));
}

#[test]
fn deleting_all_a_group_holds_takes_the_group() {
    let mut ed = editor(Selection::new(4, 12));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(show(ed.document()), "abcd");
    assert_eq!(ed.selection(), Selection::caret(3));
    let mut ed = editor(Selection::new(6, 8));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(show(ed.document()), "ab[gs[m◆]m]gcd");
    assert_eq!(ed.selection(), Selection::caret(5));
}

#[test]
fn a_member_kept_when_empty_refuses_instead() {
    let mut ed = editor_with(
        InlineSpec::container("member").when_empty(WhenEmpty::Keep),
        Selection::caret(11),
    );
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.selection().node_pos(), Some(10));
    let outcome = ed
        .execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert!(refused_for(&outcome, "member"), "{outcome:?}");
    assert_eq!(show(ed.document()), DOC_B);
}
