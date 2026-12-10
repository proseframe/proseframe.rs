use crate::support::no_attrs;
use std::rc::Rc;

use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::engine::{
    Command, Direction, Editor, MoveUnit, Outcome, Rejection, Selection, Stop, SurfaceConfig,
    TextUnit,
};
use proseframe::model::testing;
use proseframe::model::{
    Contents, Document, InlineFragment, InlineRef, InlineSpec, MarkSpec, Payload, Range, Schema,
    TokenBoundary, TokenRole, TokenSide,
};

fn references_schema(caret_rules: bool) -> Schema {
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
                .caret_where_text_allowed(caret_rules),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .content("(text* member)+")
                .unwrap()
                .caret_where_text_allowed(caret_rules)
                .selection_covers_whole(true),
        )
        .unwrap();
    schema
}

fn member(reference: &str, suffix: &str) -> InlineFragment {
    InlineFragment::new()
        .atom("reference", Payload::new().with("text", reference))
        .text(suffix)
}

fn references_doc(schema: Schema) -> (Document, InlineRef) {
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "As shown .").unwrap();
    let content = InlineFragment::new()
        .text("see ")
        .inline("member", no_attrs(), member("Smith, 2020", ", p. 41"))
        .inline("member", no_attrs(), member("Perry, 2021", ""));
    let id = d
        .insert_inline_with(10, "group", &no_attrs(), &content)
        .unwrap();
    let group = d.inline(&id).unwrap();
    (testing::without_history(&mut d), group)
}

fn editor(doc: Document, selection: Selection) -> Editor {
    let mut ed = Editor::with_document(doc, SurfaceConfig::rich_text());
    ed.set_selection(selection).unwrap();
    ed
}

fn press(ed: &mut Editor, unit: MoveUnit, forward: bool, extend: bool) -> Outcome {
    let direction = if forward {
        Direction::Forward
    } else {
        Direction::Backward
    };
    ed.execute(Command::MoveBy {
        unit,
        direction,
        extend,
    })
    .unwrap()
}

fn right(ed: &mut Editor) {
    press(ed, MoveUnit::Grapheme, true, false);
}

fn left(ed: &mut Editor) {
    press(ed, MoveUnit::Grapheme, false, false);
}

fn stop(selection: &Selection) -> Option<Stop> {
    match *selection {
        Selection::Text { anchor, head, .. } if anchor == head => Some(Stop::Caret(head)),
        Selection::Node {
            pos,
            level: None,
            end,
        } => Some(Stop::Node { pos, end }),
        _ => None,
    }
}

fn show(ed: &Editor) -> String {
    let d = ed.document();
    let block = d.block(0).unwrap();
    let caret = ed.selection().is_collapsed().then(|| ed.selection().head());
    let mut out = String::new();
    for (k, ch) in d.block_text(0).unwrap_or_default().chars().enumerate() {
        let pos = block.range.start + 1 + k;
        if caret == Some(pos) {
            out.push('|');
        }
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
    if caret == Some(block.range.end) {
        out.push('|');
    }
    out
}

fn typing_lands_in(ed: &Editor, pos: usize) -> String {
    ed.document()
        .inline_at(pos)
        .first()
        .map_or("-".to_owned(), |node| node.family().to_owned())
}

fn the_walk(o: usize) -> Vec<(Stop, &'static str)> {
    let caret = |k: usize| Stop::Caret(o + k);
    let node = |k: usize| Stop::Node {
        pos: o + k,
        end: o + k + 1,
    };
    vec![
        (caret(1), "group"),
        (caret(2), "group"),
        (caret(3), "group"),
        (caret(4), "group"),
        (caret(5), "group"),
        (node(6), ""),
        (caret(7), "member"),
        (caret(8), "member"),
        (caret(9), "member"),
        (caret(10), "member"),
        (caret(11), "member"),
        (caret(12), "member"),
        (caret(13), "member"),
        (caret(14), "member"),
        (caret(15), "group"),
        (node(16), ""),
        (caret(17), "member"),
        (caret(19), "-"),
    ]
}

#[test]
fn a_group_of_references_takes_one_press_per_visible_thing() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    assert_eq!(group.close, o + 18);
    let mut ed = editor(doc, Selection::caret(o));
    assert_eq!(show(&ed), "As shown |[gsee [m◆, p. 41]m[m◆]m]g.");
    let walk = the_walk(o);
    assert_eq!(walk.len(), 18, "eighteen presses from outside to outside");
    let mut at = Stop::Caret(o);
    for (n, (want, lands)) in walk.iter().enumerate() {
        if let Stop::Caret(pos) = at {
            assert_eq!(
                ed.stops_around(pos).1,
                Some(*want),
                "stops_around before press {}",
                n + 1
            );
        }
        right(&mut ed);
        assert_eq!(
            stop(&ed.selection()),
            Some(*want),
            "press {}: {}",
            n + 1,
            show(&ed)
        );
        if let Stop::Caret(pos) = want {
            assert_eq!(typing_lands_in(&ed, *pos), *lands, "press {}", n + 1);
            assert!(ed.is_caret_stop(*pos));
        }
        at = *want;
    }
    let mut back: Vec<Stop> = walk.iter().map(|(s, _)| *s).rev().skip(1).collect();
    back.push(Stop::Caret(o));
    for (n, want) in back.iter().enumerate() {
        if let Stop::Caret(pos) = at {
            assert_eq!(
                ed.stops_around(pos).0,
                Some(*want),
                "stops_around before Left {}",
                n + 1
            );
        }
        left(&mut ed);
        assert_eq!(
            stop(&ed.selection()),
            Some(*want),
            "Left {}: {}",
            n + 1,
            show(&ed)
        );
        at = *want;
    }
}

