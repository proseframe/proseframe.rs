use crate::harness;
use harness::notation::malformed;
use harness::*;

use proseframe::engine::{ClipboardPayload, Command, Editor};
use proseframe::model::testing;

type Case = (&'static str, &'static str, &'static str);

fn editor_at(start: &str) -> Editor {
    editor_for(&Built::from_notation(start))
}

fn press(ed: &mut Editor, keys: &str) -> Vec<String> {
    let mut refused = Vec::new();
    for k in keys.split_whitespace() {
        let act = match k.strip_prefix("type:") {
            Some(text) => Act::Command(Command::InsertText(text.to_owned())),
            None => key(k),
        };
        if let Some(why) = perform(ed, &act).expect("the key runs") {
            refused.push(format!("{k}: {why}"));
        }
    }
    refused
}

fn each_ends_as(cases: &[Case]) {
    for (start, keys, want) in cases {
        let mut ed = editor_at(start);
        let refused = press(&mut ed, keys);
        assert_eq!(
            shown(&ed),
            *want,
            "{keys} on {start} (refused: {refused:?})"
        );
        assert_eq!(
            malformed(ed.document()),
            Vec::<String>::new(),
            "{keys} on {start}"
        );
    }
}

fn copied(start: &str) -> ClipboardPayload {
    let mut ed = editor_at(start);
    let outcome = ed.execute(Command::Copy).unwrap();
    outcome.clipboard().expect("a copy").clone()
}

fn pasted_html(start: &str, html: &str) -> String {
    let mut ed = editor_at(start);
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html.to_owned()),
    }))
    .unwrap();
    assert_eq!(malformed(ed.document()), Vec::<String>::new(), "{html}");
    shown(&ed)
}

#[test]
fn backspace_at_the_start_of_a_block_joins_it_to_what_is_before() {
    each_ends_as(&[
        (
            r#"doc(p("ab"), p("<a>cd"))"#,
            "backspace",
            r#"doc(p("ab<a>cd"))"#,
        ),
        (
            r#"doc(h1("ab"), p("<a>cd"))"#,
            "backspace",
            r#"doc(h1("ab<a>cd"))"#,
        ),
        (
            r#"doc(p("ab"), pre("<a>cd"))"#,
            "backspace",
            r#"doc(p("ab<a>cd"))"#,
        ),
        (
            r#"doc(ul(li(p("ab"))), p("<a>cd"))"#,
            "backspace",
            r#"doc(ul(li(p("ab<a>cd"))))"#,
        ),
        (
            r#"doc(ul(li(p("ab"), ul(li(p("xy"))))), p("<a>cd"))"#,
            "backspace",
            r#"doc(ul(li(p("ab"), ul(li(p("xy<a>cd"))))))"#,
        ),
        (
            r#"doc(p("ab"), ul(li(p("<a>cd"))))"#,
            "backspace",
            r#"doc(p("ab"), p("<a>cd"))"#,
        ),
        (
            r#"doc(p("ab"), ul(li(p("<a>cd"))))"#,
            "backspace backspace",
            r#"doc(p("ab<a>cd"))"#,
        ),
        (
            r#"doc(p("ab"), blockquote(p("<a>cd")))"#,
            "backspace",
            r#"doc(p("ab"), p("<a>cd"))"#,
        ),
        (
            r#"doc(blockquote(p("ab"), p("<a>cd"), p("ef")))"#,
            "backspace",
            r#"doc(blockquote(p("ab")), p("<a>cd"), blockquote(p("ef")))"#,
        ),
        (
            r#"doc(section(p("ab")), p("<a>cd"))"#,
            "backspace",
            r#"doc(section(p("ab"), p("<a>cd")))"#,
        ),
        (
            r#"doc(aside(p("ab")), p("<a>cd"))"#,
            "backspace",
            r#"doc(aside(p("<a>ab<b>")), p("cd"))"#,
        ),
        (
            r#"doc(p("ab"), hr(), p("<a>cd"))"#,
            "backspace",
            r#"doc(p("ab"), p("<a>cd"))"#,
        ),
    ]);
}

