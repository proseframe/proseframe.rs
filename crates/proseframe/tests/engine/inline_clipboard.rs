use crate::engine::inline_show;
use inline_show::{oracle, section, show};

use std::collections::BTreeMap;
use std::rc::Rc;

use proseframe::engine::{
    ClipboardPayload, Command, Editor, InlineText, InstanceCodec, Selection, SurfaceConfig,
};
use proseframe::model::testing;
use proseframe::model::{
    AttrKind, AttrSpec, AttrValue, Document, FragmentAtom, InlineFragment, InlineSpec, MarkSpec,
    PasteOpen, Payload, Schema,
};

fn schema_with(ig: InlineSpec) -> Schema {
    let mut schema = Schema::builtin();
    schema.add_mark(MarkSpec::flag("img").atomic()).unwrap();
    schema.add_inline(ig).unwrap();
    schema
        .add_inline(InlineSpec::container("m").content("img text*").unwrap())
        .unwrap();
    schema
        .add_inline(InlineSpec::container("g").content("(text* m)+").unwrap())
        .unwrap();
    schema
        .add_inline(
            InlineSpec::container("fn")
                .content("text*")
                .unwrap()
                .atom(true),
        )
        .unwrap();
    schema
}

fn schema() -> Schema {
    schema_with(InlineSpec::container("ig").content("text*").unwrap())
}

fn img() -> Payload {
    Payload::new().with("text", "img")
}

fn doc_in(schema: Schema, name: &str) -> Document {
    let mut d = testing::fresh_with_schema(schema);
    let none = BTreeMap::new;
    let text = |s: &str| InlineFragment::new().text(s);
    let m = |suffix: &str| InlineFragment::new().atom("img", img()).text(suffix);
    match name {
        "A" | "E" | "B" | "F" => {
            d.insert(1, "abcd").unwrap();
            match name {
                "A" => d.insert_inline_with(3, "ig", &none(), &text("xy")),
                "E" => d.insert_inline(3, "ig", &none()),
                "B" => {
                    let content = text("s")
                        .inline("m", none(), m("x"))
                        .inline("m", none(), m(""));
                    d.insert_inline_with(3, "g", &none(), &content)
                }
                _ => d.insert_inline_with(3, "fn", &none(), &text("xy")),
            }
            .unwrap();
        }
        "T1" => {
            d.insert(1, "efgh").unwrap();
            d.insert_inline_with(3, "ig", &none(), &text("pq")).unwrap();
        }
        "T2" => {
            d.insert(1, "ef").unwrap();
        }
        "T3" => {
            d.insert(1, "ab").unwrap();
            d.split_block(3, proseframe::model::BlockType::Paragraph)
                .unwrap();
            d.insert(4, "zz").unwrap();
            let group = InlineFragment::new().inline("m", none(), m("uv"));
            d.insert_inline_with(3, "g", &none(), &group).unwrap();
        }
        other => panic!("no document {other}"),
    }
    testing::without_history(&mut d)
}

fn doc(name: &str) -> Document {
    doc_in(schema(), name)
}

fn target_caret(name: &str) -> usize {
    match name {
        "T1" => 5,
        "T2" => 2,
        _ => 7,
    }
}

fn editor(d: Document, selection: Selection) -> Editor {
    let mut ed = Editor::with_document(d, SurfaceConfig::rich_text());
    ed.set_selection(selection).unwrap();
    ed
}

struct Silent;

impl InstanceCodec for Silent {
    fn plain_text(&self, _atom: &FragmentAtom) -> Option<String> {
        Some(String::new())
    }
}

fn copy(name: &str, from: usize, to: usize) -> ClipboardPayload {
    let mut ed = editor(
        doc(name),
        Selection::Text {
            anchor: from,
            head: to,
            anchor_inner: 0,
            head_inner: 0,
        },
    );
    ed.register_atom_codec("img", Rc::new(Silent));
    ed.copy_selection().unwrap()
}

