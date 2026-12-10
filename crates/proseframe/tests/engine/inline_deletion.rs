use crate::engine::model_common as common;

use crate::engine::model_common::inline as inline_common;
use crate::support::no_attrs;

use std::collections::BTreeMap;

use inline_common::check_inline;
use proseframe::engine::{
    Command, Editor, Granularity, Outcome, Rejection, Selection, SurfaceConfig,
};
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, DeleteFromOutside, Document, InlineFault, InlineFragment,
    InlineRef, InlineSpec, InnerEdge, Mark, MarkSpec, OnSplit, Payload, Schema, TokenBoundary,
    TokenRole, TokenSide, WhenEmpty,
};

fn footnote_schema(footnote: impl Fn(InlineSpec) -> InlineSpec) -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("mention").content("text*").unwrap())
        .unwrap();
    schema
        .add_inline(footnote(
            InlineSpec::container("footnote")
                .attr(AttrSpec::new("label", AttrKind::Str).with_default(""))
                .content("(text | mention)*")
                .unwrap(),
        ))
        .unwrap();
    schema
}

fn footnote_editor(footnote: impl Fn(InlineSpec) -> InlineSpec, caret: Selection) -> Editor {
    let mut d = testing::fresh_with_schema(footnote_schema(footnote));
    d.insert(1, "See .").unwrap();
    let attrs = BTreeMap::from([("label".to_owned(), AttrValue::from("1"))]);
    d.insert_inline_with(5, "footnote", &attrs, &InlineFragment::new().text("note"))
        .unwrap();
    editor(testing::without_history(&mut d), caret)
}

fn editor(d: Document, caret: Selection) -> Editor {
    let mut ed = Editor::with_document(d, SurfaceConfig::rich_text());
    ed.set_selection(caret).unwrap();
    ed
}

fn show(d: &Document) -> String {
    let mut out = Vec::new();
    for block in d.blocks() {
        let mut s = String::new();
        for (k, ch) in d
            .block_text(block.index)
            .unwrap_or_default()
            .chars()
            .enumerate()
        {
            let pos = block.range.start + 1 + k;
            match d.inline_token_at(pos) {
                Some(token) => {
                    s.push(if token.role == TokenRole::Open {
                        '['
                    } else {
                        ']'
                    });
                    s.push(token.id.family().chars().next().unwrap());
                }
                None if d.is_atom_at(pos) => s.push('◆'),
                None => s.push(ch),
            }
        }
        out.push(s);
    }
    out.join("|")
}

fn backspace(ed: &mut Editor) -> Outcome {
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap()
}

fn delete(ed: &mut Editor) -> Outcome {
    ed.execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap()
}

fn enter(ed: &mut Editor) -> Outcome {
    ed.execute(Command::SplitBlock).unwrap()
}

fn the(d: &Document, family: &str) -> InlineRef {
    let mut nodes = d
        .inline_nodes()
        .into_iter()
        .filter(|n| n.family() == family);
    let node = nodes.next().expect("a node of that type");
    assert!(nodes.next().is_none(), "one node of that type");
    node
}

fn press(ed: &mut Editor, key: impl FnOnce(&mut Editor) -> Outcome) -> Outcome {
    ed.document_mut().close_history();
    key(ed)
}

const FOOTNOTE: &str = "See [fnote]f.";

#[test]
fn backspace_after_a_footnote_takes_it_whole_in_one_press() {
    let mut ed = footnote_editor(|spec| spec, Selection::caret(11));
    let id = the(ed.document(), "footnote").id;
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "See .");
    assert_eq!(ed.selection(), Selection::caret(5), "where the node stood");
    assert_eq!(ed.document().undo_depth(), 1, "one press, one undo entry");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(show(ed.document()), FOOTNOTE);
    assert_eq!(
        ed.document().inline_attrs(&id)["label"],
        AttrValue::from("1")
    );
    check_inline(ed.document());
}

