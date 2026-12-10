use crate::engine::common::editors::editor;
use crate::harness;

use crate::engine::common;

use common::render::Render;
use harness::{Built, editor_for, render};

use proseframe::engine::{ClipboardPayload, Command, Editor, Platform, Selection, SurfaceConfig};
use proseframe::model::testing;

fn html(html: &str) -> ClipboardPayload {
    ClipboardPayload {
        text: "plain fallback".into(),
        html: Some(html.into()),
        fragment: None,
    }
}

fn editor_at(setup: &str, caret: &str) -> Editor {
    let mut ed = editor();
    ed.execute(Command::Paste(html(setup))).unwrap();
    let (before, after) = caret.split_once('|').expect("the caret is marked");
    let needle = format!("{before}{after}");
    let text = ed.document().text();
    let byte = text
        .find(&needle)
        .unwrap_or_else(|| panic!("{needle:?} is not in {text:?}"));
    let pos = text[..byte].chars().count() + before.chars().count();
    ed.set_selection(Selection::caret(pos)).unwrap();
    ed
}

fn rendered(ed: &Editor) -> String {
    ed.render().replace('\n', " / ")
}

fn assert_valid(ed: &Editor, what: &str) {
    let problems = ed.document().validate();
    assert!(
        problems.is_empty(),
        "{what}: the document is malformed: {problems:?}\n{}",
        rendered(ed)
    );
}

#[test]
fn a_paste_ending_in_a_rule_puts_the_text_after_the_caret_after_it() {
    let paragraph = "<p>abcd</p>";
    let two = "<p>pp</p><p>abcd</p>";
    let heading = "<h1>Title</h1>";
    let list = "<ul><li>uno</li><li>dos</li><li>tres</li></ul>";
    let sublist = "<ul><li>uno<ul><li>nested</li></ul></li><li>dos</li></ul>";
    let quote = "<blockquote><p>quote</p></blockquote>";
    let then = "<p>abcd</p><p>qq</p>";
    let rule = "[horizontal-rule] ";
    let cases: &[(&str, &str, &str, String)] = &[
        (
            "<p>x</p><hr>",
            paragraph,
            "ab|cd",
            format!("abx / {rule} / |cd"),
        ),
        (
            "<p>x</p><hr>",
            two,
            "|abcd",
            format!("pp / x / {rule} / |abcd"),
        ),
        (
            "<p>x</p><hr>",
            heading,
            "Ti|tle",
            format!("# Tix / {rule} / # |tle"),
        ),
        (
            "<p>x</p><hr>",
            list,
            "d|os",
            format!("- uno / - dx /   {rule} /   |os / - tres"),
        ),
        (
            "<p>x</p><hr>",
            sublist,
            "un|o",
            format!("- unx /   {rule} /   |o /   - nested / - dos"),
        ),
        (
            "<p>x</p><hr>",
            quote,
            "qu|ote",
            format!("> qux / > {rule} / > |ote"),
        ),
        (
            "<p>x</p><hr>",
            list,
            "|dos",
            format!("- uno / - x /   {rule} /   |dos / - tres"),
        ),
        (
            "<p>x</p><hr>",
            then,
            "abcd|",
            format!("abcdx / {rule} / |qq"),
        ),
        (
            "<h1>Intro</h1><hr>",
            paragraph,
            "ab|cd",
            format!("abIntro / {rule} / |cd"),
        ),
        (
            "<h1>Intro</h1><hr>",
            two,
            "|abcd",
            format!("pp / # Intro / {rule} / |abcd"),
        ),
        (
            "<h1>Intro</h1><hr>",
            heading,
            "Ti|tle",
            format!("# TiIntro / {rule} / # |tle"),
        ),
        (
            "<blockquote><p>q</p></blockquote><hr>",
            quote,
            "qu|ote",
            format!("> quq / {rule} / > |ote"),
        ),
        (
            "<p>x</p><hr><p>y</p>",
            paragraph,
            "ab|cd",
            format!("abx / {rule} / y|cd"),
        ),
    ];
    for (paste, setup, caret, expected) in cases {
        let mut ed = editor_at(setup, caret);
        ed.execute(Command::Paste(html(paste))).unwrap();
        let what = format!("{paste} into {setup} at {caret:?}");
        assert_eq!(&rendered(&ed), expected, "{what}");
        assert_valid(&ed, &what);
    }
}

#[test]
fn a_paste_ending_in_an_image_keeps_the_text_after_the_caret_out_of_it() {
    let mut ed = editor_at("<p>hello world</p>", "hel|lo world");
    ed.execute(Command::Paste(html(
        "<p>Intro</p><img src=\"photo.jpg\" alt=\"A photo\">",
    )))
    .unwrap();
    assert_eq!(rendered(&ed), "helIntro / [image]  / |lo world");
    assert_valid(&ed, "image");
}