fn paste_into(name: &str, payload: &ClipboardPayload) -> String {
    let mut ed = editor(doc(name), Selection::caret(target_caret(name)));
    let outcome = ed.execute(Command::Paste(payload.clone())).unwrap();
    assert!(outcome.is_applied(), "{name}: {outcome:?}");
    show(ed.document(), Some(&ed.selection()))
}

fn printed(title: &str) -> (String, [String; 3]) {
    let lines = section(&oracle("inline/inline-out.txt"), 8);
    let k = lines
        .iter()
        .position(|l| l.trim().starts_with(title))
        .unwrap_or_else(|| panic!("no case {title:?}"));
    let text = lines[k + 2]
        .rsplit_once("text=\"")
        .unwrap()
        .1
        .trim_end_matches('"')
        .to_owned();
    let result = |n: usize| {
        let line = lines[k + 3 + 2 * n].trim();
        let slice = line.split_once(": slice ").unwrap().1.trim().to_owned();
        let html = lines[k + 4 + 2 * n].trim();
        let html = html
            .strip_prefix("html")
            .unwrap()
            .trim()
            .trim_end_matches("(doPaste handled it)")
            .trim()
            .to_owned();
        assert_eq!(
            slice, html,
            "{title}: the run's slice and HTML pastes agree"
        );
        slice
    };
    (text, [result(0), result(1), result(2)])
}

const PASTE_NO_SPLIT: &str = "a paste never splits an inline node";