#[test]
fn delete_at_the_end_of_a_block_pulls_in_what_follows() {
    each_ends_as(&[
        (
            r#"doc(p("ab<a>"), h1("cd"))"#,
            "delete",
            r#"doc(p("ab<a>cd"))"#,
        ),
        (
            r#"doc(blockquote(p("ab<a>"), p("cd")))"#,
            "delete",
            r#"doc(blockquote(p("ab<a>cd")))"#,
        ),
        (
            r#"doc(blockquote(p("ab<a>")), p("cd"))"#,
            "delete",
            r#"doc(blockquote(p("ab<a>"), p("cd")))"#,
        ),
        (
            r#"doc(ul(li(p("ab<a>"))), p("cd"))"#,
            "delete",
            r#"doc(ul(li(p("ab<a>")), li(p("cd"))))"#,
        ),
        (
            r#"doc(p("ab<a>"), blockquote(p("cd")))"#,
            "delete",
            r#"doc(p("ab<a>"), p("cd"))"#,
        ),
        (
            r#"doc(p("ab<a>"), ul(li(p("cd")), li(p("ef"))))"#,
            "delete",
            r#"doc(p("ab<a>"), p("cd"), ul(li(p("ef"))))"#,
        ),
        (
            r#"doc(p("ab<a>"), ul(li(p("cd")), li(p("ef"))))"#,
            "delete delete",
            r#"doc(p("ab<a>cd"), ul(li(p("ef"))))"#,
        ),
        (
            r#"doc(p("ab<a>"), hr(), p("cd"))"#,
            "delete",
            r#"doc(p("ab<a>"), p("cd"))"#,
        ),
    ]);
}

#[test]
fn enter_splits_the_block_and_an_empty_item_or_quoted_paragraph_steps_out() {
    each_ends_as(&[
        (
            r#"doc(p("ab<a>cd"))"#,
            "enter",
            r#"doc(p("ab"), p("<a>cd"))"#,
        ),
        (
            r#"doc(ul(li(p("ab<a>cd"))))"#,
            "enter",
            r#"doc(ul(li(p("ab")), li(p("<a>cd"))))"#,
        ),
        (
            r#"doc(ul(li(p("ab")), li(p("<a>"))))"#,
            "enter",
            r#"doc(ul(li(p("ab"))), p("<a>"))"#,
        ),
        (
            r#"doc(ul(li(p("ab"), ul(li(p("<a>"))))))"#,
            "enter",
            r#"doc(ul(li(p("ab")), li(p("<a>"))))"#,
        ),
        (
            r#"doc(ul(li(p("ab"), ul(li(p("<a>"))))))"#,
            "enter enter",
            r#"doc(ul(li(p("ab"))), p("<a>"))"#,
        ),
        (
            r#"doc(blockquote(p("ab"), p("<a>")))"#,
            "enter",
            r#"doc(blockquote(p("ab")), p("<a>"))"#,
        ),
        (
            r#"doc(pre("ab<a>"))"#,
            "enter enter enter",
            r#"doc(pre("ab"), p("<a>"))"#,
        ),
        (
            r#"doc(h1("ab<a>"))"#,
            "shift-enter",
            r#"doc(h1("ab\n<a>"))"#,
        ),
    ]);
}

