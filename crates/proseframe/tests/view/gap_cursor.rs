use crate::harness;
use crate::view::view_rig;

use harness::Built;
use proseframe::adapter::front_end::paint::Step;
use proseframe::adapter::front_end::{ime, paint};
use proseframe::engine::{Access, Editor, Selection};
use proseframe::extension::PointerInput;
use proseframe::model::builtin;
use proseframe::view::Rect;
use proseframe::view::test_host::TestHost;
use proseframe::view::theme::Theme;
use view_rig::host_for;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn same_rect(a: Rect, b: Rect) -> bool {
    near(a.x, b.x) && near(a.y, b.y) && near(a.width, b.width) && near(a.height, b.height)
}

fn caret_steps(steps: &[Step]) -> Vec<paint::Quad> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Caret(q) => Some(*q),
            _ => None,
        })
        .collect()
}

fn blocks(editor: &Editor) -> Vec<(String, String)> {
    editor
        .document()
        .blocks()
        .map(|b| {
            (
                b.block.type_name.clone(),
                editor.document().block_text(b.index).unwrap_or_default(),
            )
        })
        .collect()
}

fn gap_drawn_wrong(host: &mut TestHost, expected: Rect) -> Vec<String> {
    let prepared = host.prepare();
    let mut wrong = Vec::new();
    if let Some(caret) = prepared.decorations.caret {
        wrong.push(format!("a gap cursor draws no text caret; drew {caret:?}"));
    }
    let Some(line) = prepared.decorations.gap_cursor else {
        wrong.push("the frame carries no gap cursor line".to_owned());
        return wrong;
    };
    if !same_rect(line, expected) {
        wrong.push(format!(
            "the gap cursor is a 20 x 1 line 2 px above the boundary: expected {expected:?}, drew {line:?}"
        ));
    }
    match caret_steps(&prepared.steps).as_slice() {
        [step] if same_rect(step.rect, line) && step.fill == Theme::light().caret => {}
        carets => wrong.push(format!(
            "one caret step, the gap's line in the caret's color: {carets:?}"
        )),
    }
    wrong
}

fn assert_gap_drawn(host: &mut TestHost, expected: Rect) {
    let wrong = gap_drawn_wrong(host, expected);
    assert!(wrong.is_empty(), "{}", wrong.join("; "));
}

#[test]
fn arrowing_left_from_a_rule_that_opens_the_document_makes_a_gap_cursor_drawn_as_a_line() {
    let mut host = host_for(&doc!(hr!(), p!("<a>aa")));
    host.key("left");
    assert_eq!(
        host.editor.selection(),
        Selection::node(0),
        "the first Left selects the rule"
    );
    host.key("left");
    assert_eq!(
        host.editor.selection(),
        Selection::gap(0, 0),
        "the second Left is the gap before the rule, at the document's level"
    );
    assert_gap_drawn(&mut host, Rect::new(0.0, -2.0, 20.0, 1.0));
}

#[test]
fn arrowing_right_past_a_rule_that_ends_the_document_makes_a_gap_cursor_after_it() {
    let mut host = host_for(&doc!(p!("aa<a>"), hr!()));
    host.key("right");
    assert!(matches!(host.editor.selection(), Selection::Node { .. }));
    host.key("right");
    let end = host.editor.document().len();
    assert_eq!(host.editor.selection(), Selection::gap(end, 0));
    let bottom = host.layout.content_height();
    assert_gap_drawn(&mut host, Rect::new(0.0, bottom, 20.0, 1.0));
}

#[test]
fn arrowing_down_between_two_rules_stops_at_the_gap_between_them() {
    let mut host = host_for(&doc!(p!("<a>aa"), hr!(), hr!(), p!("bb")));
    host.key("down");
    assert!(matches!(host.editor.selection(), Selection::Node { .. }));
    host.key("down");
    let second = host.editor.document().block(2).unwrap().range.start;
    assert_eq!(host.editor.selection(), Selection::gap(second, 0));
    let top = host.layout.block_bounds(2).y;
    assert_gap_drawn(&mut host, Rect::new(0.0, top - 2.0, 20.0, 1.0));
    host.key("down");
    assert_eq!(host.editor.selection(), Selection::node(second));
    host.key("down");
    assert!(host.editor.selection().is_collapsed());
}