#[test]
fn positions_where_the_content_takes_no_text_are_no_stops() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    let ed = editor(doc, Selection::caret(o));
    for refused in [o + 6, o + 16, o + 18] {
        assert!(!ed.is_caret_stop(refused), "at +{}", refused - o);
    }
    assert!(ed.is_caret_stop(o + 5) && ed.is_caret_stop(o + 15));
    let mut ed = ed;
    ed.set_selection(Selection::caret(o + 6)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(o + 5));
    ed.execute(Command::MoveTo {
        pos: o + 18,
        extend: false,
    })
    .unwrap();
    assert_eq!(
        ed.selection(),
        Selection::caret(o + 19),
        "from before, forward"
    );
    ed.execute(Command::MoveTo {
        pos: o + 18,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::caret(o + 17), "from after, back");
}

#[test]
fn by_default_every_position_inside_is_a_caret_and_each_token_one_press() {
    let (doc, group) = references_doc(references_schema(false));
    let o = group.open;
    let mut ed = editor(doc, Selection::caret(o));
    for pos in o..=o + 19 {
        let folded = pos == o + 6 || pos == o + 16;
        assert_eq!(ed.is_caret_stop(pos), !folded, "at +{}", pos - o);
    }
    let mut seen = Vec::new();
    for _ in 0..20 {
        right(&mut ed);
        seen.push(stop(&ed.selection()).unwrap());
    }
    let caret = |k: usize| Stop::Caret(o + k);
    let node = |k: usize| Stop::Node {
        pos: o + k,
        end: o + k + 1,
    };
    let mut want: Vec<Stop> = (1..=5).map(caret).collect();
    want.push(node(6));
    want.extend((7..=15).map(caret));
    want.push(node(16));
    want.extend([caret(17), caret(18), caret(19), caret(20)]);
    assert_eq!(seen, want);
}

#[test]
fn distinct_tokens_cost_a_press_each_and_typing_lands_on_the_side_it_is_on() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("mention").content("text*").unwrap())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab").unwrap();
    let id = d
        .insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
        .unwrap();
    let node = d.inline(&id).unwrap();
    assert_eq!((node.open, node.close), (2, 5));
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(1));
    let mut seen = Vec::new();
    for _ in 0..6 {
        right(&mut ed);
        seen.push(ed.selection().head());
    }
    assert_eq!(seen, vec![2, 3, 4, 5, 6, 7]);
    for (pos, typed, want) in [
        (2, "O", "aO[mxy]mb"),
        (3, "I", "a[mIxy]mb"),
        (5, "E", "a[mxyE]mb"),
        (6, "A", "a[mxy]mAb"),
    ] {
        let mut e = editor(ed.document().scratch_copy(), Selection::caret(pos));
        e.execute(Command::InsertText(typed.into())).unwrap();
        assert_eq!(show(&e).replace('|', ""), want, "typed at {pos}");
    }
}