#[test]
fn a_selection_across_blocks_is_deleted_or_typed_over_as_one_join() {
    each_ends_as(&[
        (
            r#"doc(p("a<a>b"), ul(li(p("c<b>d"))))"#,
            "backspace",
            r#"doc(p("a<a>d"))"#,
        ),
        (
            r#"doc(p("a<a>b"), ul(li(p("c<b>d"))))"#,
            "delete",
            r#"doc(p("a<a>d"))"#,
        ),
        (
            r#"doc(p("a<a>b"), ul(li(p("c<b>d"))))"#,
            "type:x",
            r#"doc(p("ax<a>d"))"#,
        ),
        (
            r#"doc(p("a<a>b"), ul(li(p("c<b>d"))))"#,
            "enter",
            r#"doc(p("a"), p("<a>d"))"#,
        ),
        (
            r#"doc(h1("a<a>b"), blockquote(p("cd"), p("e<b>f")))"#,
            "backspace",
            r#"doc(h1("a<a>f"))"#,
        ),
        (
            r#"doc(ul(li(p("a<a>b")), li(p("cd")), li(p("e<b>f"))))"#,
            "backspace",
            r#"doc(ul(li(p("a<a>f"))))"#,
        ),
        (
            r#"doc(p("ab"), ul(li(p("cd"))), p("e<a>f"))"#,
            "mod-a backspace",
            r#"doc(p("<a>"))"#,
        ),
        (
            r#"doc(h1("ab"), ul(li(p("cd"))), p("e<a>f"))"#,
            "mod-a type:x",
            r#"doc(h1("x<a>"))"#,
        ),
    ]);
}

#[test]
fn the_list_toggle_wraps_switches_and_unwraps_the_selected_blocks() {
    let three = r#"doc(p("<a>ab"), p("cd"), p("e<b>f"))"#;
    each_ends_as(&[
        (
            three,
            "mod-shift-8",
            r#"doc(ul(li(p("<a>ab")), li(p("cd")), li(p("e<b>f"))))"#,
        ),
        (
            three,
            "mod-shift-8 mod-shift-7",
            r#"doc(ol(li(p("<a>ab")), li(p("cd")), li(p("e<b>f"))))"#,
        ),
        (three, "mod-shift-8 mod-shift-8", three),
        (
            r#"doc(ul(li(p("ab")), li(p("<a>cd")), li(p("ef"))))"#,
            "mod-shift-8",
            r#"doc(ul(li(p("ab"))), p("<a>cd"), ul(li(p("ef"))))"#,
        ),
        (
            r#"doc(ul(li(p("ab")), li(p("<a>cd"))))"#,
            "mod-alt-2",
            r#"doc(ul(li(p("ab"))), h2("<a>cd"))"#,
        ),
    ]);
}

#[test]
fn tab_and_shift_tab_nest_and_lift_list_items() {
    each_ends_as(&[
        (
            r#"doc(ul(li(p("ab")), li(p("<a>cd")), li(p("ef"))))"#,
            "tab",
            r#"doc(ul(li(p("ab"), ul(li(p("<a>cd")))), li(p("ef"))))"#,
        ),
        (
            r#"doc(ul(li(p("ab"), ul(li(p("<a>cd")))), li(p("ef"))))"#,
            "shift-tab",
            r#"doc(ul(li(p("ab")), li(p("<a>cd")), li(p("ef"))))"#,
        ),
        (
            r#"doc(ul(li(p("ab")), li(p("<a>cd"), ul(li(p("ef"))))))"#,
            "shift-tab",
            r#"doc(ul(li(p("ab"))), p("<a>cd"), ul(li(p("ef"))))"#,
        ),
        (
            r#"doc(ul(li(p("<a>ab")), li(p("cd"))))"#,
            "tab",
            r#"doc(ul(li(p("<a>ab")), li(p("cd"))))"#,
        ),
    ]);
}

#[test]
fn formatting_toggles_over_a_selection_that_crosses_blocks() {
    let plain = r#"doc(p("a<a>b"), p("c<b>d"))"#;
    each_ends_as(&[
        (
            plain,
            "mod-b",
            r#"doc(p("a", strong("<a>b")), p(strong("c"), "<b>d"))"#,
        ),
        (plain, "mod-b mod-b", plain),
        (
            r#"doc(p("a", strong("<a>b")), p("c<b>d"))"#,
            "mod-b",
            r#"doc(p("a", strong("<a>b")), p(strong("c"), "<b>d"))"#,
        ),
    ]);
}