#[test]
fn a_paste_that_ends_the_document_with_a_rule_or_an_image_selects_it() {
    let paste = |start: &Built, html: &str| {
        let mut ed = editor_for(start);
        ed.execute(Command::Paste(self::html(html))).unwrap();
        assert_valid(&ed, html);
        ed
    };
    let selected = [
        (
            r#"doc(p("<a>"))"#,
            "<ul><li><hr></li></ul>",
            r#"doc(ul(li(p(), "<a>", hr())))"#,
        ),
        (
            r#"doc(p("<a>"))"#,
            "<p>hello</p><hr>",
            r#"doc(p("hello"), "<a>", hr())"#,
        ),
        (r#"doc(p("<a>"))"#, "<hr>", r#"doc("<a>", hr())"#),
        (r#"doc(p("ab<a>"))"#, "<hr>", r#"doc(p("ab"), "<a>", hr())"#),
        (
            r#"doc(p("ab<a>"))"#,
            "<p>x</p><hr>",
            r#"doc(p("abx"), "<a>", hr())"#,
        ),
        (
            r#"doc(p("ab<a>"))"#,
            "<hr><hr>",
            r#"doc(p("ab"), hr(), "<a>", hr())"#,
        ),
        (
            r#"doc(blockquote(p("ab<a>")))"#,
            "<hr>",
            r#"doc(blockquote(p("ab"), "<a>", hr()))"#,
        ),
        (
            r#"doc(ul(li(p("ab<a>"))))"#,
            "<hr>",
            r#"doc(ul(li(p("ab"), "<a>", hr())))"#,
        ),
        (
            r#"doc(p("ab<a>"), hr())"#,
            "<hr>",
            r#"doc(p("ab"), hr(), "<a>", hr())"#,
        ),
        (
            r#"doc(p("ab<a>"), hr(), p("cd"))"#,
            "<p>x</p><hr>",
            r#"doc(p("abx"), hr(), "<a>", hr(), p("cd"))"#,
        ),
    ];
    for (start, html, expected) in selected {
        let ed = paste(&Built::from_notation(start), html);
        let expected = written(&Built::from_notation(expected));
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            expected,
            "{html}"
        );
        assert!(
            matches!(ed.selection(), Selection::Node { .. }),
            "{html}: {:?}",
            ed.selection()
        );
    }
    let followed = [
        (
            doc!(ul!(li!(p!("ab<a>")), li!(p!("cd")))),
            doc!(ul!(li!(p!("ab"), hr!()), li!(p!("<a>cd")))),
        ),
        (
            doc!(blockquote!(p!("ab<a>")), p!("cd")),
            doc!(blockquote!(p!("ab"), hr!()), p!("<a>cd")),
        ),
        (
            doc!(p!("ab<a>"), p!("cd")),
            doc!(p!("ab"), hr!(), p!("<a>cd")),
        ),
        (doc!(p!("ab<a>cd")), doc!(p!("ab"), hr!(), p!("<a>cd"))),
        (doc!(p!("<a>ab")), doc!(hr!(), p!("<a>ab"))),
        (
            doc!(table!(tr!(td!(p!("ab<a>")))), p!("cd")),
            doc!(table!(tr!(td!(p!("ab"), hr!()))), p!("<a>cd")),
        ),
        (
            doc!(table!(tr!(td!(p!("ab<a>")), td!(p!("cd"))))),
            doc!(table!(tr!(td!(p!("ab"), hr!()), td!(p!("<a>cd"))))),
        ),
    ];
    for (start, expected) in followed {
        assert_eq!(pasted_into(&start, "<hr>"), written(&expected));
    }
    for (html, text) in [
        ("<p>x</p><img src=\"y.png\">", "abx"),
        ("<img src=\"y.png\">", "ab"),
    ] {
        let ed = paste(&doc!(p!("ab<a>")), html);
        assert_eq!(rendered(&ed), format!("{text}⟨ / [image] ⟩"), "{html}");
        let image = ed.document().block(1).expect("the image");
        assert_eq!(ed.selection(), Selection::node(image.range.start), "{html}");
    }
}

#[test]
fn a_copied_paragraph_and_rule_paste_mid_sentence_with_the_text_after_the_rule() {
    let mut source = editor();
    source
        .execute(Command::Paste(html("<p>para</p><hr>")))
        .unwrap();
    source.execute(Command::SelectAll).unwrap();
    let payload = source.copy_selection().expect("a selection copies");
    assert!(payload.fragment.is_some());

    let mut ed = editor_at("<p>hello world</p>", "hel|lo world");
    ed.execute(Command::Paste(payload)).unwrap();
    assert_eq!(rendered(&ed), "helpara / [horizontal-rule]  / |lo world");
    assert_valid(&ed, "fragment");
}

#[test]
fn a_paste_ending_in_a_table_puts_the_text_after_the_caret_after_the_table() {
    let mut ed = editor_at("<p>abcd</p>", "ab|cd");
    ed.execute(Command::Paste(html(
        "<p>x</p><table><tr><td>a</td><td>b</td></tr></table>",
    )))
    .unwrap();
    assert_eq!(
        rendered(&ed),
        "abx / [table t0 r0c0] a / [table t0 r0c1] b / |cd"
    );
    assert_valid(&ed, "table");
}

fn pasted_into(start: &Built, html: &str) -> String {
    let mut ed = editor_for(start);
    let before = render(ed.document(), Some(ed.selection()));
    ed.execute(Command::Paste(ClipboardPayload {
        text: String::new(),
        html: Some(html.into()),
        fragment: None,
    }))
    .unwrap();
    let problems = ed.document().validate();
    assert!(problems.is_empty(), "{html} into {before}: {problems:?}");
    render(ed.document(), Some(ed.selection()))
}

fn written(built: &Built) -> String {
    render(&built.document(), Some(built.selection()))
}

#[test]
fn one_table_pasted_at_the_start_of_a_lists_first_item_goes_in_front_of_the_list() {
    let table = "<table><tr><td>t</td></tr></table>";
    let start = doc!(ul!(li!(p!("<a>uno")), li!(p!("dos"))));
    let expected = doc!(
        table!(tr!(td!(p!("t")))),
        ul!(li!(p!("<a>uno")), li!(p!("dos")))
    );
    assert_eq!(pasted_into(&start, table), written(&expected));

    let start = doc!(ul!(li!(p!("uno"), ul!(li!(p!("<a>sub"))))));
    let expected = doc!(ul!(li!(
        p!("uno"),
        table!(tr!(td!(p!("t")))),
        ul!(li!(p!("<a>sub")))
    )));
    assert_eq!(pasted_into(&start, table), written(&expected));

    let start = doc!(ul!(li!(p!("uno")), li!(p!("<a>dos"))));
    let expected = doc!(ul!(
        li!(p!("uno")),
        li!(p!(), table!(tr!(td!(p!("t")))), p!("<a>dos"))
    ));
    assert_eq!(pasted_into(&start, table), written(&expected));

    let start = doc!(ul!(li!(p!("uno"), p!("<a>dos"))));
    let expected = doc!(ul!(li!(p!("uno"), table!(tr!(td!(p!("t")))), p!("<a>dos"))));
    assert_eq!(pasted_into(&start, table), written(&expected));
}

#[test]
fn what_follows_a_table_pasted_into_an_empty_paragraph_stands_beside_it() {
    let empty = || doc!(p!("<a>"));
    let cases: [(&str, Built); 3] = [
        (
            "<table><tr><td>a</td></tr></table><p>c</p>",
            doc!(table!(tr!(td!(p!("a")))), p!("c<a>")),
        ),
        (
            "<table><tr><td>a</td></tr></table><table><tr><td>b</td></tr></table>",
            doc!(
                table!(tr!(td!(p!("a")))),
                table!(tr!(td!(p!("b<a>")))),
                p!()
            ),
        ),
        (
            "<blockquote><table><tr><td>a</td></tr></table><p>c</p></blockquote>",
            doc!(blockquote!(table!(tr!(td!(p!("a")))), p!("c<a>"))),
        ),
    ];
    for (html, expected) in cases {
        assert_eq!(pasted_into(&empty(), html), written(&expected), "{html}");
    }
}

#[test]
fn a_table_pasted_into_an_empty_paragraph_takes_its_place_in_one_step() {
    let table = "<table><tr><td>p</td><td>q</td></tr></table>";
    let cases: [(Built, Built); 3] = [
        (
            doc!(p!("<a>")),
            doc!(table!(tr!(td!(p!("p")), td!(p!("q<a>")))), p!()),
        ),
        (
            doc!(p!("<a>"), p!("b")),
            doc!(table!(tr!(td!(p!("p")), td!(p!("q")))), p!("<a>b")),
        ),
        (
            doc!(p!("a"), p!("<a>")),
            doc!(p!("a"), table!(tr!(td!(p!("p")), td!(p!("q<a>")))), p!()),
        ),
    ];
    for (start, expected) in cases {
        let mut ed = editor_for(&start);
        ed.execute(Command::Paste(ClipboardPayload {
            text: String::new(),
            html: Some(table.into()),
            fragment: None,
        }))
        .unwrap();
        let pasted = render(ed.document(), Some(ed.selection()));
        assert_eq!(pasted, written(&expected));
        assert!(ed.document().validate().is_empty(), "{pasted}");
        ed.execute(Command::Undo).unwrap();
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            written(&start),
            "undo of {pasted}"
        );
        ed.execute(Command::Redo).unwrap();
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            pasted,
            "redo of {pasted}"
        );
    }
}