#[test]
fn a_merge_token_folds_on_the_side_it_prefers_or_the_only_valid_one() {
    for (prefer, stop_at, lands) in [
        (TokenSide::Outside, 2, "-"),
        (TokenSide::Inside, 3, "mention"),
    ] {
        let mut schema = Schema::builtin();
        schema
            .add_inline(
                InlineSpec::container("mention")
                    .content("text*")
                    .unwrap()
                    .boundaries(TokenBoundary::Merge { prefer }, TokenBoundary::Distinct),
            )
            .unwrap();
        let mut d = testing::fresh_with_schema(schema);
        d.insert(1, "ab").unwrap();
        d.insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
            .unwrap();
        let mut ed = editor(testing::without_history(&mut d), Selection::caret(2));
        assert_eq!(ed.selection(), Selection::caret(stop_at), "{prefer:?}");
        assert!(!ed.is_caret_stop(if stop_at == 2 { 3 } else { 2 }));
        assert_eq!(typing_lands_in(&ed, stop_at), lands);
        ed.set_selection(Selection::caret(1)).unwrap();
        right(&mut ed);
        assert_eq!(ed.selection(), Selection::caret(stop_at));
        right(&mut ed);
        assert_eq!(ed.selection(), Selection::caret(4), "{prefer:?}");
        left(&mut ed);
        assert_eq!(ed.selection(), Selection::caret(stop_at));
        left(&mut ed);
        assert_eq!(ed.selection(), Selection::caret(1));
    }
}

#[test]
fn an_atom_inside_a_node_is_selected_then_passed() {
    let (doc, group) = references_doc(references_schema(false));
    let o = group.open;
    let mut ed = editor(doc, Selection::caret(o + 7));
    left(&mut ed);
    assert_eq!(
        stop(&ed.selection()),
        Some(Stop::Node {
            pos: o + 6,
            end: o + 7
        })
    );
    right(&mut ed);
    assert_eq!(ed.selection(), Selection::caret(o + 7));
    press(&mut ed, MoveUnit::Grapheme, false, true);
    assert_eq!(ed.selection(), Selection::new(o + 7, o + 5));
}

#[test]
fn shift_into_a_node_that_covers_whole_crosses_it_and_back_out_lets_it_go() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    let end = group.close + 1;
    let mut ed = editor(doc, Selection::caret(o));
    press(&mut ed, MoveUnit::Grapheme, true, true);
    assert_eq!(
        ed.selection(),
        Selection::new(o, end),
        "one press takes the group"
    );
    press(&mut ed, MoveUnit::Grapheme, true, true);
    assert_eq!(ed.selection(), Selection::new(o, end + 1), "then the `.`");
    press(&mut ed, MoveUnit::Grapheme, false, true);
    press(&mut ed, MoveUnit::Grapheme, false, true);
    assert_eq!(ed.selection(), Selection::caret(o), "and back, whole");
    ed.set_selection(Selection::caret(end)).unwrap();
    press(&mut ed, MoveUnit::Grapheme, false, true);
    assert_eq!(ed.selection(), Selection::new(end, o));
    ed.set_selection(Selection::caret(o - 2)).unwrap();
    ed.execute(Command::MoveTo {
        pos: o + 3,
        extend: true,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::new(o - 2, end));
    ed.set_selection(Selection::new(o + 3, end + 1)).unwrap();
    assert_eq!(
        ed.selection(),
        Selection::new(o, end + 1),
        "the anchor goes out"
    );
    ed.set_selection(Selection::new(o + 2, o + 10)).unwrap();
    assert_eq!(ed.selection(), Selection::new(o + 2, o + 10));
}

#[test]
fn by_default_a_range_may_cover_part_of_a_node() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("mention").content("text*").unwrap())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab").unwrap();
    d.insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
        .unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(2));
    press(&mut ed, MoveUnit::Grapheme, true, true);
    assert_eq!(ed.selection(), Selection::new(2, 3), "the open token alone");
    press(&mut ed, MoveUnit::Grapheme, true, true);
    assert_eq!(ed.selection(), Selection::new(2, 4));
}