type Case = (
    &'static str,
    &'static str,
    usize,
    usize,
    [Option<&'static str>; 3],
);

const CASES: &[Case] = &[
    (
        "doc A from outside into the content",
        "A",
        2,
        5,
        [
            Some("p(\"ef\", ig(\"pbx<a>q\"), \"gh\")"),
            None,
            Some("p(\"ab\", g(m(img(), \"ubx<a>v\"))), p(\"zz\")"),
        ],
    ),
    (
        "doc A from the content out",
        "A",
        5,
        8,
        [Some("p(\"ef\", ig(\"pyc<a>q\"), \"gh\")"), None, None],
    ),
    (
        "doc A all of the content, inside",
        "A",
        4,
        6,
        [None, None, None],
    ),
    ("doc A one character inside", "A", 5, 6, [None, None, None]),
    (
        "doc A the whole node as a text range",
        "A",
        3,
        7,
        [
            Some("p(\"ef\", ig(\"pxy<a>q\"), \"gh\")"),
            None,
            Some("p(\"ab\", g(m(img(), \"uxy<a>v\"))), p(\"zz\")"),
        ],
    ),
    ("doc B text inside a member", "B", 7, 8, [None, None, None]),
    (
        "doc B from outside into a member",
        "B",
        2,
        8,
        [
            Some("p(\"ef\", ig(\"pbsimgx<a>q\"), \"gh\")"),
            None,
            Some("p(\"ab\", g(m(img(), \"ubsimgx<a>v\"))), p(\"zz\")"),
        ],
    ),
    (
        "doc B from inside a member out of the group",
        "B",
        7,
        14,
        [
            Some("p(\"ef\", ig(\"pximgc<a>q\"), \"gh\")"),
            Some("p(\"ex\", m(img()), \"c<a>f\")"),
            Some("p(\"ab\", g(m(img(), \"uximgc<a>v\"))), p(\"zz\")"),
        ],
    ),
    (
        "doc F all of a footnote's content",
        "F",
        4,
        6,
        [None, None, None],
    ),
    (
        "doc F from outside into a footnote",
        "F",
        2,
        5,
        [
            Some("p(\"ef\", ig(\"pbx<a>q\"), \"gh\")"),
            None,
            Some("p(\"ab\", g(m(img(), \"ubx<a>v\"))), p(\"zz\")"),
        ],
    ),
];

#[test]
fn a_copy_cut_through_a_node_pastes_as_the_run_says_without_splitting_the_target() {
    let mut agreed = 0;
    for &(title, name, from, to, ours) in CASES {
        let (text, theirs) = printed(title);
        let payload = copy(name, from, to);
        assert_eq!(payload.text, text, "{title}: the plain text");
        for (k, target) in ["T1", "T2", "T3"].into_iter().enumerate() {
            let pasted = paste_into(target, &payload);
            match ours[k] {
                None => {
                    assert_eq!(pasted, theirs[k], "{title} -> {target}");
                    agreed += 1;
                }
                Some(ours) => {
                    assert_ne!(ours, theirs[k], "{title} -> {target}: not a departure");
                    assert_eq!(pasted, ours, "{title} -> {target} ({PASTE_NO_SPLIT})");
                }
            }
        }
    }
    assert_eq!(agreed, 18);
}

#[test]
fn the_html_of_a_copy_pastes_as_its_fragment_does() {
    for &(title, name, from, to, _) in CASES {
        let payload = copy(name, from, to);
        let html = ClipboardPayload {
            text: payload.text.clone(),
            fragment: None,
            html: payload.html.clone(),
        };
        for target in ["T1", "T2", "T3"] {
            assert_eq!(
                paste_into(target, &html),
                paste_into(target, &payload),
                "{title} -> {target}: {:?}",
                payload.html
            );
        }
    }
}

#[test]
fn a_copy_of_a_node_selection_holds_the_node_whole() {
    for (name, open, text) in [
        ("A", 3, "xy"),
        ("E", 3, ""),
        ("B", 3, "sx"),
        ("B", 5, "x"),
        ("B", 9, ""),
        ("F", 3, "xy"),
    ] {
        let d = doc(name);
        let node = d.inline_at(open + 1).into_iter().last().unwrap();
        let node = d
            .inline_nodes()
            .into_iter()
            .find(|n| n.open == open)
            .unwrap_or(node);
        let mut ed = editor(d, Selection::inline(&node));
        ed.register_atom_codec("img", Rc::new(Silent));
        let payload = ed.copy_selection().unwrap();
        assert_eq!(payload.text, text, "{name}@{open}");
        let fragment = payload.fragment.as_ref().unwrap();
        let tokens: Vec<_> = fragment.tokens().collect();
        assert_eq!(
            tokens.first().map(|t| t.id.as_str()),
            Some(node.id.instance())
        );
        assert_eq!(
            tokens.last().map(|t| t.id.as_str()),
            Some(node.id.instance())
        );
        let pasted = paste_into("T2", &payload);
        assert!(
            pasted.starts_with(&format!("p(\"e\", {}(", node.family())),
            "{name}@{open}: {pasted}"
        );
    }
}

#[test]
fn plain_text_reads_a_node_as_what_it_holds() {
    let lines = section(&oracle("inline/inline-out.txt"), 11);
    for name in ["A", "B", "F", "E"] {
        let line = lines
            .iter()
            .position(|l| l.trim().starts_with(&format!("doc {name}:")))
            .map(|k| lines[k + 1].clone())
            .unwrap();
        let theirs = line
            .split_once("text=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0
            .to_owned();
        let end = match name {
            "B" => 15,
            "E" => 7,
            _ => 9,
        };
        let payload = copy(name, 1, end);
        assert_eq!(payload.text, theirs, "doc {name}");
    }
}

struct GroupText;

impl InstanceCodec for GroupText {
    fn inline_text(&self, node: &InlineText<'_>) -> Option<String> {
        match node.family {
            "g" => Some(format!(
                "{}{}{}",
                if node.open { "(" } else { "" },
                node.content.trim_end_matches("; "),
                if node.close { ")" } else { "" },
            )),
            "m" => Some(format!("{}; ", node.content)),
            _ => None,
        }
    }

    fn plain_text(&self, atom: &FragmentAtom) -> Option<String> {
        atom.meta.str("text").map(str::to_owned)
    }
}

#[test]
fn a_codec_gives_a_node_its_chrome_in_plain_text() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "ab").unwrap();
    let none = BTreeMap::new;
    let reference = |name: &str| Payload::new().with("text", name);
    let member = |name: &str, suffix: &str| {
        InlineFragment::new()
            .atom("img", reference(name))
            .text(suffix)
    };
    let group = InlineFragment::new()
        .text("see ")
        .inline("m", none(), member("Smith", ", 2020, p. 41"))
        .inline("m", none(), member("Perry", ", 2021"));
    d.insert_inline_with(2, "g", &none(), &group).unwrap();
    let end = d.inline_nodes()[0].close + 1;
    let mut ed = editor(
        testing::without_history(&mut d),
        Selection::Text {
            anchor: 1,
            head: end + 1,
            anchor_inner: 0,
            head_inner: 0,
        },
    );
    ed.register_atom_codec("g", Rc::new(GroupText));
    ed.register_atom_codec("m", Rc::new(GroupText));
    ed.register_atom_codec("img", Rc::new(GroupText));
    let payload = ed.copy_selection().unwrap();
    assert_eq!(payload.text, "a(see Smith, 2020, p. 41; Perry, 2021)b");
    ed.set_selection(Selection::Text {
        anchor: 3,
        head: end + 1,
        anchor_inner: 0,
        head_inner: 0,
    })
    .unwrap();
    assert_eq!(
        ed.copy_selection().unwrap().text,
        "see Smith, 2020, p. 41; Perry, 2021)b"
    );
}