#[test]
fn a_gap_inside_a_quote_is_drawn_at_the_quotes_inset() {
    let mut host = host_for(&doc!(blockquote!(hr!()), p!("<a>aa")));
    host.key("left");
    host.key("left");
    assert_eq!(
        host.editor.selection(),
        Selection::gap(0, 1),
        "the gap before the rule inside the quote, as the reference's `:36` has it"
    );
    let inset = host.layout.typography().quote_inset;
    assert_gap_drawn(&mut host, Rect::new(inset, -2.0, 20.0, 1.0));
}

#[test]
fn a_press_between_two_rules_makes_a_gap_cursor_and_a_press_on_a_rule_selects_it() {
    let mut host = host_for(&doc!(p!("aa"), hr!(), hr!(), p!("<a>bb")));
    let first = host.layout.block_bounds(1);
    let second = host.layout.block_bounds(2);
    let gap = host.layout.typography().block_gap;
    let between = (100.0, second.y - gap / 2.0);
    host.pointer(PointerInput::down(between));
    host.pointer(PointerInput::up(between));
    let boundary = host.editor.document().block(2).unwrap().range.start;
    assert_eq!(host.editor.selection(), Selection::gap(boundary, 0));
    assert_gap_drawn(&mut host, Rect::new(0.0, second.y - 2.0, 20.0, 1.0));
    let on_rule = (100.0, first.y + (first.height - gap) / 2.0);
    host.pointer(PointerInput::down(on_rule));
    host.pointer(PointerInput::up(on_rule));
    assert_eq!(
        host.editor.selection(),
        Selection::node(first_marker(&host.editor, 1))
    );
}

#[test]
fn a_press_between_two_rules_in_a_read_only_view_makes_no_gap_cursor() {
    let mut host = host_for(&doc!(p!("aa"), hr!(), hr!(), p!("<a>bb")));
    host.editor.set_access(Access::ReadOnly).unwrap();
    let second = host.layout.block_bounds(2);
    let gap = host.layout.typography().block_gap;
    let between = (100.0, second.y - gap / 2.0);
    host.pointer(PointerInput::down(between));
    host.pointer(PointerInput::up(between));
    assert!(
        !matches!(host.editor.selection(), Selection::Gap { .. }),
        "{:?}",
        host.editor.selection()
    );
}

#[test]
fn a_press_between_two_paragraphs_is_a_caret_not_a_gap() {
    let mut host = host_for(&doc!(p!("<a>aa"), p!("bb")));
    let second = host.layout.block_bounds(1);
    let gap = host.layout.typography().block_gap;
    let between = (100.0, second.y - gap / 2.0);
    host.pointer(PointerInput::down(between));
    host.pointer(PointerInput::up(between));
    assert!(host.editor.selection().is_collapsed());
}

fn first_marker(editor: &Editor, index: usize) -> usize {
    editor.document().block(index).unwrap().range.start
}

#[test]
fn typing_at_a_gap_cursor_starts_a_paragraph_there() {
    let mut host = host_for(&doc!(hr!(), p!("<a>aa")));
    host.key("left");
    host.key("left");
    assert!(host.type_text("x"));
    assert_eq!(
        blocks(&host.editor),
        vec![
            (builtin::PARAGRAPH.to_owned(), "x".to_owned()),
            (builtin::HORIZONTAL_RULE.to_owned(), String::new()),
            (builtin::PARAGRAPH.to_owned(), "aa".to_owned()),
        ]
    );
    assert_eq!(host.editor.selection(), Selection::caret(2));
    let prepared = host.prepare();
    assert!(prepared.decorations.gap_cursor.is_none());
    assert!(prepared.decorations.caret.is_some(), "a text caret again");
}

#[test]
fn enter_at_a_gap_cursor_makes_an_empty_paragraph_there() {
    let mut host = host_for(&doc!(p!("aa<a>"), hr!()));
    host.key("right");
    host.key("right");
    host.key("enter");
    assert_eq!(
        blocks(&host.editor),
        vec![
            (builtin::PARAGRAPH.to_owned(), "aa".to_owned()),
            (builtin::HORIZONTAL_RULE.to_owned(), String::new()),
            (builtin::PARAGRAPH.to_owned(), String::new()),
        ]
    );
    let last = host.editor.document().block(2).unwrap();
    assert_eq!(
        host.editor.selection(),
        Selection::caret(last.range.start + 1)
    );
}