#[test]
fn an_inline_container_is_node_selected_by_its_open_token() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    let mut ed = editor(doc, Selection::caret(o));
    let out = ed
        .execute(Command::SelectNode {
            pos: o,
            level: None,
        })
        .unwrap();
    assert!(out.rejection().is_none(), "{out:?}");
    assert_eq!(ed.selection(), Selection::inline(&group));
    assert_eq!(ed.selection().range(), group.range());
    assert_eq!(ed.document().selection(), Some(group.range()));
    for (forward, extend, want) in [
        (true, false, group.close + 1),
        (false, false, o),
        (true, true, group.close + 1),
        (false, true, o),
    ] {
        ed.set_selection(Selection::inline(&group)).unwrap();
        press(&mut ed, MoveUnit::Grapheme, forward, extend);
        assert_eq!(ed.selection(), Selection::caret(want), "{forward} {extend}");
    }
    for pos in [group.close, o + 1] {
        let out = ed
            .execute(Command::SelectNode { pos, level: None })
            .unwrap();
        assert!(matches!(out, Outcome::Rejected(Rejection::NotThisHandler)));
    }
}

#[test]
fn typing_over_a_selected_inline_container_replaces_it_and_backspace_deletes_it() {
    let (doc, group) = references_doc(references_schema(true));
    let mut ed = editor(doc.scratch_copy(), Selection::inline(&group));
    ed.execute(Command::InsertText("z".into())).unwrap();
    assert_eq!(show(&ed), "As shown z|.");
    let mut ed = editor(doc, Selection::inline(&group));
    ed.execute(Command::DeleteBackward(
        proseframe::engine::Granularity::Grapheme,
    ))
    .unwrap();
    assert_eq!(show(&ed), "As shown |.");
    ed.execute(Command::Undo).unwrap();
    let group = ed.document().inline_nodes()[0].clone();
    assert_eq!(ed.selection(), Selection::inline(&group));
}

#[test]
fn selecting_the_parent_from_a_members_text_takes_the_member_then_the_group() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    let members: Vec<InlineRef> = doc
        .inline_nodes()
        .into_iter()
        .filter(|n| n.family() == "member")
        .collect();
    let mut ed = editor(doc, Selection::caret(o + 9));
    ed.execute(Command::SelectParentBlock).unwrap();
    assert_eq!(ed.selection(), Selection::inline(&members[0]));
    ed.execute(Command::SelectParentBlock).unwrap();
    assert_eq!(ed.selection(), Selection::inline(&group));
    ed.execute(Command::SelectParentBlock).unwrap();
    let paragraph = ed.document().block(0).unwrap();
    assert_eq!(ed.selection().range().end, paragraph.range.end);
    ed.set_selection(Selection::node(o + 16)).unwrap();
    ed.execute(Command::SelectParentBlock).unwrap();
    assert_eq!(ed.selection(), Selection::inline(&members[1]));
}

#[test]
fn a_type_that_is_not_selectable_is_never_node_selected() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("mention")
                .content("text*")
                .unwrap()
                .selectable(false),
        )
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab").unwrap();
    d.insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
        .unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(4));
    let out = ed
        .execute(Command::SelectNode {
            pos: 2,
            level: None,
        })
        .unwrap();
    assert!(matches!(out, Outcome::Rejected(Rejection::NotThisHandler)));
    ed.set_selection(Selection::Node {
        pos: 2,
        level: None,
        end: 6,
    })
    .unwrap();
    assert!(ed.selection().is_collapsed(), "resolved to a caret");
    ed.set_selection(Selection::caret(4)).unwrap();
    ed.execute(Command::SelectParentBlock).unwrap();
    assert!(matches!(ed.selection(), Selection::Text { .. }));
    assert_eq!(ed.selection().range().end, 7);
}