#[test]
fn a_table_that_is_all_an_item_holds_pastes_after_the_item_it_closes() {
    let start = doc!(p!("ab<a>cd"));
    let html = "<p>x</p><ul><li><table><tr><td>t</td></tr></table></li></ul>";
    let expected = doc!(
        p!("abx"),
        ul!(li!(p!())),
        table!(tr!(td!(p!("t")))),
        p!("<a>cd")
    );
    assert_eq!(pasted_into(&start, html), written(&expected));
}

#[test]
fn an_item_opening_with_a_rule_or_a_table_pastes_where_tiptap_places_it() {
    let cases: [(&str, &str, &str); 26] = [
        (
            "<ul><li><hr></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p(), "<a>", hr)))"#,
        ),
        (
            "<ul><li><hr></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("ab"), hr, p("<a>cd"))"#,
        ),
        (
            "<ul><li><hr><p>x</p></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p(), hr, p("x<a>"))))"#,
        ),
        (
            "<ul><li><hr><p>x</p></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("ab"), hr, p("x<a>cd"))"#,
        ),
        (
            "<ul><li><hr>x</li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p(), hr, p("x<a>"))))"#,
        ),
        (
            "<ul><li><hr>x</li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("ab"), hr, p("x<a>cd"))"#,
        ),
        (
            "<ul><li><hr></li><li>y</li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p(), hr), li(p("y<a>"))))"#,
        ),
        (
            "<ul><li><hr></li><li>y</li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("ab"), hr, ul(li(p("y<a>cd"))))"#,
        ),
        (
            "<ul><li>a</li><li><hr><p>x</p></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p("a")), li(p())), hr, p("x<a>"))"#,
        ),
        (
            "<ul><li>a</li><li><hr><p>x</p></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("aba"), ul(li(p())), hr, p("x<a>cd"))"#,
        ),
        (
            "<ol><li><hr><p>x</p></li></ol>",
            r#"doc(p("<a>"))"#,
            r#"doc(ol(li(p(), hr, p("x<a>"))))"#,
        ),
        (
            "<ol><li><hr><p>x</p></li></ol>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("ab"), hr, p("x<a>cd"))"#,
        ),
        (
            "<ul><li>a<ul><li><hr><p>x</p></li></ul></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p("a"), ul(li(p())), hr, p("x<a>"))))"#,
        ),
        (
            "<ul><li>a<ul><li><hr><p>x</p></li></ul></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("aba"), ul(li(p())), hr, p("x<a>cd"))"#,
        ),
        (
            "<ul><li><hr><hr><p>x</p></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p(), hr, hr, p("x<a>"))))"#,
        ),
        (
            "<ul><li><hr><hr><p>x</p></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("ab"), hr, hr, p("x<a>cd"))"#,
        ),
        (
            "<p>z</p><ul><li><hr><p>x</p></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(p("z"), ul(li(p())), hr, p("x<a>"))"#,
        ),
        (
            "<p>z</p><ul><li><hr><p>x</p></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("abz"), ul(li(p())), hr, p("x<a>cd"))"#,
        ),
        (
            "<ol><li>a</li><li><hr></li><li>y</li></ol>",
            r#"doc(p("<a>"))"#,
            r#"doc(ol(li(p("a")), li(p())), hr, ul(li(p("y<a>"))))"#,
        ),
        (
            "<ol><li>a</li><li><hr></li><li>y</li></ol>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("aba"), ol(li(p())), hr, ul(li(p("y<a>cd"))))"#,
        ),
        (
            "<ul><li>a</li><li><hr><h2>h</h2></li><li>y</li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p("a")), li(p())), hr, h2("h"), ul(li(p("y<a>"))))"#,
        ),
        (
            "<ul><li>a</li><li><hr><h2>h</h2></li><li>y</li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("aba"), ul(li(p())), hr, h2("h"), ul(li(p("y<a>cd"))))"#,
        ),
        (
            "<ul><li>a</li><li><hr><ul><li>z</li></ul></li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p("a")), li(p())), hr, ul(li(p("z<a>"))))"#,
        ),
        (
            "<ul><li>a</li><li><hr><ul><li>z</li></ul></li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("aba"), ul(li(p())), hr, ul(li(p("z<a>cd"))))"#,
        ),
        (
            "<ul><li>a<ul><li>b</li><li><hr><p>x</p></li></ul><p>after</p></li><li>c</li></ul>",
            r#"doc(p("<a>"))"#,
            r#"doc(ul(li(p("a"), ul(li(p("b")), li(p())), hr, p("x"), p("after")), li(p("c<a>"))))"#,
        ),
        (
            "<ul><li>a<ul><li>b</li><li><hr><p>x</p></li></ul><p>after</p></li><li>c</li></ul>",
            r#"doc(p("ab<a>cd"))"#,
            r#"doc(p("aba"), ul(li(p("b")), li(p())), hr, p("x"), p("after"), ul(li(p("c<a>cd"))))"#,
        ),
    ];
    for (html, start, expected) in cases {
        let start = Built::from_notation(start);
        let expected = written(&Built::from_notation(expected));
        assert_eq!(pasted_into(&start, html), expected, "{html}");
    }
    let empty = || doc!(p!("<a>"));
    let mid = || doc!(p!("ab<a>cd"));
    let t = || table!(tr!(td!(p!("t"))));
    let tables = [
        (
            "<ul><li>{T}</li></ul>",
            mid(),
            doc!(p!("ab"), t(), p!("<a>cd")),
        ),
        (
            "<ul><li>{T}<p>x</p></li></ul>",
            empty(),
            doc!(ul!(li!(p!(), t(), p!("x<a>")))),
        ),
        (
            "<ul><li>{T}<p>x</p></li></ul>",
            mid(),
            doc!(p!("ab"), t(), p!("x<a>cd")),
        ),
        (
            "<ul><li>{T}<p>x</p></li><li>y</li></ul>",
            empty(),
            doc!(ul!(li!(p!(), t(), p!("x")), li!(p!("y<a>")))),
        ),
        (
            "<ul><li>{T}<p>x</p></li><li>y</li></ul>",
            mid(),
            doc!(p!("ab"), t(), p!("x"), ul!(li!(p!("y<a>cd")))),
        ),
        (
            "<ul><li>a</li><li>{T}<p>x</p></li></ul>",
            empty(),
            doc!(ul!(li!(p!("a")), li!(p!())), t(), p!("x<a>")),
        ),
        (
            "<ul><li>a</li><li>{T}<p>x</p></li></ul>",
            mid(),
            doc!(p!("aba"), ul!(li!(p!())), t(), p!("x<a>cd")),
        ),
        (
            "<ol><li>a</li><li>{T}</li><li>y</li></ol>",
            empty(),
            doc!(ol!(li!(p!("a")), li!(p!())), t(), ul!(li!(p!("y<a>")))),
        ),
        (
            "<ol><li>a</li><li>{T}</li><li>y</li></ol>",
            mid(),
            doc!(p!("aba"), ol!(li!(p!())), t(), ul!(li!(p!("y<a>cd")))),
        ),
        (
            "<ul><li>{T}</li></ul>",
            empty(),
            doc!(ul!(li!(p!(), table!(tr!(td!(p!("t<a>")))))), p!()),
        ),
    ];
    for (html, start, expected) in tables {
        let html = html.replace("{T}", "<table><tr><td>t</td></tr></table>");
        assert_eq!(pasted_into(&start, &html), written(&expected), "{html}");
    }
}