#[test]
fn delete_before_a_footnote_takes_it_whole_in_one_press() {
    let mut ed = footnote_editor(|spec| spec, Selection::caret(5));
    press(&mut ed, delete);
    assert_eq!(show(ed.document()), "See .");
    assert_eq!(ed.selection(), Selection::caret(5));
    assert_eq!(ed.document().undo_depth(), 1);
    check_inline(ed.document());
}

#[test]
fn a_footnote_that_selects_first_is_deleted_by_the_second_press() {
    for (caret, key) in [(11, backspace as fn(&mut Editor) -> Outcome), (5, delete)] {
        let mut ed = footnote_editor(
            |spec| spec.delete_from_outside(DeleteFromOutside::SelectNode),
            Selection::caret(caret),
        );
        let node = the(ed.document(), "footnote");
        press(&mut ed, key);
        assert_eq!(show(ed.document()), FOOTNOTE, "the first press selects");
        assert_eq!(ed.selection(), Selection::inline(&node));
        assert_eq!(ed.document().undo_depth(), 0, "a selection is no change");
        press(&mut ed, key);
        assert_eq!(show(ed.document()), "See .");
        assert_eq!(ed.selection(), Selection::caret(5));
        ed.execute(Command::Undo).unwrap();
        assert_eq!(show(ed.document()), FOOTNOTE);
        assert_eq!(ed.selection().node_pos(), Some(5), "the selection back");
    }
}

#[test]
fn a_footnote_that_is_stepped_into_loses_its_last_character_or_its_first() {
    let step_in = |spec: InlineSpec| spec.delete_from_outside(DeleteFromOutside::StepIn);
    let mut ed = footnote_editor(step_in, Selection::caret(11));
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "See [fnot]f.");
    assert_eq!(ed.selection(), Selection::caret(9), "inside, at the end");
    let mut ed = footnote_editor(step_in, Selection::caret(5));
    press(&mut ed, delete);
    assert_eq!(show(ed.document()), "See [fote]f.");
    assert_eq!(ed.selection(), Selection::caret(6), "inside, at the start");
}

#[test]
fn a_node_inside_a_node_is_selected_first_by_default_and_deleted_whole_when_it_cannot_be() {
    let build = |selectable: bool| {
        let mut schema = Schema::builtin();
        schema
            .add_inline(
                InlineSpec::container("mention")
                    .content("text*")
                    .unwrap()
                    .selectable(selectable),
            )
            .unwrap();
        schema
            .add_inline(
                InlineSpec::container("footnote")
                    .content("(text | mention)*")
                    .unwrap(),
            )
            .unwrap();
        let mut d = testing::fresh_with_schema(schema);
        d.insert(1, "See .").unwrap();
        let content = InlineFragment::new().text("a").inline(
            "mention",
            no_attrs(),
            InlineFragment::new().text("b"),
        );
        d.insert_inline_with(5, "footnote", &no_attrs(), &content)
            .unwrap();
        editor(testing::without_history(&mut d), Selection::caret(10))
    };
    let mut ed = build(true);
    let mention = the(ed.document(), "mention");
    press(&mut ed, backspace);
    assert_eq!(ed.selection(), Selection::inline(&mention));
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "See [fa]f.");
    let mut ed = build(false);
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "See [fa]f.", "not selectable: whole");
    assert_eq!(ed.selection(), Selection::caret(7));
}

#[test]
fn the_inner_edge_is_a_barrier_by_default() {
    for (caret, key) in [(6, backspace as fn(&mut Editor) -> Outcome), (10, delete)] {
        let mut ed = footnote_editor(|spec| spec, Selection::caret(caret));
        press(&mut ed, key);
        assert_eq!(show(ed.document()), FOOTNOTE);
        assert_eq!(ed.selection(), Selection::caret(caret));
        assert_eq!(ed.document().undo_depth(), 0);
    }
}

