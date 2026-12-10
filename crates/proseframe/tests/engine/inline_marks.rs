use crate::engine::inline_show;
use inline_show::{oracle, section, show};

use std::collections::BTreeMap;

use proseframe::engine::{Command, Editor, Selection, SurfaceConfig};
use proseframe::model::testing;
use proseframe::model::{Document, InlineFragment, InlineSpec, Mark, Schema, builtin};

fn schema(entering: bool) -> Schema {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("ig").content("text*").unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("fn")
                .content("text*")
                .unwrap()
                .atom(true)
                .enter_on_toggle(entering),
        )
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("bare")
                .content("text*")
                .unwrap()
                .marks(""),
        )
        .unwrap();
    schema
}

fn document(family: &str, entering: bool) -> Document {
    let mut d = testing::fresh_with_schema(schema(entering));
    d.insert(1, "abcd").unwrap();
    d.insert_inline_with(
        3,
        family,
        &BTreeMap::new(),
        &InlineFragment::new().text("xy"),
    )
    .unwrap();
    testing::without_history(&mut d)
}

fn editor(family: &str, entering: bool, selection: Selection) -> Editor {
    let mut ed = Editor::with_document(document(family, entering), SurfaceConfig::rich_text());
    ed.set_selection(selection).unwrap();
    ed
}

fn bold() -> Command {
    Command::ToggleFormat(Mark::flag(builtin::BOLD))
}

fn toggles() -> Vec<(String, usize, usize, String, String)> {
    let lines = section(&oracle("inline/inline-out.txt"), 10);
    let mut out = Vec::new();
    let mut k = 0;
    while k < lines.len() {
        let line = lines[k].trim();
        let header = !line.contains("->") && !line.contains("allowsMarkType");
        if let Some(range) = line
            .strip_suffix(')')
            .and_then(|l| l.rsplit_once('('))
            .filter(|_| header)
        {
            let family = line.split_whitespace().next().unwrap().to_owned();
            let (from, to) = range.1.split_once('-').unwrap();
            let result = |l: &str| l.split_once(" -> ").unwrap().1.trim().to_owned();
            let plain = result(&lines[k + 1]);
            let not_entering = result(&lines[k + 2]);
            assert!(
                lines[k + 2].contains("enterInlineAtoms:false"),
                "{}",
                lines[k + 2]
            );
            out.push((
                family,
                from.parse().unwrap(),
                to.parse().unwrap(),
                plain,
                not_entering,
            ));
            k += 4;
            continue;
        }
        k += 1;
    }
    out
}

#[test]
fn a_toggle_marks_what_prosemirrors_toggle_marks() {
    let cases = toggles();
    assert_eq!(cases.len(), 15, "five ranges for each of three types");
    for (family, from, to, plain, not_entering) in cases {
        for (entering, expected) in [(true, &plain), (false, &not_entering)] {
            let selection = Selection::Text {
                anchor: from,
                head: to,
                anchor_inner: 0,
                head_inner: 0,
            };
            let mut ed = editor(&family, entering, selection);
            assert!(
                ed.execute(bold()).unwrap().is_applied(),
                "{family} {from}-{to}"
            );
            assert_eq!(
                &show(ed.document(), Some(&ed.selection())),
                expected,
                "{family} {from}-{to}, entering: {entering}"
            );
            let changed = expected.contains("strong");
            assert_eq!(
                ed.is_mark_active(&Mark::flag(builtin::BOLD)),
                changed,
                "{family} {from}-{to}"
            );
            ed.execute(bold()).unwrap();
            assert_eq!(
                show(ed.document(), None),
                format!("p(\"ab\", {family}(\"xy\"), \"cd\")"),
                "{family} {from}-{to} toggled twice, entering: {entering}"
            );
        }
    }
}