#[test]
fn a_table_pasted_into_an_empty_quoted_paragraph_is_placed_whole() {
    let start = doc!(blockquote!(p!("<a>")));
    let expected = doc!(
        blockquote!(table!(tr!(td!(blockquote!(p!("a"))), td!(p!("b<a>"))))),
        p!()
    );
    let html =
        "<table><tr><td><blockquote><p>a</p></blockquote></td><td><p>b</p></td></tr></table>";
    assert_eq!(pasted_into(&start, html), written(&expected));
}

fn pastes_as_the_reference_does(html: &str, cases: &[(&str, &str)]) {
    for (start, expected) in cases {
        let start = Built::from_notation(start);
        let expected = written(&Built::from_notation(expected));
        assert_eq!(pasted_into(&start, html), expected, "{html}");
    }
}

#[test]
fn a_pasted_items_second_paragraph_stays_in_the_item() {
    pastes_as_the_reference_does(
        "<ul><li><p>one</p><p>para</p></li><li>two</li></ul>",
        &[
            (
                r#"doc(p("<a>"))"#,
                r#"doc(ul(li(p("one"), p("para")), li(p("two<a>"))))"#,
            ),
            (
                r#"doc(p("ab<a>cd"))"#,
                r#"doc(p("abone"), p("para"), ul(li(p("two<a>cd"))))"#,
            ),
            (
                r#"doc(blockquote(p("qu<a>ote")))"#,
                r#"doc(blockquote(p("quone"), p("para"), ul(li(p("two<a>ote")))))"#,
            ),
            (
                r#"doc(ul(li(p("uno")), li(p("d<a>os")), li(p("tres"))))"#,
                r#"doc(ul(li(p("uno")), li(p("done"), p("para")), li(p("two<a>os")), li(p("tres"))))"#,
            ),
            (
                r#"doc(ul(li(p("uno"), ul(li(p("<a>nested")), li(p("more")))), li(p("dos"))))"#,
                r#"doc(ul(li(p("uno"), ul(li(p("one"), p("para")), li(p("two<a>nested")), li(p("more")))), li(p("dos"))))"#,
            ),
        ],
    );
}