#[test]
fn undo_takes_back_my_typing_and_keeps_a_peers() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut ed = editor_at(r#"doc(p("We met at noon<a>."))"#);
    ed.document_mut().close_history();
    let steps = [
        (
            Act::Command(Command::InsertText(" today".into())),
            r#"doc(p("We met at noon today<a>."))"#,
        ),
        (
            Act::Remote(Remote::Insert(1, "Yes: ".into())),
            r#"doc(p("Yes: We met at noon today<a>."))"#,
        ),
        (
            Act::Command(Command::Undo),
            r#"doc(p("Yes: We met at noon<a>."))"#,
        ),
        (
            Act::Command(Command::Redo),
            r#"doc(p("Yes: We met at noon today<a>."))"#,
        ),
    ];
    for (act, want) in steps {
        assert_eq!(perform(&mut ed, &act), Ok(None), "{act:?}");
        assert_eq!(shown(&ed), want, "after {act:?}");
    }
}

#[test]
fn shift_tab_lifts_a_block_out_of_its_quote_but_not_out_of_an_aside() {
    each_ends_as(&[
        (
            r#"doc(blockquote(p("<a>ab")))"#,
            "shift-tab",
            r#"doc(p("<a>ab"))"#,
        ),
        (
            r#"doc(blockquote(blockquote(p("<a>ab"))))"#,
            "shift-tab",
            r#"doc(blockquote(p("<a>ab")))"#,
        ),
        (
            r#"doc(blockquote(h1("<a>ab"), p("cd")))"#,
            "shift-tab",
            r#"doc(h1("<a>ab"), blockquote(p("cd")))"#,
        ),
        (
            r#"doc(section(p("<a>ab")))"#,
            "shift-tab",
            r#"doc(p("<a>ab"))"#,
        ),
        (
            r#"doc(aside(p("<a>ab")))"#,
            "shift-tab",
            r#"doc(aside(p("<a>ab")))"#,
        ),
        (
            r#"doc(blockquote(aside(p("<a>ab"))))"#,
            "shift-tab",
            r#"doc(blockquote(aside(p("<a>ab"))))"#,
        ),
    ]);
}