#[test]
fn exit_inline_leaves_the_innermost_node_on_the_nearest_stop() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    let end = group.close + 1;
    let mut ed = editor(doc, Selection::caret(o + 10));
    let exit = |ed: &mut Editor, forward| ed.execute(Command::ExitInline { forward }).unwrap();
    exit(&mut ed, true);
    assert_eq!(ed.selection(), Selection::caret(o + 15));
    exit(&mut ed, true);
    assert_eq!(ed.selection(), Selection::caret(end));
    let out = exit(&mut ed, true);
    assert!(matches!(out, Outcome::Rejected(Rejection::NotThisHandler)));
    ed.set_selection(Selection::caret(o + 17)).unwrap();
    exit(&mut ed, true);
    assert_eq!(ed.selection(), Selection::caret(end));
    ed.set_selection(Selection::caret(o + 9)).unwrap();
    exit(&mut ed, false);
    assert_eq!(ed.selection(), Selection::caret(o + 5));
    ed.set_selection(Selection::inline(&group)).unwrap();
    exit(&mut ed, false);
    assert_eq!(ed.selection(), Selection::caret(o));
    ed.set_selection(Selection::node(o + 6)).unwrap();
    exit(&mut ed, true);
    assert_eq!(ed.selection(), Selection::caret(o + 15));
}

#[test]
fn an_atom_type_is_selected_by_an_arrow_and_passed_by_the_next() {
    for selectable in [true, false] {
        let mut schema = Schema::builtin();
        schema
            .add_inline(
                InlineSpec::container("footnote")
                    .content("text*")
                    .unwrap()
                    .atom(true)
                    .selectable(selectable),
            )
            .unwrap();
        let mut d = testing::fresh_with_schema(schema);
        d.insert(1, "abcd").unwrap();
        let id = d
            .insert_inline_with(
                3,
                "footnote",
                &no_attrs(),
                &InlineFragment::new().text("xy"),
            )
            .unwrap();
        let node = d.inline(&id).unwrap();
        let mut ed = editor(testing::without_history(&mut d), Selection::caret(3));
        right(&mut ed);
        if selectable {
            assert_eq!(ed.selection(), Selection::inline(&node));
            right(&mut ed);
        }
        assert_eq!(ed.selection(), Selection::caret(7), "past it");
        left(&mut ed);
        if selectable {
            assert_eq!(ed.selection(), Selection::inline(&node));
            left(&mut ed);
        }
        assert_eq!(ed.selection(), Selection::caret(3));
        press(&mut ed, MoveUnit::Grapheme, true, true);
        assert_eq!(ed.selection(), Selection::new(3, 7));
        ed.set_selection(Selection::caret(5)).unwrap();
        right(&mut ed);
        assert_eq!(ed.selection(), Selection::caret(6));
    }
}

struct Fixed(Vec<HiddenRange>);

impl HiddenText for Fixed {
    fn hidden(&self, _: &Contents) -> Vec<HiddenRange> {
        self.0.clone()
    }
}

#[test]
fn a_broken_token_is_stepped_over_as_no_character() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("mention").content("text*").unwrap())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab").unwrap();
    let id = d
        .insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
        .unwrap();
    d.delete(5..6).unwrap();
    assert!(d.inline(&id).is_none());
    assert!(!d.inline_token_at(2).unwrap().paired);
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(1));
    let mut seen = Vec::new();
    for _ in 0..4 {
        right(&mut ed);
        seen.push(ed.selection().head());
    }
    assert_eq!(seen, vec![2, 4, 5, 6]);
    assert!(!ed.is_caret_stop(3));
    ed.set_selection(Selection::caret(3)).unwrap();
    assert_eq!(ed.selection(), Selection::caret(2));
}

#[test]
fn a_hidden_token_is_stepped_over_with_its_neighbor() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("mention").content("text*").unwrap())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab").unwrap();
    d.insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
        .unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(1));
    ed.set_hidden_text("open", Rc::new(Fixed(vec![HiddenRange::omitted(2..3)])));
    let mut seen = Vec::new();
    for _ in 0..4 {
        right(&mut ed);
        seen.push(ed.selection().head());
    }
    assert_eq!(seen, vec![2, 4, 5, 6]);
    assert!(!ed.is_caret_stop(3));
}