struct FollowedText;

impl InstanceCodec for FollowedText {
    fn inline_text(&self, node: &InlineText<'_>) -> Option<String> {
        match node.family {
            "g" => Some(format!(
                "{}{}{}",
                if node.open { "(" } else { "" },
                node.content,
                if node.close { ")" } else { "" },
            )),
            "m" if node.close && node.followed_by == Some("m") => {
                Some(format!("{}; ", node.content))
            }
            "m" => Some(node.content.to_owned()),
            _ => None,
        }
    }

    fn plain_text(&self, atom: &FragmentAtom) -> Option<String> {
        atom.meta.str("text").map(str::to_owned)
    }
}

#[test]
fn a_codec_is_told_what_follows_a_node_in_the_document() {
    let mut d = testing::fresh_with_schema(schema());
    d.insert(1, "ab").unwrap();
    let none = BTreeMap::new;
    let reference = |name: &str| Payload::new().with("text", name);
    let member = |name: &str, suffix: &str| {
        InlineFragment::new()
            .atom("img", reference(name))
            .text(suffix)
    };
    let group = InlineFragment::new()
        .text("see ")
        .inline("m", none(), member("Smith", ", 2020, p. 41"))
        .inline("m", none(), member("Perry", ", 2021"));
    d.insert_inline_with(2, "g", &none(), &group).unwrap();
    let nodes = d.inline_nodes();
    let (g, smith, perry) = (nodes[0].clone(), nodes[1].clone(), nodes[2].clone());
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(1));
    for family in ["g", "m", "img"] {
        ed.register_atom_codec(family, Rc::new(FollowedText));
    }
    let mut copy = |selection: Selection| {
        ed.set_selection(selection).unwrap();
        ed.copy_selection().unwrap()
    };
    let text = |anchor: usize, head: usize| Selection::new(anchor, head);
    assert_eq!(copy(Selection::inline(&perry)).text, "Perry, 2021");
    assert_eq!(copy(Selection::inline(&smith)).text, "Smith, 2020, p. 41; ");
    assert_eq!(
        copy(text(1, smith.close + 1)).text,
        "a(see Smith, 2020, p. 41; "
    );
    let whole = copy(text(1, g.close + 2));
    assert_eq!(whole.text, "a(see Smith, 2020, p. 41; Perry, 2021)b");
    let smith_only = copy(Selection::inline(&smith));
    let alone = |payload: &ClipboardPayload| {
        let fragment = payload.fragment.as_ref().unwrap();
        fragment.plain_text_with(ed.document().schema(), ed.atom_codecs())
    };
    assert_eq!(alone(&whole), whole.text);
    assert_eq!(alone(&smith_only), "Smith, 2020, p. 41");
}