#[test]
fn a_run_opening_inside_an_item_at_the_start_of_a_paragraph_stays_well_formed() {
    for start in [
        doc!(p!("pp"), p!("<a>abcd")),
        doc!(ul!(li!(p!("uno"), blockquote!(p!("<a>abcd"))))),
    ] {
        let after = pasted_into(&start, "<ul><li><hr><img src=\"i.png\"><p>y</p></li></ul>");
        assert!(after.contains("hr, img"), "{after}");
    }
}

#[test]
fn the_rest_of_a_list_goes_on_in_the_pasted_one_within_its_cell() {
    let start = doc!(
        table!(tr!(
            td!(ol!(li!(p!("o<a>ne")), li!(p!("two")))),
            td!(ol!(li!(p!("three")), li!(p!("four"))))
        )),
        p!("z")
    );
    let expected = doc!(
        table!(tr!(
            td!(
                ol!(li!(p!("oone"))),
                ul!(li!(p!("two<a>ne")), li!(p!("two")))
            ),
            td!(ol!(li!(p!("three")), li!(p!("four"))))
        )),
        p!("z")
    );
    assert_eq!(
        pasted_into(&start, "<ol><li>one</li></ol><ul><li>two</li></ul>"),
        written(&expected)
    );
}

fn table_target(start: &str) -> Option<Built> {
    Some(match start {
        r#"doc(table(tr(td(p("x<a>1")), td(p("y1"))), tr(td(p("x2")), td(p("y2")))))"# => {
            doc!(table!(
                tr!(td!(p!("x<a>1")), td!(p!("y1"))),
                tr!(td!(p!("x2")), td!(p!("y2")))
            ))
        }
        r#"doc(table(tr(td(ul(li(p("c<a>c")))), td(p("d")))), p("z"))"# => doc!(
            table!(tr!(td!(ul!(li!(p!("c<a>c")))), td!(p!("d")))),
            p!("z")
        ),
        r#"doc(table(tr(td(p("<a>c")), td(p("d")))), p("z"))"# => {
            doc!(table!(tr!(td!(p!("<a>c")), td!(p!("d")))), p!("z"))
        }
        r#"doc(table(tr(td(p("c"), p("<a>e")), td(p("d")))), p("z"))"# => {
            doc!(table!(tr!(td!(p!("c"), p!("<a>e")), td!(p!("d")))), p!("z"))
        }
        r#"doc(table(tr(td(ul(li(p("<a>c")))), td(p("d")))), p("z"))"# => doc!(
            table!(tr!(td!(ul!(li!(p!("<a>c")))), td!(p!("d")))),
            p!("z")
        ),
        _ => return None,
    })
}