fn mention_doc(boundary: TokenBoundary) -> Document {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("mention")
                .content("text*")
                .unwrap()
                .boundaries(boundary, boundary),
        )
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab cd").unwrap();
    d.wrap_inline(4..5, "mention", &no_attrs()).unwrap();
    testing::without_history(&mut d)
}

#[test]
fn a_token_a_press_crosses_is_a_word_boundary_and_a_folded_one_is_not() {
    let mut ed = editor(mention_doc(TokenBoundary::Distinct), Selection::caret(1));
    let mut ends = Vec::new();
    for _ in 0..3 {
        press(&mut ed, MoveUnit::Word, true, false);
        ends.push(ed.selection().head());
    }
    assert_eq!(ends, vec![3, 6, 8]);
    ed.execute(Command::SelectUnit {
        pos: 5,
        unit: TextUnit::Word,
    })
    .unwrap();
    assert_eq!(ed.selection().range(), Range::new(5, 6), "the `c` alone");
    let mut ed = editor(
        mention_doc(TokenBoundary::Merge {
            prefer: TokenSide::Outside,
        }),
        Selection::caret(1),
    );
    let mut ends = Vec::new();
    for _ in 0..2 {
        press(&mut ed, MoveUnit::Word, true, false);
        ends.push(ed.selection().head());
    }
    assert_eq!(ends, vec![3, 8]);
    press(&mut ed, MoveUnit::Word, false, false);
    assert_eq!(
        ed.selection().head(),
        4,
        "the word starts at the fold's stop"
    );
    ed.execute(Command::SelectUnit {
        pos: 5,
        unit: TextUnit::Word,
    })
    .unwrap();
    assert_eq!(
        ed.selection().range(),
        Range::new(4, 8),
        "`cd`, tokens and all"
    );
}

#[test]
fn word_movement_lands_on_stops_in_a_group_of_references() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    let mut ed = editor(doc, Selection::caret(o));
    let mut ends = Vec::new();
    for _ in 0..5 {
        press(&mut ed, MoveUnit::Word, true, false);
        ends.push(ed.selection().head() - o);
    }
    assert_eq!(ends, vec![4, 7, 10, 14, 17]);
    press(&mut ed, MoveUnit::Word, false, false);
    assert_eq!(
        ed.selection().head() - o,
        15,
        "Perry's reference starts at the fold's stop"
    );
}

#[test]
fn a_word_move_from_a_labels_end_crosses_its_folded_close() {
    let outward = TokenBoundary::Merge {
        prefer: TokenSide::Outside,
    };
    let inward = TokenBoundary::Merge {
        prefer: TokenSide::Inside,
    };
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("label")
                .content("text*")
                .unwrap()
                .boundaries(TokenBoundary::Distinct, outward)
                .caret_where_text_allowed(true),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("member")
                .content("label text*")
                .unwrap()
                .boundaries(outward, inward)
                .caret_where_text_allowed(true),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("group")
                .content("(text* member)+")
                .unwrap()
                .boundaries(outward, TokenBoundary::Distinct)
                .caret_where_text_allowed(true),
        )
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "As  shows.").unwrap();
    let label = InlineFragment::new().text("Smith 2020");
    let member = InlineFragment::new().inline("label", no_attrs(), label);
    let content = InlineFragment::new().inline("member", no_attrs(), member);
    let id = d
        .insert_inline_with(4, "group", &no_attrs(), &content)
        .unwrap();
    let group = d.inline(&id).unwrap();
    let doc = testing::without_history(&mut d);
    let end = doc.block(0).unwrap().range.end;
    let mut ed = editor(doc, Selection::caret(group.open));
    let mut heads = vec![ed.selection().head()];
    for _ in 0..4 {
        press(&mut ed, MoveUnit::Word, true, false);
        heads.push(ed.selection().head());
    }
    let o = group.open;
    assert_eq!(heads, vec![o, o + 8, o + 14, group.close + 7, end]);
    let mut back = Vec::new();
    for _ in 0..4 {
        press(&mut ed, MoveUnit::Word, false, false);
        back.push(ed.selection().head());
    }
    assert_eq!(back, vec![group.close + 2, o + 9, o + 3, 1]);
}