#[test]
fn undo_after_typing_at_a_gap_brings_the_gap_cursor_back() {
    let mut host = host_for(&doc!(hr!(), p!("<a>aa")));
    host.key("left");
    host.key("left");
    assert!(host.type_text("x"));
    host.key("cmd-z");
    assert_eq!(
        blocks(&host.editor),
        vec![
            (builtin::HORIZONTAL_RULE.to_owned(), String::new()),
            (builtin::PARAGRAPH.to_owned(), "aa".to_owned()),
        ]
    );
    assert_eq!(
        host.editor.selection(),
        Selection::gap(0, 0),
        "the bookmark restores the gap"
    );
    assert_gap_drawn(&mut host, Rect::new(0.0, -2.0, 20.0, 1.0));
}

#[test]
fn backspace_at_a_gap_after_a_rule_selects_the_rule_and_a_gap_before_the_document_does_nothing() {
    let mut host = host_for(&doc!(hr!(), p!("<a>aa")));
    host.key("left");
    host.key("left");
    assert_eq!(host.editor.selection(), Selection::gap(0, 0));
    host.key("backspace");
    assert_eq!(
        host.editor.selection(),
        Selection::gap(0, 0),
        "nothing before the gap"
    );
    host.key("delete");
    assert_eq!(host.editor.selection(), Selection::node(0));
}

#[test]
fn a_gap_cursor_is_reported_collapsed_at_its_position() {
    let mut host = host_for(&doc!(p!("aa<a>"), hr!()));
    host.key("right");
    host.key("right");
    let end = host.editor.document().len();
    assert_eq!(ime::reported_selection(&host.editor), Selection::caret(end));
    let (range, backward) = ime::selected_range_utf16(&host.editor, &host.layout);
    assert!(range.is_empty());
    assert!(!backward);
}

