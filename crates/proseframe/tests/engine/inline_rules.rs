use crate::engine::inline_show;
use inline_show::{oracle, section, show};

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::engine::input_rules::InputRule;
use proseframe::engine::{Command, Editor, Selection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{InlineFragment, InlineSpec, Schema};

fn schema(rules_inside: bool) -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(
            InlineSpec::container("ig")
                .content("text*")
                .unwrap()
                .rules_inside(rules_inside),
        )
        .unwrap();
    schema
}

fn editor(rules_inside: bool, (before, inside, after): (&str, &str, &str), caret: usize) -> Editor {
    let mut d = testing::fresh_with_schema(schema(rules_inside));
    d.insert(1, &format!("{before}{after}")).unwrap();
    let at = 1 + before.chars().count();
    d.insert_inline_with(
        at,
        "ig",
        &BTreeMap::new(),
        &InlineFragment::new().text(inside),
    )
    .unwrap();
    let d = testing::without_history(&mut d);
    let mut ed = Editor::with_document(d, SurfaceConfig::rich_text().input_rules(true));
    ed.input_rules_mut()
        .add(InputRule::replace("ellipsis", "...", "\u{2026}"));
    ed.set_selection(Selection::caret(caret)).unwrap();
    ed
}

fn type_text(ed: &mut Editor, text: &str) {
    for c in text.chars() {
        ed.execute(Command::InsertText(c.to_string())).unwrap();
    }
}

fn printed(title: &str) -> String {
    let lines = section(&oracle("inline/inline-out.txt"), 9);
    let k = lines
        .iter()
        .position(|l| l.trim().starts_with(title))
        .unwrap_or_else(|| panic!("no case {title:?}"));
    let result = lines[k + 1].trim().strip_prefix("-> ").unwrap().trim();
    result.split("  probe").next().unwrap().trim().to_owned()
}

const AGREES: &[(&str, &str, &str, &str, usize, &str)] = &[
    (
        "TT bold typed wholly inside, after a space",
        "ab",
        "x ",
        "cd",
        6,
        "**y**",
    ),
    (
        "TT bold typed into an empty node",
        "ab",
        "",
        "cd",
        4,
        "**y**",
    ),
    (
        "TT bold opened before the node, closed inside",
        "a **b",
        "c",
        "d",
        8,
        "**",
    ),
    (
        "TT bold opened inside, closed after the node",
        "a",
        " **b",
        "c",
        9,
        "**",
    ),
    (
        "TT heading \"# \" at the start of the content",
        "ab",
        "x",
        "cd",
        4,
        "# ",
    ),
    (
        "TT blockquote \"> \" at the start of the content",
        "ab",
        "x",
        "cd",
        4,
        "> ",
    ),
    (
        "TT heading \"# \" where the node opens the paragraph",
        "",
        "x",
        "cd",
        2,
        "# ",
    ),
    ("PM ellipsis typed wholly inside", "ab", "x", "cd", 5, "..."),
    (
        "PM \"..\" before the node, \".\" typed inside at its start",
        "ab..",
        "x",
        "cd",
        6,
        ".",
    ),
    (
        "PM probe typed at the start of the content, \"@@ab\" before the node",
        "@@ab",
        "x",
        "cd",
        6,
        "q",
    ),
];

#[test]
fn rules_typed_inside_read_the_nodes_own_text() {
    for &(title, before, inside, after, caret, typed) in AGREES {
        let mut ed = editor(true, (before, inside, after), caret);
        type_text(&mut ed, typed);
        assert_eq!(
            show(ed.document(), Some(&ed.selection())),
            printed(title),
            "{title}"
        );
    }
}

#[test]
fn a_rule_typed_after_a_node_does_not_reach_into_it() {
    let title = "PM \"..\" inside, \".\" typed just after the close";
    assert_eq!(printed(title), "p(\"ab\", ig(\"x.…\"), \"<a>cd\")");
    let mut ed = editor(true, ("ab", "x..", "cd"), 8);
    type_text(&mut ed, ".");
    assert_eq!(
        show(ed.document(), Some(&ed.selection())),
        "p(\"ab\", ig(\"x..\"), \".<a>cd\")",
        "input rules do not read into an inline node"
    );
}

#[test]
fn a_rule_reads_a_node_beside_it_as_object_characters() {
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let probe = |ed: &mut Editor, seen: &Rc<RefCell<Vec<String>>>| {
        let seen = Rc::clone(seen);
        ed.input_rules_mut()
            .add(InputRule::text("probe", move |typed| {
                if let Some(at) = typed.before.find("@@") {
                    seen.borrow_mut().push(typed.before[at..].to_owned());
                }
                None
            }));
    };
    let mut ed = editor(true, ("@@ab", "x", "cd"), 8);
    probe(&mut ed, &seen);
    type_text(&mut ed, "q");
    assert_eq!(
        printed("PM probe typed just after the close"),
        "p(\"@@ab\", ig(\"x\"), \"q<a>cd\")"
    );
    assert_eq!(seen.borrow().as_slice(), ["@@ab\u{fffc}\u{fffc}\u{fffc}q"]);
    let mut ed = editor(true, ("ab", "@@x", "cd"), 7);
    seen.borrow_mut().clear();
    probe(&mut ed, &seen);
    type_text(&mut ed, "q");
    assert_eq!(seen.borrow().as_slice(), ["@@xq"]);
}

#[test]
fn no_rule_fires_inside_a_type_whose_rules_stay_out() {
    for (inside, caret, typed, expected) in [
        ("x ", 6, "**y**", "p(\"ab\", ig(\"x **y**<a>\"), \"cd\")"),
        ("x", 5, "...", "p(\"ab\", ig(\"x...<a>\"), \"cd\")"),
        ("", 4, "# ", "p(\"ab\", ig(\"# <a>\"), \"cd\")"),
    ] {
        let mut ed = editor(false, ("ab", inside, "cd"), caret);
        type_text(&mut ed, typed);
        assert_eq!(show(ed.document(), Some(&ed.selection())), expected);
    }
    let mut ed = editor(false, ("ab ", "x", " cd"), 8);
    type_text(&mut ed, "**y**");
    assert_eq!(
        show(ed.document(), Some(&ed.selection())),
        "p(\"ab \", ig(\"x\"), \" \", strong(\"y\"), \"<a>cd\")"
    );
}