#[test]
fn a_composition_at_each_side_of_a_token_composes_on_that_side() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("mention").content("text*").unwrap())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "ab").unwrap();
    d.insert_inline_with(2, "mention", &no_attrs(), &InlineFragment::new().text("xy"))
        .unwrap();
    let doc = testing::without_history(&mut d);
    for (pos, want) in [
        (2, "aé[mxy]mb"),
        (3, "a[méxy]mb"),
        (5, "a[mxyé]mb"),
        (6, "a[mxy]méb"),
    ] {
        let mut ed = editor(doc.scratch_copy(), Selection::caret(pos));
        ed.begin_composition().unwrap();
        ed.update_composition("e", 1).unwrap();
        ed.update_composition("é", 1).unwrap();
        ed.end_composition().unwrap();
        assert_eq!(show(&ed).replace('|', ""), want, "composed at {pos}");
        assert_eq!(ed.selection(), Selection::caret(pos + 1));
    }
}

#[test]
fn a_composition_at_a_stop_in_a_group_composes_where_typing_would() {
    let (doc, group) = references_doc(references_schema(true));
    let o = group.open;
    for (pos, lands) in [(o + 5, "group"), (o + 7, "member")] {
        let mut ed = editor(doc.scratch_copy(), Selection::caret(pos));
        ed.begin_composition().unwrap();
        ed.update_composition("ü", 1).unwrap();
        ed.end_composition().unwrap();
        let typed = ed.selection().head() - 1;
        assert_eq!(typing_lands_in(&ed, typed), lands);
        assert_eq!(ed.document().inline_problems(), vec![]);
    }
}

fn field_line() -> (Editor, InlineRef) {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("field").content("text*").unwrap())
        .unwrap();
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "Ada Lovelace · Notes").unwrap();
    let id = d.wrap_inline(1..13, "field", &no_attrs()).unwrap();
    let field = d.inline(&id).unwrap();
    assert_eq!((field.open, field.close), (1, 14));
    (
        editor(testing::without_history(&mut d), Selection::caret(13)),
        field,
    )
}

#[test]
fn every_edge_of_a_field_has_two_stops_from_inside_and_from_outside() {
    let (mut ed, field) = field_line();
    right(&mut ed);
    assert_eq!(ed.selection(), Selection::caret(field.close));
    assert_eq!(typing_lands_in(&ed, field.close), "field");
    right(&mut ed);
    assert_eq!(ed.selection(), Selection::caret(field.close + 1));
    assert_eq!(typing_lands_in(&ed, field.close + 1), "-");
    right(&mut ed);
    assert_eq!(ed.selection(), Selection::caret(field.close + 2));
    left(&mut ed);
    assert_eq!(typing_lands_in(&ed, ed.selection().head()), "-");
    left(&mut ed);
    assert_eq!(ed.selection(), Selection::caret(field.close));
    ed.execute(Command::InsertText("s".into())).unwrap();
    assert_eq!(show(&ed), "[fAda Lovelaces|]f · Notes");
}

#[test]
fn typing_at_a_fields_edges_stays_on_the_side_it_started_character_after_character() {
    let (ed, field) = field_line();
    let mut inside = editor(ed.document().scratch_copy(), Selection::caret(field.close));
    for c in ["-", "K", "i", "n", "g"] {
        inside.execute(Command::InsertText(c.into())).unwrap();
    }
    assert_eq!(show(&inside), "[fAda Lovelace-King|]f · Notes");
    let mut outside = editor(
        ed.document().scratch_copy(),
        Selection::caret(field.close + 1),
    );
    outside.execute(Command::InsertText(",".into())).unwrap();
    assert_eq!(show(&outside), "[fAda Lovelace]f,| · Notes");
    let mut start = editor(
        ed.document().scratch_copy(),
        Selection::caret(field.open + 1),
    );
    start.execute(Command::InsertText("Lady ".into())).unwrap();
    assert_eq!(show(&start), "[fLady |Ada Lovelace]f · Notes");
    let mut before = editor(ed.document().scratch_copy(), Selection::caret(field.open));
    before.execute(Command::InsertText("By ".into())).unwrap();
    assert_eq!(show(&before), "By |[fAda Lovelace]f · Notes");
}