#[test]
fn the_inner_edge_can_select_the_node() {
    for (caret, key) in [(6, backspace as fn(&mut Editor) -> Outcome), (10, delete)] {
        let mut ed = footnote_editor(
            |spec| spec.delete_at_inner_edge(InnerEdge::SelectNode),
            Selection::caret(caret),
        );
        let node = the(ed.document(), "footnote");
        press(&mut ed, key);
        assert_eq!(ed.selection(), Selection::inline(&node));
        press(&mut ed, key);
        assert_eq!(show(ed.document()), "See .");
    }
}

#[test]
fn the_inner_edge_can_unwrap_the_node_and_keep_what_it_held() {
    for (caret, key, after) in [
        (6, backspace as fn(&mut Editor) -> Outcome, 5),
        (10, delete, 9),
    ] {
        let mut ed = footnote_editor(
            |spec| spec.delete_at_inner_edge(InnerEdge::Unwrap),
            Selection::caret(caret),
        );
        let id = the(ed.document(), "footnote").id;
        press(&mut ed, key);
        assert_eq!(show(ed.document()), "See note.");
        assert_eq!(ed.selection(), Selection::caret(after));
        assert!(ed.document().inline(&id).is_none());
        assert_eq!(ed.document().inline_problems(), vec![], "nothing left over");
        assert_eq!(ed.document().undo_depth(), 1);
        ed.execute(Command::Undo).unwrap();
        assert_eq!(show(ed.document()), FOOTNOTE);
        assert_eq!(
            ed.document().inline_attrs(&id)["label"],
            AttrValue::from("1")
        );
        check_inline(ed.document());
    }
}

fn references_schema(group: impl Fn(InlineSpec) -> InlineSpec) -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("reference").atomic())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("member")
                .content("reference text*")
                .unwrap()
                .boundaries(
                    TokenBoundary::Merge {
                        prefer: TokenSide::Outside,
                    },
                    TokenBoundary::Distinct,
                )
                .caret_where_text_allowed(true),
        )
        .unwrap();
    schema
        .add_inline(group(
            InlineSpec::container("group")
                .content("(text* member)+")
                .unwrap()
                .caret_where_text_allowed(true)
                .selection_covers_whole(true)
                .delete_from_outside(DeleteFromOutside::SelectNode)
                .delete_at_inner_edge(InnerEdge::SelectNode)
                .when_empty(WhenEmpty::Remove)
                .on_split(OnSplit::Refuse),
        ))
        .unwrap();
    schema
}

fn member(reference: &str, suffix: &str) -> InlineFragment {
    InlineFragment::new()
        .atom("reference", Payload::new().with("text", reference))
        .text(suffix)
}

fn references_editor(group: impl Fn(InlineSpec) -> InlineSpec, caret: Selection) -> Editor {
    let mut d = testing::fresh_with_schema(references_schema(group));
    d.insert(1, "As .").unwrap();
    let content = InlineFragment::new()
        .text("see ")
        .inline("member", no_attrs(), member("Smith", ", p. 41"))
        .inline("member", no_attrs(), member("Perry", ""));
    d.insert_inline_with(4, "group", &no_attrs(), &content)
        .unwrap();
    editor(testing::without_history(&mut d), caret)
}

const REFERENCES: &str = "As [gsee [m◆, p. 41]m[m◆]m]g.";

#[test]
fn backspace_or_delete_from_outside_selects_the_group_and_the_second_press_deletes_it() {
    for (caret, key) in [(23, backspace as fn(&mut Editor) -> Outcome), (4, delete)] {
        let mut ed = references_editor(|g| g, Selection::caret(caret));
        let group = the(ed.document(), "group");
        press(&mut ed, key);
        assert_eq!(show(ed.document()), REFERENCES);
        assert_eq!(ed.selection(), Selection::inline(&group));
        press(&mut ed, key);
        assert_eq!(show(ed.document()), "As .");
        assert_eq!(ed.selection(), Selection::caret(4));
        assert_eq!(ed.document().undo_depth(), 1);
        check_inline(ed.document());
    }
}

