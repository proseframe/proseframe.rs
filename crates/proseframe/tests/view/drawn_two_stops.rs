use crate::support::no_attrs;
use std::cell::Cell;
use std::rc::Rc;

use proseframe::engine::drawn::{DrawnKind, DrawnRun, DrawnText, TextEnd};
use proseframe::engine::{Command, Selection};
use proseframe::extension::PointerInput;
use proseframe::extension::layout::Affinity;
use proseframe::model::{
    Contents, DeleteFromOutside, Document, InlineFragment, InlineSpec, InnerEdge, OnSplit, Schema,
    TokenBoundary, TokenSide, WhenEmpty, testing,
};
use proseframe::view::MonoShaper;
use proseframe::view::test_host::TestHost;

use crate::view::drawn_common::{ENTRY, GROUP, SLOT, head};

const MONO: MonoShaper = MonoShaper { advance: 10.0 };

const OUTSIDE: TokenBoundary = TokenBoundary::Merge {
    prefer: TokenSide::Outside,
};

fn schema(
    group: (TokenBoundary, TokenBoundary),
    entry: (TokenBoundary, TokenBoundary),
    slot: (TokenBoundary, TokenBoundary),
) -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container(SLOT)
                .content("text*")
                .unwrap()
                .boundaries(slot.0, slot.1)
                .caret_where_text_allowed(true)
                .selectable(false)
                .delete_from_outside(DeleteFromOutside::StepIn)
                .delete_at_inner_edge(InnerEdge::Nothing)
                .on_split(OnSplit::Refuse),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container(ENTRY)
                .content(&format!("{SLOT} text*"))
                .unwrap()
                .boundaries(entry.0, entry.1)
                .caret_where_text_allowed(true)
                .when_empty(WhenEmpty::Remove)
                .on_split(OnSplit::Refuse),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container(GROUP)
                .content(&format!("(text* {ENTRY})+"))
                .unwrap()
                .boundaries(group.0, group.1)
                .caret_where_text_allowed(true)
                .selectable(true)
                .selection_covers_whole(false)
                .rules_inside(false)
                .marks("")
                .when_empty(WhenEmpty::Remove)
                .delete_from_outside(DeleteFromOutside::SelectNode)
                .delete_at_inner_edge(InnerEdge::SelectNode)
                .on_split(OnSplit::Refuse),
        )
        .unwrap();
    schema
}

fn two_stops() -> Schema {
    schema(
        (OUTSIDE, TokenBoundary::Distinct),
        (OUTSIDE, TokenBoundary::Distinct),
        (TokenBoundary::Distinct, OUTSIDE),
    )
}

fn every_token() -> Schema {
    schema(
        (TokenBoundary::Distinct, TokenBoundary::Distinct),
        (OUTSIDE, TokenBoundary::Distinct),
        (TokenBoundary::Distinct, TokenBoundary::Distinct),
    )
}

fn document(schema: Schema, phrase: &str) -> Document {
    let mut d = testing::fresh_with_schema(schema);
    d.insert(1, "As shown .").unwrap();
    let slot = || InlineFragment::new().inline(SLOT, no_attrs(), InlineFragment::new());
    let mut group = InlineFragment::new();
    if !phrase.is_empty() {
        group = group.text(phrase);
    }
    let group = group
        .inline(ENTRY, no_attrs(), slot())
        .inline(ENTRY, no_attrs(), slot());
    d.insert_inline_with(10, GROUP, &no_attrs(), &group)
        .unwrap();
    testing::without_history(&mut d)
}

#[derive(Clone)]
struct Punctuated {
    kind: Rc<Cell<DrawnKind>>,
    brackets: Rc<Cell<bool>>,
}

impl Punctuated {
    fn new() -> Punctuated {
        Punctuated {
            kind: Rc::new(Cell::new(DrawnKind::Separator)),
            brackets: Rc::new(Cell::new(true)),
        }
    }
}

impl DrawnText for Punctuated {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        let names = ["Desmond 2016", "Smith 2020"];
        let mut out = Vec::new();
        let nodes = doc.inline_nodes();
        let mut slot = 0;
        for node in &nodes {
            if node.family() == SLOT && node.close == node.open + 1 {
                out.push(DrawnRun::new(node.open + 1, names[slot % 2]));
                slot += 1;
            }
            if node.family() == GROUP {
                let kind = self.kind.get();
                if self.brackets.get() {
                    out.push(DrawnRun::new(node.open + 1, "(").with_kind(kind));
                    out.push(DrawnRun::new(node.close, ")").with_kind(kind));
                }
                let entries: Vec<_> = nodes
                    .iter()
                    .filter(|n| n.family() == ENTRY && node.holds(n.open))
                    .collect();
                for entry in entries.iter().take(entries.len().saturating_sub(1)) {
                    out.push(DrawnRun::new(entry.close + 1, "; ").with_kind(kind));
                }
            }
        }
        out
    }
}