#[test]
fn a_node_that_is_no_atom_never_carries_a_mark() {
    let mut d = document("ig", true);
    d.set_mark(1..9, &Mark::flag(builtin::BOLD), true).unwrap();
    assert_eq!(
        show(&d, None),
        "p(strong(\"ab\"), ig(strong(\"xy\")), strong(\"cd\"))"
    );
    for token in [3, 6] {
        assert!(d.marks_at(token).is_empty(), "token at {token}");
    }
    let mut d = document("fn", true);
    d.set_mark(1..9, &Mark::flag(builtin::BOLD), true).unwrap();
    assert_eq!(
        show(&d, None),
        "p(strong(\"ab\"), strong(fn(strong(\"xy\"))), strong(\"cd\"))"
    );
    let mut d = document("bare", true);
    d.set_mark(1..9, &Mark::flag(builtin::BOLD), true).unwrap();
    assert_eq!(
        show(&d, None),
        "p(strong(\"ab\"), bare(\"xy\"), strong(\"cd\"))"
    );
}

#[test]
fn a_new_node_takes_no_mark_from_the_text_around_it() {
    let mut d = testing::fresh_with_schema(schema(true));
    d.insert(1, "abcd").unwrap();
    d.set_mark(1..5, &Mark::flag(builtin::BOLD), true).unwrap();
    d.insert_inline(3, "ig", &BTreeMap::new()).unwrap();
    assert!(d.marks_at(3).is_empty() && d.marks_at(4).is_empty());
    d.wrap_inline(1..2, "fn", &BTreeMap::new()).unwrap();
    let node = &d.inline_nodes()[0];
    assert!(d.marks_at(node.open).is_empty() && d.marks_at(node.close).is_empty());
    assert_eq!(
        show(&d, None),
        "p(fn(strong(\"a\")), strong(\"b\"), ig(), strong(\"cd\"))"
    );
}

#[test]
fn typing_inside_with_a_stored_mark_carries_it_where_the_type_allows_it() {
    let cases = [
        (
            "ig",
            "p(\"ab\", ig(\"x\", strong(\"z\"), \"<a>y\"), \"cd\")",
        ),
        (
            "fn",
            "p(\"ab\", fn(\"x\", strong(\"z\"), \"<a>y\"), \"cd\")",
        ),
        ("bare", "p(\"ab\", bare(\"xz<a>y\"), \"cd\")"),
    ];
    let lines = section(&oracle("inline/inline-out.txt"), 10);
    for (family, expected) in cases {
        let line = lines
            .iter()
            .find(|l| l.trim().starts_with(&format!("{family} caret inside at 5")))
            .unwrap();
        assert!(line.ends_with(expected), "{line}");
        let mut ed = editor(family, true, Selection::caret(5));
        assert!(ed.execute(bold()).unwrap().is_applied());
        ed.execute(Command::InsertText("z".into())).unwrap();
        assert_eq!(
            show(ed.document(), Some(&ed.selection())),
            expected,
            "{family}"
        );
    }
}

#[test]
fn the_caret_reads_the_marks_of_its_own_node() {
    let mut d = document("ig", true);
    d.set_mark(1..9, &Mark::flag(builtin::BOLD), true).unwrap();
    let mut ed =
        Editor::with_document(testing::without_history(&mut d), SurfaceConfig::rich_text());
    let bold = Mark::flag(builtin::BOLD);
    for (caret, active) in [(3, true), (4, true), (6, true), (7, false), (8, true)] {
        ed.set_selection(Selection::caret(caret)).unwrap();
        assert_eq!(ed.is_mark_active(&bold), active, "caret {caret}");
    }
    ed.set_selection(Selection::caret(7)).unwrap();
    ed.execute(Command::InsertText("q".into())).unwrap();
    ed.set_selection(Selection::caret(4)).unwrap();
    ed.execute(Command::InsertText("w".into())).unwrap();
    assert_eq!(
        show(ed.document(), None),
        "p(strong(\"ab\"), ig(strong(\"wxy\")), \"q\", strong(\"cd\"))"
    );
}

#[test]
fn a_type_allows_only_the_marks_it_names() {
    let mut schema = Schema::builtin();
    schema
        .add_inline(InlineSpec::container("note").marks("italic"))
        .unwrap();
    let spec = schema.inline("note").unwrap();
    assert!(spec.allows_mark(builtin::ITALIC) && !spec.allows_mark(builtin::BOLD));
    assert!(InlineSpec::container("any").allows_mark(builtin::BOLD));
    assert!(
        Schema::builtin()
            .add_inline(InlineSpec::container("odd").marks("nonesuch"))
            .is_err()
    );
}