#[test]
fn backspace_just_inside_the_group_selects_it() {
    let mut ed = references_editor(|g| g, Selection::caret(5));
    let group = the(ed.document(), "group");
    press(&mut ed, backspace);
    assert_eq!(ed.selection(), Selection::inline(&group));
}

#[test]
fn a_group_whose_last_member_goes_is_removed() {
    let mut ed = references_editor(|g| g, Selection::caret(21));
    press(&mut ed, backspace);
    assert_eq!(ed.selection().node_pos(), Some(20), "the reference first");
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "As [gsee [m◆, p. 41]m]g.");
    ed.set_selection(Selection::new(5, 9)).unwrap();
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "As [g[m◆, p. 41]m]g.");
    let last = the_member(ed.document(), 0);
    ed.set_selection(Selection::inline(&last)).unwrap();
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "As .");
    assert_eq!(ed.selection(), Selection::caret(4));
    assert!(
        ed.document()
            .inline_problems()
            .iter()
            .all(|problem| problem.fault == InlineFault::Dangling)
    );
    check_inline(ed.document());
}

#[test]
fn the_last_member_cannot_go_while_the_group_holds_text_of_its_own() {
    let mut ed = references_editor(|g| g, Selection::caret(19));
    let first = the_member(ed.document(), 0);
    ed.set_selection(Selection::inline(&first)).unwrap();
    press(&mut ed, backspace);
    let last = the_member(ed.document(), 0);
    ed.set_selection(Selection::inline(&last)).unwrap();
    let outcome = press(&mut ed, backspace);
    assert!(
        matches!(outcome, Outcome::Rejected(Rejection::InlineContent { ref family, .. }) if family == "group"),
        "{outcome:?}"
    );
    assert_eq!(show(ed.document()), "As [gsee [m◆]m]g.");
}

#[test]
fn a_group_kept_when_empty_refuses_to_lose_its_last_member() {
    let mut ed = references_editor(|g| g.when_empty(WhenEmpty::Keep), Selection::caret(11));
    let first = the_member(ed.document(), 0);
    ed.set_selection(Selection::inline(&first)).unwrap();
    press(&mut ed, backspace);
    let second = the_member(ed.document(), 0);
    ed.set_selection(Selection::inline(&second)).unwrap();
    let outcome = press(&mut ed, backspace);
    assert!(
        matches!(outcome, Outcome::Rejected(Rejection::InlineContent { ref family, .. }) if family == "group"),
        "{outcome:?}"
    );
}

fn the_member(d: &Document, k: usize) -> InlineRef {
    d.inline_nodes()
        .into_iter()
        .filter(|n| n.family() == "member")
        .nth(k)
        .unwrap()
}

#[test]
fn a_range_that_reaches_into_the_group_deletes_all_of_it() {
    let mut ed = references_editor(|g| g, Selection::new(2, 6));
    assert_eq!(ed.selection(), Selection::new(2, 23));
    press(&mut ed, backspace);
    assert_eq!(show(ed.document()), "A.");
}

#[test]
fn enter_inside_the_group_is_refused_wherever_the_caret_is() {
    for caret in [5, 8, 11, 17, 21] {
        let mut ed = references_editor(|g| g, Selection::caret(caret));
        let before = ed.selection();
        let outcome = press(&mut ed, enter);
        assert!(
            matches!(outcome, Outcome::Rejected(Rejection::InlineSplit { ref family, .. }) if family == "group"),
            "at {caret}: {outcome:?}"
        );
        assert_eq!(show(ed.document()), REFERENCES);
        assert_eq!(ed.selection(), before);
        assert_eq!(ed.document().undo_depth(), 0);
    }
}

#[test]
fn delete_at_a_folded_stop_looks_past_the_token_that_folds() {
    let mut ed = references_editor(|g| g, Selection::caret(9));
    press(&mut ed, delete);
    assert_eq!(ed.selection().node_pos(), Some(10));
    assert_eq!(show(ed.document()), REFERENCES);
}