fn every_case_holds<'a>(lines: impl Iterator<Item = &'a str>, text: &str) -> usize {
    let mut cases = 0;
    for line in lines {
        let mut fields = line.split('\t');
        let (Some(start), Some(html), Some(end)) = (fields.next(), fields.next(), fields.next())
        else {
            panic!("a grid line has three fields: {line}");
        };
        let html = html
            .strip_prefix('"')
            .and_then(|h| h.strip_suffix('"'))
            .expect("the HTML is a JSON string")
            .replace("\\\"", "\"")
            .replace("\\n", "\n");
        let start = table_target(start).unwrap_or_else(|| Built::from_notation(start));
        let expected = if end.contains("table(") {
            end.replace("hr()", "hr")
        } else {
            written(&Built::from_notation(end))
        };
        let mut ed = editor_for(&start);
        let before = render(ed.document(), Some(ed.selection()));
        ed.execute(Command::Paste(ClipboardPayload {
            text: text.into(),
            html: Some(html.clone()),
            fragment: None,
        }))
        .unwrap();
        let problems = ed.document().validate();
        assert!(problems.is_empty(), "{html} into {before}: {problems:?}");
        assert_eq!(
            render(ed.document(), Some(ed.selection())),
            expected,
            "{html} into {before}"
        );
        cases += 1;
    }
    cases
}

#[test]
fn every_paste_of_the_nested_grids_lands_where_tiptap_puts_it() {
    let grid = include_str!("oracle/followups/grid-out.tsv");
    let grid2 = include_str!("oracle/followups/grid2-out.tsv");
    assert_eq!(every_case_holds(grid.lines(), "plain fallback"), 650);
    assert_eq!(every_case_holds(grid2.lines(), "plain fallback"), 312);
}

#[test]
fn every_paste_opening_with_a_rule_lands_where_tiptap_puts_it() {
    let grid = include_str!("oracle/followups/rule-grid-out.tsv");
    assert_eq!(every_case_holds(grid.lines(), ""), 192);
    let quoted = include_str!("oracle/followups/quoted-rule-out.tsv")
        .lines()
        .filter(|line| !(line.starts_with("doc(table") && line.contains("<table>")));
    assert_eq!(every_case_holds(quoted, ""), 47);
}

fn copied_from_another_schema() -> ClipboardPayload {
    use proseframe::model::{AttrKind, AttrSpec, Block, BlockSpec, Mark, MarkSpec, Schema};
    use proseframe::model::{Range, builtin};
    let mut schema = Schema::builtin();
    schema
        .add_mark(MarkSpec::with_attr(
            "highlight",
            AttrSpec::new("color", AttrKind::Str),
        ))
        .unwrap()
        .add_block(BlockSpec::text("callout").attr(AttrSpec::new("tone", AttrKind::Str)))
        .unwrap()
        .add_block(BlockSpec::container("aside"))
        .unwrap();
    let mut doc = testing::fresh_with_schema(schema.clone());
    doc.insert(1, "hello world").unwrap();
    doc.set_mark(
        Range::new(1, 6),
        &Mark::with_attr("highlight", "color", "yellow"),
        true,
    )
    .unwrap();
    doc.split_block(doc.len(), Block::new("callout").with_attr("tone", "warm"))
        .unwrap();
    doc.insert(doc.len(), "note").unwrap();
    let heading = Block::new(builtin::HEADING)
        .with_attr("level", 2_i64)
        .within("aside");
    doc.split_block(doc.len(), heading).unwrap();
    doc.insert(doc.len(), "inside").unwrap();
    let mut config = SurfaceConfig::rich_text_for(Platform::Mac);
    config.allowed_blocks = SurfaceConfig::every_block_of(&schema);
    let mut source = Editor::with_document(doc, config);
    source.execute(Command::SelectAll).unwrap();
    source.copy_selection().expect("a selection copies")
}