#[test]
fn a_pasted_node_keeps_its_id_only_where_it_is_free() {
    let ig = InlineSpec::container("ig")
        .content("text*")
        .unwrap()
        .attr(AttrSpec::new("tone", AttrKind::Str));
    let mut d = testing::fresh_with_schema(schema_with(ig));
    d.insert(1, "abcd").unwrap();
    let attrs = BTreeMap::from([("tone".to_owned(), AttrValue::from("warm"))]);
    let id = d
        .insert_inline_with(3, "ig", &attrs, &InlineFragment::new().text("xy"))
        .unwrap();
    let mut ed = editor(testing::without_history(&mut d), Selection::new(3, 7));
    let copied = ed.copy_selection().unwrap();
    ed.set_selection(Selection::caret(9)).unwrap();
    ed.execute(Command::Paste(copied.clone())).unwrap();
    let nodes = ed.document().inline_nodes();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].id, id);
    assert_ne!(nodes[1].id, id);
    assert_eq!(ed.document().inline_attrs(&nodes[1].id), attrs);
    ed.set_selection(Selection::new(3, 7)).unwrap();
    let cut = ed.execute(Command::Cut).unwrap();
    let cut = cut.clipboard().unwrap().clone();
    let end = ed.document().block(0).unwrap().text_range().end;
    ed.set_selection(Selection::caret(end)).unwrap();
    ed.execute(Command::Paste(cut.clone())).unwrap();
    let nodes = ed.document().inline_nodes();
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[1].id, id, "the cut node keeps its id");
    assert_eq!(ed.document().inline_attrs(&id), attrs);
    assert!(ed.document().inline_problems().is_empty());
    ed.execute(Command::Paste(cut)).unwrap();
    let nodes = ed.document().inline_nodes();
    assert_eq!(nodes.len(), 3);
    assert_ne!(nodes[2].id, id);
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().inline_nodes().len(), 2);
}

#[test]
fn a_types_paste_open_decides_what_a_cut_node_becomes() {
    let cases = [
        (PasteOpen::Fit, 2, 5, "p(\"eb\", ig(\"x\"), \"<a>f\")"),
        (PasteOpen::Fit, 5, 8, "p(\"eyc<a>f\")"),
        (PasteOpen::Unwrap, 2, 5, "p(\"ebx<a>f\")"),
        (PasteOpen::Unwrap, 5, 8, "p(\"eyc<a>f\")"),
        (PasteOpen::Close, 2, 5, "p(\"eb\", ig(\"x\"), \"<a>f\")"),
        (PasteOpen::Close, 5, 8, "p(\"e\", ig(\"y\"), \"c<a>f\")"),
    ];
    for (how, from, to, expected) in cases {
        let schema = || {
            schema_with(
                InlineSpec::container("ig")
                    .content("text*")
                    .unwrap()
                    .paste_open(how),
            )
        };
        let ed = editor(
            doc_in(schema(), "A"),
            Selection::Text {
                anchor: from,
                head: to,
                anchor_inner: 0,
                head_inner: 0,
            },
        );
        let payload = ed.copy_selection().unwrap();
        let mut target = editor(doc_in(schema(), "T2"), Selection::caret(2));
        target.execute(Command::Paste(payload)).unwrap();
        assert_eq!(
            show(target.document(), Some(&target.selection())),
            expected,
            "{how:?} {from}..{to}"
        );
    }
}

#[test]
fn a_broken_token_is_left_out_of_a_copy() {
    let mut d = doc("A");
    d.delete(6..7).unwrap();
    assert_eq!(d.inline_problems().len(), 1);
    let ed = editor(testing::without_history(&mut d), Selection::new(1, 8));
    let payload = ed.copy_selection().unwrap();
    assert_eq!(payload.text, "abxycd");
    assert_eq!(payload.fragment.unwrap().tokens().count(), 0);
}