#[test]
fn enter_splits_a_footnote_into_two_with_an_id_of_their_own() {
    for _ in 0..8 {
        enter_splits_a_footnote_once();
    }
}

fn enter_splits_a_footnote_once() {
    let mut ed = footnote_editor(|spec| spec, Selection::caret(8));
    let id = the(ed.document(), "footnote").id;
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See [fno]f|[fte]f.");
    let nodes = ed.document().inline_nodes();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].id, id, "the first half keeps the id");
    assert_ne!(nodes[1].id, id, "the second half has its own");
    assert_eq!(
        ed.document().inline_attrs(&nodes[1].id)["label"],
        AttrValue::from("1"),
        "and a copy of the attributes"
    );
    assert_eq!(ed.selection(), Selection::caret(nodes[1].open + 1));
    assert_eq!(ed.document().inline_problems(), vec![]);
    check_inline(ed.document());
    assert_eq!(ed.document().undo_depth(), 1);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(show(ed.document()), FOOTNOTE);
    assert_eq!(the(ed.document(), "footnote").id, id);
    check_inline(ed.document());
}

#[test]
fn enter_splits_every_node_holding_the_caret() {
    for _ in 0..8 {
        enter_splits_two_nodes_once();
    }
}

fn enter_splits_two_nodes_once() {
    let mut d = testing::fresh_with_schema(footnote_schema(|spec| spec));
    d.insert(1, "See .").unwrap();
    let content = InlineFragment::new().text("a").inline(
        "mention",
        no_attrs(),
        InlineFragment::new().text("bc"),
    );
    d.insert_inline_with(5, "footnote", &no_attrs(), &content)
        .unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(9));
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See [fa[mb]m]f|[f[mc]m]f.");
    let second = ed.document().block(1).unwrap();
    assert_eq!(ed.selection(), Selection::caret(second.range.start + 3));
    assert_eq!(ed.document().inline_problems(), vec![]);
    check_inline(ed.document());
    ed.execute(Command::Undo).unwrap();
    assert_eq!(show(ed.document()), "See [fa[mbc]m]f.");
}

#[test]
fn enter_in_an_empty_footnote_splits_before_it() {
    let mut d = testing::fresh_with_schema(footnote_schema(|spec| spec));
    d.insert(1, "See .").unwrap();
    d.insert_inline(5, "footnote", &no_attrs()).unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(6));
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See |[f]f.");
    let second = ed.document().block(1).unwrap();
    assert_eq!(
        ed.selection(),
        Selection::caret(second.range.start + 2),
        "inside it"
    );
    check_inline(ed.document());
}

#[test]
fn a_footnote_that_refuses_to_split_refuses_enter() {
    let mut ed = footnote_editor(|spec| spec.on_split(OnSplit::Refuse), Selection::caret(8));
    let outcome = press(&mut ed, enter);
    assert!(
        matches!(outcome, Outcome::Rejected(Rejection::InlineSplit { .. })),
        "{outcome:?}"
    );
    assert_eq!(show(ed.document()), FOOTNOTE);
    assert_eq!(ed.selection(), Selection::caret(8));
}

#[test]
fn a_footnote_that_exits_splits_the_block_after_it() {
    let mut ed = footnote_editor(
        |spec| spec.on_split(OnSplit::ExitAfter),
        Selection::caret(8),
    );
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See [fnote]f|.");
    let second = ed.document().block(1).unwrap();
    assert_eq!(ed.selection(), Selection::caret(second.range.start + 1));
    check_inline(ed.document());
}

#[test]
fn enter_on_a_selected_footnote_splits_before_it_and_keeps_it_selected() {
    let mut ed = footnote_editor(|spec| spec, Selection::caret(5));
    let node = the(ed.document(), "footnote");
    ed.set_selection(Selection::inline(&node)).unwrap();
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See |[fnote]f.");
    let moved = the(ed.document(), "footnote");
    assert_eq!(moved.id, node.id);
    assert_eq!(ed.selection(), Selection::inline(&moved));
}