fn open(schema: Schema, phrase: &str, drawing: &Punctuated) -> TestHost {
    let mut host = TestHost::new(document(schema, phrase));
    host.size = (600.0 + 2.0 * TestHost::typography().padding, 600.0);
    host.editor
        .set_drawn_text("punctuation", Rc::new(drawing.clone()));
    host.prepare();
    host
}

fn walk_right(host: &mut TestHost, from: TextEnd, to: TextEnd) -> Vec<TextEnd> {
    host.editor
        .set_selection(Selection::caret_at(from))
        .unwrap();
    let mut seen = vec![head(host)];
    for _ in 0..64 {
        host.key("right");
        let now = head(host);
        seen.push(now);
        if now >= to || seen[seen.len() - 2] == now {
            break;
        }
    }
    seen
}

fn stops_at(host: &mut TestHost, walk: &[TextEnd]) -> Vec<(TextEnd, f32)> {
    walk.iter()
        .map(|&end| {
            let x = host
                .layout
                .caret_row_at(host.editor.document(), end, Affinity::Downstream, &MONO)
                .x;
            (end, x)
        })
        .collect()
}

fn around(walk: &[TextEnd]) -> Vec<TextEnd> {
    walk.iter()
        .copied()
        .filter(|end| !((end.pos == 13 || end.pos == 17) && end.inner > 0))
        .collect()
}

#[test]
fn nested_boundaries_at_one_place_are_two_stops() {
    let drawing = Punctuated::new();
    drawing.brackets.set(false);
    let mut host = open(two_stops(), "", &drawing);
    let walk = walk_right(&mut host, TextEnd::at(10), TextEnd::at(21));
    assert_eq!(
        around(&walk),
        vec![
            TextEnd::at(10),
            TextEnd::at(13),
            TextEnd::at(14),
            TextEnd::at(17),
            TextEnd::at(18),
            TextEnd::at(20),
            TextEnd::at(21),
        ]
    );
    let xs = stops_at(&mut host, &[TextEnd::at(10), TextEnd::at(13)]);
    assert_eq!(xs[0].1, xs[1].1, "one place");
    let xs = stops_at(&mut host, &[TextEnd::at(18), TextEnd::at(20)]);
    assert_eq!(xs[0].1, xs[1].1, "one place");
    let inside: Vec<usize> = walk
        .iter()
        .filter(|end| end.pos == 13)
        .map(|end| end.inner)
        .collect();
    assert_eq!(inside, (0..12).collect::<Vec<_>>());

    let mut host = open(every_token(), "", &drawing);
    let walk = walk_right(&mut host, TextEnd::at(10), TextEnd::at(21));
    let at_start: Vec<TextEnd> = around(&walk).into_iter().take(3).collect();
    assert_eq!(
        at_start,
        vec![TextEnd::at(10), TextEnd::at(11), TextEnd::at(13)]
    );
}

#[test]
fn word_moves_cross_a_group() {
    let inward = TokenBoundary::Merge {
        prefer: TokenSide::Inside,
    };
    let folded_close = schema(
        (OUTSIDE, TokenBoundary::Distinct),
        (OUTSIDE, inward),
        (TokenBoundary::Distinct, OUTSIDE),
    );
    for (name, schema) in [
        ("two stops", two_stops()),
        ("entry close inward", folded_close),
    ] {
        let drawing = Punctuated::new();
        let mut host = open(schema, "", &drawing);
        for (key, from) in [
            ("alt-right", TextEnd::at(10)),
            ("alt-left", TextEnd::at(21)),
        ] {
            host.editor
                .set_selection(Selection::caret_at(from))
                .unwrap();
            let mut seen = vec![head(&host)];
            for _ in 0..16 {
                host.key(key);
                let now = head(&host);
                assert_ne!(Some(&now), seen.last(), "{name}, {key}: stuck: {seen:?}");
                seen.push(now);
                if now.pos >= 21 || now.pos <= 4 {
                    break;
                }
            }
            let want = if key == "alt-right" {
                vec![
                    TextEnd::at(10),
                    TextEnd::new(13, 7),
                    TextEnd::at(14),
                    TextEnd::new(17, 5),
                    TextEnd::at(18),
                    TextEnd::at(21),
                ]
            } else {
                vec![
                    TextEnd::at(21),
                    TextEnd::new(17, 6),
                    TextEnd::at(17),
                    TextEnd::new(13, 8),
                    TextEnd::at(13),
                    TextEnd::at(4),
                ]
            };
            assert_eq!(seen, want, "{name}, {key}");
        }
    }
}