#[test]
fn a_node_is_a_span_in_html() {
    let ig = InlineSpec::container("ig")
        .content("text*")
        .unwrap()
        .attr(AttrSpec::new(
            "n",
            AttrKind::Int {
                min: None,
                max: None,
            },
        ));
    let mut d = testing::fresh_with_schema(schema_with(ig));
    d.insert(1, "abcd").unwrap();
    let attrs = BTreeMap::from([("n".to_owned(), AttrValue::Int(2))]);
    let id = d
        .insert_inline_with(3, "ig", &attrs, &InlineFragment::new().text("xy"))
        .unwrap();
    let schema = d.schema().clone();
    let mut ed = editor(testing::without_history(&mut d), Selection::caret(1));
    let mut html = |from: usize, to: usize| {
        ed.set_selection(Selection::Text {
            anchor: from,
            head: to,
            anchor_inner: 0,
            head_inner: 0,
        })
        .unwrap();
        ed.copy_selection().unwrap().html.unwrap()
    };
    let span = |cut: &str| {
        format!(
            "<span data-inline=\"ig\" data-inline-id=\"{}\"{cut} data-attr-n=\"2\">",
            id.instance()
        )
    };
    assert_eq!(
        html(1, 9),
        format!("<p data-proseframe=\"\">ab{}xy</span>cd</p>", span(""))
    );
    assert_eq!(
        html(2, 5),
        format!(
            "<p data-proseframe=\"\">b{}x</span></p>",
            span(" data-inline-cut=\"end\"")
        )
    );
    assert_eq!(
        html(5, 8),
        format!(
            "<p data-proseframe=\"\">{}y</span>c</p>",
            span(" data-inline-cut=\"start\"")
        )
    );
    let blocks = proseframe::engine::from_html(&html(1, 9), &schema).blocks;
    let tokens: Vec<_> = blocks[0]
        .runs
        .iter()
        .filter_map(|r| r.token.as_ref())
        .collect();
    assert_eq!(tokens.len(), 2);
    assert_eq!(tokens[0].attrs, attrs);
    assert_eq!(tokens[0].id, id.instance());
}

#[test]
fn an_empty_node_comes_back_through_html() {
    let payload = copy("E", 1, 7);
    let html = ClipboardPayload {
        text: payload.text.clone(),
        fragment: None,
        html: payload.html.clone(),
    };
    assert_eq!(paste_into("T2", &html), "p(\"eab\", ig(), \"cd<a>f\")");
    assert_eq!(paste_into("T2", &payload), "p(\"eab\", ig(), \"cd<a>f\")");
}

#[test]
fn a_span_of_a_type_the_schema_lacks_reads_as_its_text() {
    let blocks = proseframe::engine::from_html(
        "<p>ab<span data-inline=\"nonesuch\">xy</span>cd</p>",
        &schema(),
    )
    .blocks;
    assert_eq!(blocks.len(), 1);
    assert!(blocks[0].runs.iter().all(|r| r.token.is_none()));
    assert_eq!(blocks[0].plain_text(), "abxycd");
}

#[test]
fn a_node_carrying_a_mark_is_written_inside_it() {
    let mut d = doc("F");
    d.set_mark(
        1..9,
        &proseframe::model::Mark::flag(proseframe::model::builtin::ITALIC),
        true,
    )
    .unwrap();
    let ed = editor(testing::without_history(&mut d), Selection::new(1, 9));
    let payload = ed.copy_selection().unwrap();
    let html = payload.html.clone().unwrap();
    assert!(
        html.contains("<em>ab</em><em><span data-inline=\"fn\""),
        "{html}"
    );
    assert!(
        html.contains("><em>xy</em></span></em><em>cd</em>"),
        "{html}"
    );
    let only_html = ClipboardPayload {
        text: payload.text.clone(),
        fragment: None,
        html: Some(html),
    };
    assert_eq!(paste_into("T2", &only_html), paste_into("T2", &payload));
}