#[test]
fn enter_in_bold_text_makes_tokens_with_no_formatting() {
    let mut ed = footnote_editor(|spec| spec, Selection::new(1, 12));
    ed.execute(Command::ToggleFormat(Mark::flag("bold")))
        .unwrap();
    ed.set_selection(Selection::caret(8)).unwrap();
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See [fno]f|[fte]f.");
    let d = ed.document();
    let nodes = d.inline_nodes();
    assert_eq!(nodes.len(), 2);
    for node in &nodes {
        for pos in [node.open, node.close] {
            assert_eq!(d.marks_at(pos), Default::default(), "the token at {pos}");
        }
        for pos in node.content().start..node.content().end {
            assert!(d.marks_at(pos).contains(&Mark::flag("bold")), "{pos}");
        }
    }
    check_inline(ed.document());
}

#[test]
fn enter_in_a_marked_atom_node_keeps_the_mark_on_both_halves() {
    let mut ed = footnote_editor(|spec| spec.atom(true), Selection::new(1, 12));
    ed.execute(Command::ToggleFormat(Mark::flag("bold")))
        .unwrap();
    ed.set_selection(Selection::caret(8)).unwrap();
    press(&mut ed, enter);
    assert_eq!(show(ed.document()), "See [fno]f|[fte]f.");
    let d = ed.document();
    let nodes = d.inline_nodes();
    assert_eq!(nodes.len(), 2);
    for node in &nodes {
        for pos in [node.open, node.close] {
            assert!(
                d.marks_at(pos).contains(&Mark::flag("bold")),
                "the token at {pos}"
            );
        }
    }
    check_inline(ed.document());
    ed.set_selection(Selection::inline(&nodes[1])).unwrap();
    assert!(ed.is_mark_active(&Mark::flag("bold")));
    ed.execute(Command::Undo).unwrap();
    let node = the(ed.document(), "footnote");
    for pos in [node.open, node.close] {
        assert!(ed.document().marks_at(pos).contains(&Mark::flag("bold")));
    }
    check_inline(ed.document());
}

#[test]
fn a_rule_inserted_inside_a_footnote_leaves_two_footnotes() {
    let mut ed = footnote_editor(|spec| spec, Selection::caret(8));
    let id = the(ed.document(), "footnote").id;
    ed.execute(Command::InsertHorizontalRule).unwrap();
    let nodes = ed.document().inline_nodes();
    assert_eq!(nodes.len(), 2, "{}", show(ed.document()));
    assert_eq!(nodes[0].id, id);
    assert_ne!(nodes[1].id, id);
    assert_eq!(ed.document().inline_problems(), vec![]);
    check_inline(ed.document());
    let mut ed = footnote_editor(|spec| spec.on_split(OnSplit::Refuse), Selection::caret(8));
    let outcome = ed.execute(Command::InsertHorizontalRule).unwrap();
    assert!(
        matches!(outcome, Outcome::Rejected(Rejection::InlineSplit { .. })),
        "{outcome:?}"
    );
    assert_eq!(show(ed.document()), FOOTNOTE);
}

#[test]
fn a_word_deletion_stops_at_a_token() {
    let mut d = testing::fresh_with_schema(footnote_schema(|spec| spec));
    d.insert(1, "See .").unwrap();
    d.insert_inline_with(
        5,
        "footnote",
        &no_attrs(),
        &InlineFragment::new().text("a note"),
    )
    .unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(12));
    ed.execute(Command::DeleteBackward(Granularity::Word))
        .unwrap();
    assert_eq!(show(ed.document()), "See [fa ]f.");
    ed.execute(Command::DeleteBackward(Granularity::Word))
        .unwrap();
    assert_eq!(show(ed.document()), "See [f]f.");
    ed.execute(Command::DeleteBackward(Granularity::Word))
        .unwrap();
    assert_eq!(show(ed.document()), "See [f]f.", "the inner edge");
    let mut ed = footnote_editor(|spec| spec, Selection::caret(1));
    ed.execute(Command::DeleteForward(Granularity::Word))
        .unwrap();
    assert_eq!(show(ed.document()), " [fnote]f.");
}