#[test]
fn a_separator_gives_one_stop_on_each_side() {
    let drawing = Punctuated::new();
    let mut host = open(two_stops(), "", &drawing);
    let walk = walk_right(&mut host, TextEnd::at(10), TextEnd::at(21));
    assert_eq!(
        around(&walk),
        vec![
            TextEnd::at(10),
            TextEnd::at(13),
            TextEnd::at(14),
            TextEnd::at(17),
            TextEnd::at(18),
            TextEnd::at(20),
            TextEnd::at(21),
        ],
        "each separator crossed in one press: {walk:?}"
    );
    host.editor
        .set_selection(Selection::caret_at(TextEnd::at(21)))
        .unwrap();
    let mut back = vec![head(&host)];
    for _ in 0..64 {
        host.key("left");
        let now = head(&host);
        if back.last() == Some(&now) {
            break;
        }
        back.push(now);
    }
    let mut want = around(&walk);
    want.reverse();
    assert_eq!(around(&back)[..want.len()], want[..]);
    for end in [
        TextEnd::at(11),
        TextEnd::new(11, 1),
        TextEnd::at(15),
        TextEnd::new(15, 2),
    ] {
        assert!(!host.editor.is_caret_stop_at(end), "{end:?}");
    }
    let row = |host: &mut TestHost, end: TextEnd| {
        host.layout
            .caret_row_at(host.editor.document(), end, Affinity::Downstream, &MONO)
    };
    let before = row(&mut host, TextEnd::at(10));
    let y = before.y + before.line_height / 2.0;
    let click = |host: &mut TestHost, x: f32| {
        host.pointer(PointerInput::down((x, y)));
        host.pointer(PointerInput::up((x, y)));
    };
    click(&mut host, before.x + 2.0);
    assert_eq!(head(&host), TextEnd::at(10));
    click(&mut host, before.x + 8.0);
    assert_eq!(head(&host), TextEnd::at(13));
    let semicolon = row(&mut host, TextEnd::at(14)).x;
    click(&mut host, semicolon + 3.0);
    assert_eq!(head(&host), TextEnd::at(14));
    click(&mut host, semicolon + 17.0);
    assert_eq!(head(&host), TextEnd::at(17));
    host.editor
        .set_selection(Selection::caret_at(TextEnd::at(10)))
        .unwrap();
    host.key("shift-right");
    assert_eq!(
        host.editor.selection_ends(),
        (TextEnd::at(10), TextEnd::at(13))
    );
    let copied = host
        .editor
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .unwrap();
    assert_eq!(copied.text, "(");
}

#[test]
fn a_separator_beside_text_keeps_its_stop() {
    let drawing = Punctuated::new();
    let mut host = open(two_stops(), "see ", &drawing);
    assert_eq!(host.editor.drawn().runs()[1].pos, 17);
    let walk = walk_right(&mut host, TextEnd::at(10), TextEnd::at(18));
    let first: Vec<TextEnd> = walk
        .iter()
        .copied()
        .filter(|end| !(end.pos == 17 && end.inner > 0))
        .collect();
    assert_eq!(
        first,
        vec![
            TextEnd::at(10),
            TextEnd::new(11, 1),
            TextEnd::at(12),
            TextEnd::at(13),
            TextEnd::at(14),
            TextEnd::at(15),
            TextEnd::at(17),
            TextEnd::at(18),
        ]
    );
    host.editor
        .set_selection(Selection::caret_at(TextEnd::new(11, 1)))
        .unwrap();
    host.type_text("e.g. ");
    let doc = host.editor.document();
    assert_eq!(
        doc.text_range(proseframe::model::Range::new(11, 20)),
        "e.g. see "
    );
}

#[test]
fn chrome_keeps_its_edges() {
    let drawing = Punctuated::new();
    drawing.kind.set(DrawnKind::Chrome);
    let mut host = open(two_stops(), "", &drawing);
    let walk = walk_right(&mut host, TextEnd::at(10), TextEnd::at(14));
    assert_eq!(
        around(&walk)[..3],
        [TextEnd::at(10), TextEnd::new(11, 1), TextEnd::at(13)],
        "after `(` is a stop of its own"
    );
}

#[test]
fn a_canceled_composition_after_a_separator_keeps_its_side() {
    let drawing = Punctuated::new();
    let mut host = open(two_stops(), "see ", &drawing);
    let after = TextEnd::new(11, 1);
    host.editor
        .set_selection(Selection::caret_at(after))
        .unwrap();
    let before = host.editor.document().text();
    host.editor.begin_composition().unwrap();
    host.editor.update_composition("e", 1).unwrap();
    host.editor.cancel_composition().unwrap();
    assert_eq!(host.editor.document().text(), before);
    assert_eq!(host.editor.selection_ends(), (after, after));
}