#[test]
fn a_copy_from_another_schema_pastes_what_this_schema_holds() {
    let payload = copied_from_another_schema();
    for (route, payload) in [
        ("fragment", payload.clone()),
        (
            "html",
            ClipboardPayload {
                fragment: None,
                ..payload
            },
        ),
    ] {
        let mut ed = editor();
        ed.execute(Command::Paste(payload)).unwrap();
        assert_eq!(rendered(&ed), "hello world / note / ## inside|", "{route}");
        assert_valid(&ed, route);
    }
}

#[test]
fn a_copied_mixed_nested_list_pastes_with_its_chain_of_item_kinds() {
    let nested = doc!(ul!(li!(
        p!("Outer"),
        ol!(li!(p!("Numbered"), ul!(li!(p!("Deep")))))
    )));
    let mut source = editor_for(&nested);
    source.execute(Command::SelectAll).unwrap();
    let payload = source.copy_selection().expect("a selection copies");
    let expected = r#"doc(ul(li(p("Outer"), ol(li(p("Numbered"), ul(li(p("Deep"))))))))"#;
    assert_eq!(render(source.document(), None), expected);
    for (route, payload) in [
        ("fragment", payload.clone()),
        (
            "html",
            ClipboardPayload {
                fragment: None,
                ..payload
            },
        ),
    ] {
        let mut ed = editor();
        ed.execute(Command::Paste(payload)).unwrap();
        assert_eq!(render(ed.document(), None), expected, "{route}");
    }
}

#[test]
fn a_pasted_mark_keeps_only_the_attributes_this_schema_declares() {
    use proseframe::model::{MarkSpec, Schema};
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("highlight")).unwrap();
    for (route, payload) in [
        ("fragment", copied_from_another_schema()),
        (
            "html",
            ClipboardPayload {
                fragment: None,
                ..copied_from_another_schema()
            },
        ),
    ] {
        let mut ed = Editor::with_document(
            testing::fresh_with_schema(schema.clone()),
            SurfaceConfig::rich_text_for(Platform::Mac),
        );
        ed.execute(Command::Paste(payload)).unwrap();
        assert_eq!(
            rendered(&ed),
            "{highlight=true}hello{/highlight} world / note / ## inside|",
            "{route}"
        );
        assert_valid(&ed, route);
    }
}

#[test]
fn a_foreign_mark_or_attribute_costs_itself_and_not_the_paste() {
    for (html, expected) in [
        ("<p>a <span data-mark-key=\"a:b\">x</span> b</p>", "a x b|"),
        (
            "<p>a <span data-mark-key=\"bold\" data-mark-value=\"1\">x</span> b</p>",
            "a **x** b|",
        ),
        (
            "<p>a <span data-mark-key=\"link\" data-mark-value=\"https://a.test\">x</span> b</p>",
            "a x b|",
        ),
        ("<h1 data-attr-level=\"x\">x</h1>", "# x|"),
        ("<p data-attr-tone=\"warm\">x</p>", "x|"),
        (
            "<p>before</p><img src=\"a.png\" width=\"-5\">",
            "before⟨ / [image] ⟩",
        ),
    ] {
        let mut ed = editor();
        let outcome = ed.execute(Command::Paste(self::html(html)));
        assert!(outcome.is_ok(), "{html}: {outcome:?}");
        assert_eq!(rendered(&ed), expected, "{html}");
        assert_valid(&ed, html);
    }
    let mut ed = editor();
    ed.execute(Command::Paste(html("<img src=\"a.png\" width=\"-5\">")))
        .unwrap();
    let image = ed
        .document()
        .blocks()
        .find(|b| b.block.type_name == "image")
        .expect("an image");
    assert_eq!(image.block.str_attr("src"), Some("a.png"));
    assert_eq!(image.block.attr("width"), None);
}

#[test]
fn the_caret_after_paste_rules_is_where_the_pasted_text_ends() {
    for (text, expected) in [
        ("**x** y", "ab**x** y|cd"),
        ("**x**", "ab**x**|cd"),
        ("*a* **b** ~~c~~ `d` e", "ab*a* **b** ~~c~~ `d` e|cd"),
        ("one **x**\ntwo *y* z", "abone **x** / two *y* z|cd"),
    ] {
        let mut ed = editor_at("<p>abcd</p>", "ab|cd");
        ed.execute(Command::Paste(ClipboardPayload::plain(text)))
            .unwrap();
        assert_eq!(rendered(&ed), expected, "{text:?}");
    }
}