#[test]
fn typing_over_a_range_into_a_footnote_keeps_the_footnote() {
    let mut ed = footnote_editor(|spec| spec, Selection::new(3, 8));
    ed.execute(Command::InsertText("z".into())).unwrap();
    assert_eq!(show(ed.document()), "Sez[fte]f.");
    assert_eq!(ed.selection(), Selection::caret(4));
    check_inline(ed.document());
}

fn lone_member_editor(caret: Selection) -> Editor {
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::flag("reference").atomic())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("member")
                .content("reference text*")
                .unwrap(),
        )
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "abcd").unwrap();
    d.insert_inline_with(3, "member", &no_attrs(), &member("Smith", "xy"))
        .unwrap();
    editor(testing::without_history(&mut d), caret)
}

#[test]
fn what_replaces_a_range_widened_to_a_node_goes_where_the_node_stood() {
    let reference = || Command::InsertAtom {
        family: "reference".into(),
        meta: Payload::new().with("text", "Jones"),
    };
    let cases: [(Command, &str, usize); 7] = [
        (Command::InsertText("z".into()), "abzcd", 4),
        (
            Command::Paste(proseframe::engine::ClipboardPayload::plain("z")),
            "abzcd",
            4,
        ),
        (
            Command::Paste(proseframe::engine::ClipboardPayload::plain("z\n\nw")),
            "abz|wcd",
            6,
        ),
        (Command::SplitBlock, "ab|cd", 4),
        (reference(), "ab◆cd", 4),
        (Command::InsertHorizontalRule, "ab||cd", 5),
        (
            Command::InsertTable {
                rows: 1,
                cols: 1,
                header_row: false,
            },
            "ab||cd",
            4,
        ),
    ];
    for (command, after, caret) in cases {
        let mut ed = lone_member_editor(Selection::new(4, 7));
        assert_eq!(show(ed.document()), "ab[m◆xy]mcd");
        let outcome = ed.execute(command.clone()).unwrap();
        assert!(
            matches!(outcome, Outcome::Applied(_)),
            "{command:?}: {outcome:?}"
        );
        assert_eq!(show(ed.document()), after, "{command:?}");
        assert_eq!(ed.selection(), Selection::caret(caret), "{command:?}");
        check_inline(ed.document());
    }
}

#[test]
fn an_input_method_over_a_selected_member_composes_in_the_group() {
    let mut ed = references_editor(|g| g, Selection::caret(11));
    let first = the_member(ed.document(), 0);
    ed.set_selection(Selection::inline(&first)).unwrap();
    ed.begin_composition().unwrap();
    ed.update_composition("é", 1).unwrap();
    ed.end_composition().unwrap();
    assert_eq!(show(ed.document()), "As [gsee é[m◆]m]g.");
    check_inline(ed.document());
}

#[test]
fn a_split_footnote_merged_with_a_peers_typing_reads_the_same_on_both() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut ed = footnote_editor(|spec| spec, Selection::caret(8));
    let mut peer = ed.document_mut().fork().unwrap();
    press(&mut ed, enter);
    peer.insert(9, "x").unwrap();
    let mut mine = ed.into_document();
    common::sync(&mut mine, &mut peer);
    assert_eq!(mine.inline_nodes().len(), peer.inline_nodes().len());
    assert_eq!(show(&mine), show(&peer));
    assert_eq!(mine.inline_problems(), peer.inline_problems());
    check_inline(&mine);
    check_inline(&peer);
}