#[test]
fn a_gap_at_a_table_is_drawn_at_its_boundary() {
    type Line = fn(&mut TestHost) -> ((usize, usize), Rect);
    let gaps: [(&str, Built, Line); 3] = [
        (
            "before a table",
            doc!(table!(tr!(td!(p!("<a>t1")))), hr!()),
            |host| {
                let table = host.layout.tables()[0].y;
                ((0, 0), Rect::new(0.0, table - 2.0, 20.0, 1.0))
            },
        ),
        (
            "after a table",
            doc!(table!(tr!(td!(p!("<a>t1")))), hr!(), p!("x")),
            |host| {
                let rule = host.layout.block_bounds(1);
                let pos = first_marker(&host.editor, 1);
                ((pos, 0), Rect::new(0.0, rule.y - 2.0, 20.0, 1.0))
            },
        ),
        (
            "opening a cell",
            doc!(p!("<a>x"), table!(tr!(td!(hr!(), p!("c"))))),
            |host| {
                let rule = host.layout.block_bounds(1);
                let pos = first_marker(&host.editor, 1);
                ((pos, 2), Rect::new(rule.x, rule.y - 2.0, 20.0, 1.0))
            },
        ),
    ];
    let wrong: Vec<String> = gaps
        .iter()
        .filter_map(|(what, built, line)| {
            let mut host = host_for(built);
            let ((pos, depth), expected) = line(&mut host);
            host.editor
                .set_selection(Selection::gap(pos, depth))
                .unwrap();
            let found = gap_drawn_wrong(&mut host, expected);
            (!found.is_empty()).then(|| format!("{what}: {}", found.join("; ")))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

mod framed {
    use std::rc::Rc;

    use proseframe::adapter::front_end::paint::Step;
    use proseframe::engine::Selection;
    use proseframe::extension::MeasureText;
    use proseframe::extension::node::{Insets, NodeInfo, NodeRef, NodeView};
    use proseframe::view::Rect;

    use proseframe::view::test_host::TestHost;

    use super::near;
    use crate::harness::Built;
    use crate::view::view_rig::host_for;

    const TOP: f32 = 12.0;
    const BOTTOM: f32 = 30.0;

    struct Card;

    impl NodeView for Card {
        fn insets(&self, _node: &NodeInfo<'_>, _text: &dyn MeasureText) -> Insets {
            Insets::new(24.0, 8.0, TOP, BOTTOM)
        }
    }

    fn setup(built: &Built) -> TestHost {
        let mut host = host_for(built);
        host.layout.set_node_view("aside", Rc::new(Card));
        host.layout.sync(host.editor.document());
        host.prepare();
        host
    }

    fn start(host: &TestHost, index: usize) -> usize {
        host.editor.document().block(index).unwrap().range.start
    }

    fn card(host: &mut TestHost, index: usize, level: usize) -> Rect {
        let node = NodeRef::container(start(host, index), level);
        host.layout
            .node_frame(&node)
            .expect("the aside has a frame")
    }

    struct Place {
        pos: usize,
        depth: usize,
        boundary: usize,
        top: f32,
        above: f32,
        below: f32,
    }

    fn rise(host: &TestHost) -> f32 {
        host.layout.typography().gap_cursor.rise
    }

    #[test]
    fn the_line_stands_in_its_parents_flow_around_cards() {
        type Where = fn(&mut TestHost) -> Place;
        let gaps: [(&str, Built, Where); 5] = [
            (
                "between two cards",
                doc!(aside!(p!("first")), aside!(p!("second"))),
                |host| {
                    let first = card(host, 0, 0);
                    let second = card(host, 1, 0);
                    Place {
                        pos: start(host, 1),
                        depth: 0,
                        boundary: 1,
                        top: second.y - rise(host),
                        above: first.bottom(),
                        below: second.y,
                    }
                },
            ),
            (
                "before nested cards",
                doc!(aside!(hr!()), aside!(aside!(p!("inner")))),
                |host| {
                    let before = card(host, 0, 0);
                    let outer = card(host, 1, 0);
                    Place {
                        pos: start(host, 1),
                        depth: 0,
                        boundary: 1,
                        top: outer.y - rise(host),
                        above: before.bottom(),
                        below: outer.y,
                    }
                },
            ),
            (
                "opening a card",
                doc!(p!("a"), aside!(hr!(), p!("b"))),
                |host| {
                    let frame = card(host, 1, 0);
                    let rule = host.layout.block_bounds(1);
                    Place {
                        pos: start(host, 1),
                        depth: 1,
                        boundary: 1,
                        top: rule.y - rise(host),
                        above: frame.y,
                        below: rule.y,
                    }
                },
            ),
            (
                "ending a card",
                doc!(aside!(p!("a"), hr!()), p!("b")),
                |host| {
                    let frame = card(host, 0, 0);
                    let rule = host.layout.block_bounds(1);
                    let rule_bottom = rule.bottom() - host.layout.typography().block_gap;
                    Place {
                        pos: start(host, 2),
                        depth: 1,
                        boundary: 2,
                        top: rule_bottom,
                        above: rule.y,
                        below: frame.bottom(),
                    }
                },
            ),
            (
                "after a card that ends the document",
                doc!(p!("a"), aside!(p!("b"))),
                |host| {
                    let frame = card(host, 1, 0);
                    Place {
                        pos: host.editor.document().len(),
                        depth: 0,
                        boundary: 2,
                        top: frame.bottom(),
                        above: frame.bottom(),
                        below: f32::INFINITY,
                    }
                },
            ),
        ];
        let wrong: Vec<String> = gaps
            .iter()
            .filter_map(|(what, built, place)| {
                let mut host = setup(built);
                let want = place(&mut host);
                host.editor
                    .set_selection(Selection::gap(want.pos, want.depth))
                    .unwrap();
                let Some(gap) = host.editor.gap_cursor_context() else {
                    return Some(format!("{what}: no valid gap at {}", want.pos));
                };
                if gap.boundary != want.boundary {
                    return Some(format!("{what}: the gap is at boundary {}", gap.boundary));
                }
                let Some(line) = host.prepare().decorations.gap_cursor else {
                    return Some(format!("{what}: no line drawn"));
                };
                let top = near(line.y, want.top);
                let inside = line.y >= want.above && line.bottom() <= want.below;
                (!top || !inside).then(|| {
                    format!(
                        "{what}: the line {line:?} should stand at {} inside {}..{}",
                        want.top, want.above, want.below
                    )
                })
            })
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn the_line_is_drawn_over_the_node_views() {
        let mut host = setup(&doc!(aside!(p!("first")), aside!(p!("second"))));
        host.editor
            .set_selection(Selection::gap(start(&host, 1), 0))
            .unwrap();
        let steps = host.prepare().steps;
        let line = steps
            .iter()
            .position(|step| matches!(step, Step::Caret(_)))
            .expect("the line's step");
        let last_node = steps
            .iter()
            .rposition(|step| matches!(step, Step::Node { .. }))
            .expect("the cards' steps");
        assert!(last_node < line, "{steps:?}");
    }
}