#[test]
fn a_heading_toggled_in_a_quoted_list_item_stays_in_the_quote() {
    let item = r#"doc(blockquote(ul(li(p("<a>ab")))))"#;
    each_ends_as(&[
        (item, "mod-alt-1", r#"doc(blockquote(h1("<a>ab")))"#),
        (
            item,
            "mod-alt-1 mod-alt-1",
            r#"doc(blockquote(p("<a>ab")))"#,
        ),
    ]);
}

#[test]
fn a_table_pasted_at_the_end_of_the_document_is_followed_by_an_empty_paragraph() {
    let table = "<table><tr><td>a</td></tr></table>";
    for (start, want) in [
        (
            r#"doc(p("x<a>"))"#,
            r#"doc(p("x"), table(tr(td(p("a<a>")))), p())"#,
        ),
        (
            r#"doc(p("x<a>"), p("y"))"#,
            r#"doc(p("x"), table(tr(td(p("a")))), p("<a>y"))"#,
        ),
    ] {
        assert_eq!(pasted_html(start, table), want, "pasted into {start}");
    }
}

#[test]
fn a_pasted_html_table_keeps_only_the_rows_and_columns_a_cell_starts_in() {
    for (html, want) in [
        (
            "<table><tr><td colspan=3>a</td></tr><tr><td>b</td></tr></table>",
            r#"doc(table(tr(td(p("a"))), tr(td(p("b<a>")))), p())"#,
        ),
        (
            "<table><tr><td rowspan=4>a</td><td>b</td></tr></table>",
            r#"doc(table(tr(td(p("a")), td(p("b<a>")))), p())"#,
        ),
    ] {
        assert_eq!(pasted_html(r#"doc(p("<a>"))"#, html), want, "{html}");
    }
}

#[test]
fn a_copied_cell_the_selection_cuts_through_keeps_its_text() {
    let copy = copied(
        r#"doc(table(tr(td(p("<anchor>a")), td(p("b"))), tr(td({colspan: 2}, p("wide"))), tr(td(p("<head>c")), td(p("d")))))"#,
    );
    assert_eq!(copy.text, "a\n\nwide\n\nc");
    assert_eq!(
        copy.html.as_deref(),
        Some(
            "<table data-proseframe=\"\"><tbody><tr><td><p>a</p></td></tr>\
             <tr><td><p>wide</p></td></tr><tr><td><p>c</p></td></tr></tbody></table>"
        )
    );
}

#[test]
fn copied_html_writes_the_wrappers_around_the_selection_as_elements() {
    for (start, want) in [
        (r#"doc(p("a<a>bc<b>d"))"#, r#"<p data-proseframe="">bc</p>"#),
        (
            r#"doc(ul(li(p("a<a>bc<b>d"))))"#,
            r#"<ul data-proseframe=""><li>bc</li></ul>"#,
        ),
        (
            r#"doc(ul(li(p("ab"), ul(li(p("c<a>d<b>"))))))"#,
            r#"<ul data-proseframe=""><li><ul><li>d</li></ul></li></ul>"#,
        ),
        (
            r#"doc(ol(li(p("ab"), ol(li(p("<a>cd")), li(p("ef<b>"))))))"#,
            r#"<ol data-proseframe=""><li><ol><li>cd</li><li>ef</li></ol></li></ol>"#,
        ),
        (
            r#"doc(blockquote(p("a<a>b<b>c")))"#,
            r#"<blockquote data-proseframe=""><p>b</p></blockquote>"#,
        ),
        (
            r#"doc(blockquote(p("<a>ab"), hr(), p("cd<b>")))"#,
            r#"<blockquote data-proseframe=""><p>ab</p><hr><p>cd</p></blockquote>"#,
        ),
    ] {
        assert_eq!(copied(start).html.as_deref(), Some(want), "copied {start}");
    }
}

#[test]
fn a_copy_of_several_list_items_writes_each_whole_items_marker_in_its_plain_text() {
    for (start, want) in [
        (
            r#"doc(ul(li(p("<a>ab")), li(p("cd<b>"))))"#,
            "• ab\n\n\n\n• cd",
        ),
        (
            r#"doc(ol(li(p("ab"), ol(li(p("<a>cd")), li(p("ef<b>"))))))"#,
            "a. cd\n\n\n\nb. ef",
        ),
        (
            r#"doc(ul(li(p("a<a>b")), li(p("cd<b>"))))"#,
            "b\n\n\n\n• cd",
        ),
        (r#"doc(ul(li(p("<a>ab<b>")), li(p("cd"))))"#, "ab"),
    ] {
        assert_eq!(copied(start).text, want, "copied {start}");
    }
}

#[test]
fn inline_code_keeps_the_formatting_around_it() {
    each_ends_as(&[
        (
            r#"doc(p("a<a>bc<b>d"))"#,
            "mod-e mod-i",
            r#"doc(p("a", code(em("<a>bc")), "<b>d"))"#,
        ),
        (
            r#"doc(p(em("a<a>bc<b>d")))"#,
            "mod-e",
            r#"doc(p(em("a"), code(em("<a>bc")), em("<b>d")))"#,
        ),
        (
            r#"doc(p("a", em("b", code("<a>cd<b>"), "e")))"#,
            "mod-e",
            r#"doc(p("a", em("b<a>cd<b>e")))"#,
        ),
        (
            r#"doc(p(em("ab<a>")))"#,
            "mod-e type:x",
            r#"doc(p(em("ab"), code(em("x<a>"))))"#,
        ),
    ]);
}