fn entry_editor(atom_first: bool, selection: Selection) -> Editor {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("ref").atomic()).unwrap();
    let name = if atom_first { "ref text*" } else { "text*" };
    schema
        .add_inline(InlineSpec::container("name").content(name).unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("entry")
                .content("name text*")
                .unwrap()
                .caret_where_text_allowed(true),
        )
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "See .").unwrap();
    let name = if atom_first {
        InlineFragment::new()
            .atom("ref", Payload::new())
            .text("Lee")
    } else {
        InlineFragment::new().text("Lee")
    };
    let content = InlineFragment::new()
        .inline("name", no_attrs(), name)
        .text(", p. 9");
    d.insert_inline_with(5, "entry", &no_attrs(), &content)
        .unwrap();
    editor(testing::without_history(&mut d), selection)
}

#[test]
fn a_kept_child_that_may_be_empty_keeps_its_tokens_and_loses_its_text() {
    let range = Selection::Text {
        anchor: 2,
        head: 13,
        anchor_inner: 0,
        head_inner: 0,
    };
    let mut ed = entry_editor(false, range);
    assert_eq!(show(ed.document()), "See [e[nLee]n, p. 9]e.");
    let name = the(ed.document(), "name").id;
    backspace(&mut ed);
    assert_eq!(show(ed.document()), "S[e[n]np. 9]e.");
    check_inline(ed.document());
    let kept = the(ed.document(), "name");
    assert_eq!(kept.id, name, "the old name, not a new one");
    assert!(kept.content().is_empty());
    assert!(
        ed.document()
            .inline_content_valid(&the(ed.document(), "entry"))
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(show(ed.document()), "See [e[nLee]n, p. 9]e.");
}

#[test]
fn a_kept_child_that_may_not_be_empty_stays_whole() {
    let range = Selection::Text {
        anchor: 2,
        head: 14,
        anchor_inner: 0,
        head_inner: 0,
    };
    let mut ed = entry_editor(true, range);
    assert_eq!(show(ed.document()), "See [e[n◆Lee]n, p. 9]e.");
    backspace(&mut ed);
    assert_eq!(show(ed.document()), "S[e[n◆Lee]np. 9]e.");
    check_inline(ed.document());
}

fn list_editor(selection: Selection) -> Editor {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("name").content("text*").unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("entry")
                .content("name text*")
                .unwrap()
                .caret_where_text_allowed(true),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("list")
                .content("(text* entry)+")
                .unwrap()
                .caret_where_text_allowed(true),
        )
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "See .").unwrap();
    let entry = |name: &str, suffix: &str| {
        let content =
            InlineFragment::new().inline("name", no_attrs(), InlineFragment::new().text(name));
        if suffix.is_empty() {
            content
        } else {
            content.text(suffix)
        }
    };
    let content = InlineFragment::new()
        .inline("entry", no_attrs(), entry("Lee", ", p. 9"))
        .text(" and ")
        .inline("entry", no_attrs(), entry("Quinn", ""));
    d.insert_inline_with(5, "list", &no_attrs(), &content)
        .unwrap();
    editor(testing::without_history(&mut d), selection)
}

#[test]
fn a_range_across_two_nodes_inside_a_node_keeps_their_tokens_and_deletes_the_rest() {
    let mut ed = list_editor(Selection::Text {
        anchor: 14,
        head: 28,
        anchor_inner: 0,
        head_inner: 0,
    });
    assert_eq!(
        show(ed.document()),
        "See [l[e[nLee]n, p. 9]e and [e[nQuinn]n]e]l."
    );
    backspace(&mut ed);
    assert_eq!(show(ed.document()), "See [l[e[nLee]n, ]e[e[ninn]n]e]l.");
    check_inline(ed.document());
    for node in ed.document().inline_nodes() {
        assert!(ed.document().inline_content_valid(&node), "{}", node.id);
    }
    assert_eq!(ed.selection(), Selection::caret(14));
    ed.execute(Command::Undo).unwrap();
    assert_eq!(
        show(ed.document()),
        "See [l[e[nLee]n, p. 9]e and [e[nQuinn]n]e]l."
    );
}