#[test]
fn this_apps_own_copy_pastes_without_the_paste_rules() {
    let literal = "a *b* c **d** `e`";
    let mut doc = testing::fresh();
    doc.insert(1, literal).unwrap();
    let mut source = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    source.execute(Command::SelectAll).unwrap();
    let payload = source.copy_selection().unwrap();

    let marked =
        |ed: &Editor| (0..ed.document().len()).any(|p| !ed.document().marks_at(p).is_empty());

    let mut ed = editor();
    ed.execute(Command::Paste(payload)).unwrap();
    assert!(ed.document().text().contains(literal), "{}", rendered(&ed));
    assert!(!marked(&ed), "{}", rendered(&ed));

    let mut ed = editor();
    ed.execute(Command::Paste(ClipboardPayload::plain(literal)))
        .unwrap();
    assert!(
        ed.document().text().contains("a b c d e"),
        "{}",
        rendered(&ed)
    );
    assert!(marked(&ed), "plain text is Markdown to the paste rules");
}

#[test]
fn this_apps_html_pastes_without_the_paste_rules() {
    let literal = "a *b* c **d** `e`";
    let mut doc = testing::fresh();
    doc.insert(1, literal).unwrap();
    let mut source = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    source.execute(Command::SelectAll).unwrap();
    let copied = source.copy_selection().unwrap().html.unwrap();
    assert!(
        copied.starts_with("<p data-proseframe=\"\">"),
        "the first element carries the mark: {copied}"
    );

    let marked =
        |ed: &Editor| (0..ed.document().len()).any(|p| !ed.document().marks_at(p).is_empty());
    let from_prosemirror = format!("<p data-pm-slice=\"1 1 []\">{literal}</p>");
    let from_elsewhere = format!("<p>{literal}</p>");
    for (html, kept) in [
        (copied.as_str(), true),
        (from_prosemirror.as_str(), true),
        (from_elsewhere.as_str(), false),
    ] {
        let mut ed = editor();
        ed.execute(Command::Paste(ClipboardPayload {
            text: literal.into(),
            html: Some(html.into()),
            fragment: None,
        }))
        .unwrap();
        assert_eq!(
            ed.document().text().contains(literal),
            kept,
            "{html}: {}",
            rendered(&ed)
        );
        assert_eq!(marked(&ed), !kept, "{html}: {}", rendered(&ed));
    }
}

#[test]
fn select_all_copies_a_document_that_is_one_block_atom() {
    for (setup, expected) in [
        ("<hr>", "horizontal-rule"),
        ("<img src=\"a.png\">", "image"),
    ] {
        let mut source = editor();
        source.execute(Command::Paste(html(setup))).unwrap();
        source.execute(Command::SelectAll).unwrap();
        let payload = source.copy_selection().expect("the atom copies");
        let mut ed = editor();
        ed.execute(Command::Paste(payload)).unwrap();
        let types: Vec<String> = ed.document().blocks().map(|b| b.block.type_name).collect();
        assert_eq!(types, vec![expected], "{setup}");
        assert_valid(&ed, setup);
    }
}

fn copied_html(ed: &mut Editor) -> String {
    ed.execute(Command::SelectAll).unwrap();
    let outcome = ed.execute(Command::Copy).unwrap();
    outcome
        .clipboard()
        .and_then(|payload| payload.html.clone())
        .unwrap_or_default()
}

#[test]
fn a_pasted_link_to_a_script_arrives_as_plain_text() {
    for href in [
        "javascript:alert(document.cookie)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript:msgbox(1)",
        "file:///etc/passwd",
    ] {
        let mut ed = editor();
        ed.execute(Command::Paste(html(&format!(
            "<p>a <a href=\"{href}\">click</a> b</p>"
        ))))
        .unwrap();
        assert_eq!(rendered(&ed), "a click b|", "{href}");
        let copied = copied_html(&mut ed);
        assert!(!copied.contains(href), "{href}: copied {copied}");
    }
}

#[test]
fn a_link_to_a_script_in_the_document_neither_copies_nor_pastes_as_a_link() {
    use proseframe::model::Range;
    use proseframe::model::{Mark, builtin};
    let mut doc = testing::fresh();
    doc.insert(1, "a click b").unwrap();
    let evil = Mark::with_attr(builtin::LINK, "href", "javascript:alert(1)");
    doc.set_mark(Range::new(3, 8), &evil, true).unwrap();
    let mut source = Editor::with_document(doc, SurfaceConfig::rich_text_for(Platform::Mac));
    source.execute(Command::SelectAll).unwrap();
    let payload = source.copy_selection().unwrap();
    let copied = payload.html.clone().unwrap_or_default();
    assert!(!copied.contains("javascript"), "copied {copied}");

    let mut ed = editor();
    ed.execute(Command::Paste(payload)).unwrap();
    assert_eq!(rendered(&ed), "a click b|");
}
