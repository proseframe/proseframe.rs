use crate::engine::common::editors::{caret, editor_for, every_block, type_str};
use crate::engine::common::render::Render;
use crate::engine::common::steps::{step, steps};
use crate::support::schema_with_atoms;

use std::collections::BTreeSet;
use std::rc::Rc;

use proseframe::engine::html::{AtomCodecs, AtomElement, InstanceCodec};
use proseframe::engine::{
    ClipboardPayload, Command, Editor, Keystroke, Outcome, Rejection, Selection, SurfaceConfig,
    TextUnit, from_html, from_html_with, to_html,
};
use proseframe::model::atoms::SENTINEL;
use proseframe::model::testing;
use proseframe::model::{
    Block, FragmentAtom, FragmentBlock, FragmentRun, InstanceId, Payload, Schema, builtin,
};

fn schema() -> Schema {
    schema_with_atoms(&["citation", "mention"])
}

fn editor() -> Editor {
    editor_for(schema())
}

fn cite(text: &str) -> Payload {
    Payload::new().with("text", text).with("key", "ford21")
}

fn insert_cite(ed: &mut Editor, text: &str) -> InstanceId {
    let outcome = ed
        .execute(Command::InsertAtom {
            family: "citation".into(),
            meta: cite(text),
        })
        .unwrap();
    match outcome {
        Outcome::Applied(a) => a.instance.expect("the command reports the atom"),
        other => panic!("{other:?}"),
    }
}

fn cited(text: &str, at: usize, citation: &str) -> (Editor, InstanceId) {
    let mut ed = editor();
    type_str(&mut ed, text);
    caret(&mut ed, at);
    let id = insert_cite(&mut ed, citation);
    (ed, id)
}

fn copy_all(ed: &mut Editor) -> ClipboardPayload {
    steps(ed, "select-all copy")[1]
        .clipboard()
        .cloned()
        .unwrap()
}

#[test]
fn an_inline_atom_is_one_character_that_edits_move_and_type_around_whole() {
    for (text, at, keys, want) in [
        (
            "As shown we agree.",
            9,
            "",
            "As shown⟦citation:[1]⟧| we agree.",
        ),
        ("As shown we agree.", 9, "undo", "As shown| we agree."),
        (
            "As shown we agree.",
            9,
            "undo redo",
            "As shown⟦citation:[1]⟧| we agree.",
        ),
        ("ab", 2, "pause backspace", "a|b"),
        ("ab", 2, "pause backspace undo", "a⟦citation:[1]⟧|b"),
        ("ab", 2, "caret:2 delete", "a|b"),
        ("ab", 2, "caret:2 delete-word", "a|b"),
        (
            "ab",
            2,
            "caret:2 type:X caret:4 type:Y",
            "aX⟦citation:[1]⟧Y|b",
        ),
        ("ab", 2, "select-all bold", "⟨**a⟦citation:[1]⟧b**⟩"),
        ("ab", 2, "select-all pause cut undo", "⟨a⟦citation:[1]⟧b⟩"),
        ("abc def", 5, "select-all upper", "⟨ABC ⟦citation:[1]⟧DEF⟩"),
        (
            "see  now",
            5,
            "caret:1 word-right",
            "see| ⟦citation:[1]⟧ now",
        ),
        (
            "see  now",
            5,
            "caret:1 word-right word-right",
            "see ⟦citation:[1]⟧| now",
        ),
        (
            "e\u{301}e\u{301}",
            3,
            "left",
            "e\u{301}⟨⟦citation:[1]⟧⟩e\u{301}",
        ),
        (
            "e\u{301}e\u{301}",
            3,
            "left left",
            "e\u{301}|⟦citation:[1]⟧e\u{301}",
        ),
        (
            "e\u{301}e\u{301}",
            3,
            "left left left",
            "|e\u{301}⟦citation:[1]⟧e\u{301}",
        ),
        (
            "e\u{301}e\u{301}",
            3,
            "caret:3 right",
            "e\u{301}⟨⟦citation:[1]⟧⟩e\u{301}",
        ),
        (
            "e\u{301}e\u{301}",
            3,
            "caret:3 right right right",
            "e\u{301}⟦citation:[1]⟧e\u{301}|",
        ),
    ] {
        let (mut ed, _) = cited(text, at, "[1]");
        steps(&mut ed, keys);
        assert_eq!(ed.render(), want, "{keys} on {text}");
    }

    let (mut ed, id) = cited("As shown we agree.", 9, "(Ford 2021)");
    assert_eq!(ed.selection(), Selection::caret(10));
    assert_eq!(ed.document().atom(&id).unwrap().position(), Some(9));
    step(&mut ed, "pause");
    step(&mut ed, "backspace");
    assert!(ed.document().atom(&id).unwrap().is_dangling());
    step(&mut ed, "undo");
    ed.execute(Command::RemoveAtom(id.clone())).unwrap();
    assert!(ed.document().atom(&id).is_none());
    assert_eq!(ed.render(), "As shown| we agree.");
    step(&mut ed, "undo");
    assert_eq!(ed.document().atom(&id).unwrap().position(), Some(9));

    let (mut ed, _) = cited("see  now", 5, "[1]");
    ed.execute(Command::SelectUnit {
        pos: 5,
        unit: TextUnit::Word,
    })
    .unwrap();
    assert_eq!(ed.selection().range(), proseframe::model::Range::new(5, 6));

    let mut ed = editor();
    type_str(&mut ed, "cite this thing");
    ed.execute(Command::SelectUnit {
        pos: 7,
        unit: TextUnit::Word,
    })
    .unwrap();
    insert_cite(&mut ed, "[1]");
    assert_eq!(ed.render(), "cite ⟦citation:[1]⟧| thing");
    step(&mut ed, "undo");
    assert_eq!(ed.render(), "cite ⟨this⟩ thing");
}

#[test]
fn the_surface_and_the_schema_gate_atoms() {
    let mut ed = Editor::with_document(
        testing::fresh_with_schema(schema()),
        SurfaceConfig::rich_text_for(proseframe::engine::Platform::Mac).atoms(false),
    );
    type_str(&mut ed, "hello");
    for (ed, family, why) in [
        (&mut ed, "citation", Rejection::AtomsDisabled),
        (
            &mut editor(),
            "footnote",
            Rejection::UnknownAtomFamily("footnote".into()),
        ),
    ] {
        let outcome = ed
            .execute(Command::InsertAtom {
                family: family.into(),
                meta: cite("[1]"),
            })
            .unwrap();
        assert_eq!(outcome.rejection(), Some(&why));
    }

    let (mut ed, id) = cited("ab", 2, "[1]");
    ed.config_mut().atoms = false;
    assert!(
        ed.execute(Command::RemoveAtom(id.clone()))
            .unwrap()
            .is_applied()
    );
    assert!(ed.document().atoms().is_empty());
    step(&mut ed, "undo");
    assert_eq!(ed.render(), "a⟦citation:[1]⟧|b");
}

#[test]
fn a_copy_carries_the_atom_and_a_paste_re_creates_it_where_the_family_is_known() {
    let (mut ed, id) = cited("ab", 2, "(Ford 2021)");
    let payload = copy_all(&mut ed);
    let atoms: Vec<&FragmentAtom> = payload.fragment.as_ref().unwrap().atoms().collect();
    assert_eq!(atoms.len(), 1);
    assert_eq!(
        (atoms[0].family.as_str(), atoms[0].meta.str("key")),
        ("citation", Some("ford21"))
    );
    assert_eq!(atoms[0].id.as_deref(), Some(id.instance()));
    assert_eq!(payload.text, "a(Ford 2021)b");
    let end = ed.document().len();
    caret(&mut ed, end);
    ed.execute(Command::Paste(payload.clone())).unwrap();
    let atoms = ed.document().atoms();
    assert_eq!(atoms.len(), 2, "{atoms:?}");
    assert_ne!(atoms[0].id, atoms[1].id, "the paste minted a fresh id");
    assert!(atoms.iter().all(|a| a.meta.str("key") == Some("ford21")));
    assert_eq!(
        ed.render(),
        "a⟦citation:(Ford 2021)⟧ba⟦citation:(Ford 2021)⟧b|"
    );
    step(&mut ed, "undo");
    assert_eq!(ed.document().atoms().len(), 1);

    let (mut cut, _) = cited("ab", 2, "[1]");
    let payload_of_cut = steps(&mut cut, "select-all pause cut")[2]
        .clipboard()
        .cloned()
        .unwrap();
    assert_eq!(payload_of_cut.text, "a[1]b");
    assert!(cut.document().atoms().iter().all(|a| a.is_dangling()));

    let html_only = ClipboardPayload {
        fragment: None,
        ..payload.clone()
    };
    for (payload, plain, atoms_on, want) in [
        (&payload, false, true, "a⟦citation:(Ford 2021)⟧b|"),
        (&html_only, false, true, "a⟦citation:(Ford 2021)⟧b|"),
        (&payload, true, true, "a(Ford 2021)b|"),
        (&payload, false, false, "a(Ford 2021)b|"),
    ] {
        let mut target = if plain {
            Editor::with_document(testing::fresh(), SurfaceConfig::rich_text())
        } else {
            editor()
        };
        target.config_mut().atoms = atoms_on;
        target.execute(Command::Paste(payload.clone())).unwrap();
        assert_eq!(target.render(), want);
        assert!(!target.document().text().contains(&format!("a{SENTINEL}")) || atoms_on);
    }
}

#[test]
fn a_copy_keeps_the_text_a_widened_atom_mark_covers() {
    if !testing::skip_unless_merge() {
        return;
    }
    let mut inside = 0;
    for _ in 0..40 {
        let mut base = testing::fresh_with_schema(schema());
        base.insert(1, "As shown we agree.").unwrap();
        let mut a = base.fork().unwrap();
        let mut b = base.fork().unwrap();
        a.insert_atom(9, "citation", &cite("(Ford 2021)")).unwrap();
        b.insert(9, "xy").unwrap();
        a.merge(&mut b).unwrap();
        let mut ed = Editor::with_document(a, every_block(&schema()));
        let payload = copy_all(&mut ed);
        let expected = if ed.document().atoms()[0].position() == Some(11) {
            inside += 1;
            "As shownxy(Ford 2021) we agree."
        } else {
            "As shown(Ford 2021)xy we agree."
        };
        assert_eq!(payload.text, expected);
        assert!(payload.html.as_ref().unwrap().contains("xy"));
        let fragment = payload.fragment.as_ref().unwrap();
        assert_eq!(fragment.atoms().count(), 1);
        let text: String = fragment.blocks[0]
            .runs
            .iter()
            .filter(|run| run.atom.is_none())
            .map(|run| run.text.as_str())
            .collect();
        assert_eq!(text, "As shownxy we agree.");
    }
    assert!(
        inside > 0,
        "the concurrent insert never landed inside the mark"
    );
}

fn first_atom(blocks: &[FragmentBlock]) -> Option<&FragmentAtom> {
    blocks
        .iter()
        .flat_map(|b| b.runs.iter())
        .find_map(|r| r.atom.as_ref())
}

#[test]
fn an_atom_round_trips_through_html_with_the_metadata_it_had_and_no_more() {
    let (mut ed, _) = cited("ab", 2, "(Ford 2021)");
    let payload = copy_all(&mut ed);
    let html = payload.html.clone().unwrap();
    for part in [
        r#"<span data-atom="citation""#,
        r#"data-attr-key="ford21""#,
        "(Ford 2021)</span>",
    ] {
        assert!(html.contains(part), "{html}");
    }
    let blocks = from_html(&html, ed.document().schema()).blocks;
    let atom = first_atom(&blocks).unwrap();
    assert_eq!(
        (atom.family.as_str(), atom.meta.str("key"), atom.meta.text()),
        ("citation", Some("ford21"), Some("(Ford 2021)"))
    );
    let mut target = editor();
    target
        .execute(Command::Paste(ClipboardPayload {
            text: payload.text.clone(),
            html: Some(html),
            fragment: None,
        }))
        .unwrap();
    assert_eq!(target.render(), "a⟦citation:(Ford 2021)⟧b|");

    let atom = FragmentAtom::new(
        "citation",
        Payload::new()
            .with("key", "ford21")
            .with("year", "2021")
            .with("draft", "true")
            .with("pages", 12i64)
            .with("open", false),
    );
    let html = to_html(
        &[FragmentBlock {
            block: Block::new(builtin::PARAGRAPH),
            runs: vec![FragmentRun::atom(atom.clone(), BTreeSet::new())],
        }],
        &schema(),
    );
    assert!(html.contains(">citation</span>"), "{html}");
    let back = from_html(&html, &schema()).blocks;
    let read = first_atom(&back).unwrap();
    assert_eq!(read.meta, atom.meta, "the metadata came home unchanged");
    assert_eq!(read.meta.text(), None, "no text was invented");
    assert_eq!(read.meta.str("year"), Some("2021"), "a string stays one");
}

type HtmlRead<'a> = (
    &'a str,
    &'a Schema,
    &'a AtomCodecs,
    &'a str,
    Option<(&'a str, &'a str)>,
);

#[test]
fn html_for_an_atom_is_read_whole_and_as_text_where_nothing_claims_it() {
    let mut mention = AtomCodecs::none();
    mention.set("mention", Rc::new(MentionCodec));
    let mut picky = AtomCodecs::none();
    picky.set("citation", Rc::new(PickyCiteCodec));
    let none = AtomCodecs::none();
    let cases: [HtmlRead; 7] = [
        (
            r#"<p><span data-atom="citation" data-attr-key="k">a<hr>b</span>tail</p>"#,
            &schema(),
            &none,
            "abtail",
            Some(("citation", "ab")),
        ),
        (
            r#"<p><span data-atom="citation" data-attr-key="k">a <span>b</span> c</span>tail</p>"#,
            &schema(),
            &none,
            "a b ctail",
            Some(("citation", "a b c")),
        ),
        (
            r#"<p><span data-atom="citation" data-attr-year="2021">Ford 2021</span></p>"#,
            &schema(),
            &none,
            "Ford 2021",
            Some(("citation", "Ford 2021")),
        ),
        (
            r#"<p>hi <input data-mention="kim"> and the rest.</p>"#,
            &schema(),
            &mention,
            "hi @kim and the rest.",
            Some(("mention", "@kim")),
        ),
        (
            r#"<p>hi <span data-atom="mention" data-attr-text="@kim">@kim</span>!</p>"#,
            &Schema::builtin(),
            &none,
            "hi @kim!",
            None,
        ),
        (
            "<p>see <cite>&amp;amp;</cite> here</p>",
            &schema(),
            &picky,
            "see &amp; here",
            None,
        ),
        (
            "<p>see <cite>4</cite> here</p>",
            &schema(),
            &picky,
            "see 4 here",
            Some(("citation", "4")),
        ),
    ];
    for (html, schema, codecs, text, atom) in cases {
        let blocks = from_html_with(html, schema, codecs).blocks;
        assert_eq!(blocks.len(), 1, "{html}: {blocks:?}");
        assert_eq!(blocks[0].plain_text(), text, "{html}");
        let read = first_atom(&blocks);
        assert_eq!(
            read.map(|a| (a.family.as_str(), a.meta.text().unwrap_or_default())),
            atom,
            "{html}"
        );
    }
    let blocks = from_html(cases[0].0, &schema()).blocks;
    assert_eq!(first_atom(&blocks).unwrap().meta.str("key"), Some("k"));
    let blocks = from_html(cases[2].0, &schema()).blocks;
    assert_eq!(first_atom(&blocks).unwrap().meta.int("year"), Some(2021));
}

struct CiteCodec;

impl InstanceCodec for CiteCodec {
    fn to_html(&self, atom: &FragmentAtom) -> Option<AtomElement> {
        Some(
            AtomElement::new("cite")
                .attr("data-key", atom.meta.str("key").unwrap_or(""))
                .text(atom.fallback_text()),
        )
    }

    fn claims(&self, tag: &str, _attrs: &[(String, String)]) -> bool {
        tag == "cite"
    }

    fn parse_html(
        &self,
        _tag: &str,
        attrs: &[(String, String)],
        text: &str,
    ) -> Option<FragmentAtom> {
        let key = attrs
            .iter()
            .find(|(k, _)| k == "data-key")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        Some(FragmentAtom::new(
            "citation",
            Payload::new().with("text", text).with("key", key),
        ))
    }

    fn plain_text(&self, atom: &FragmentAtom) -> Option<String> {
        Some(format!("[{}]", atom.meta.str("key").unwrap_or("?")))
    }
}

#[test]
fn a_codecs_element_escapes_the_metadata_it_carries() {
    let atom = proseframe::model::FragmentAtom::new(
        "citation",
        Payload::new()
            .with("key", r#"a"><script>alert(1)</script>"#)
            .with("text", "<b>x</b> & y"),
    );
    let element = CiteCodec.to_html(&atom).unwrap();
    assert_eq!(
        element.to_html(),
        "<cite data-key=\"a&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;\">\
         &lt;b&gt;x&lt;/b&gt; &amp; y</cite>"
    );
    let mut codecs = AtomCodecs::none();
    codecs.set("citation", Rc::new(CiteCodec));
    let html = proseframe::engine::to_html_with(
        &[proseframe::model::FragmentBlock {
            block: Block::new(builtin::PARAGRAPH),
            runs: vec![proseframe::model::FragmentRun::atom(atom, BTreeSet::new())],
        }],
        &schema(),
        &codecs,
    );
    assert!(!html.contains("<script>"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");

    assert_eq!(
        AtomElement::void("input")
            .attr("data-mention", r#"" onload="x"#)
            .attr("not a name", "v")
            .to_html(),
        "<input data-mention=\"&quot; onload=&quot;x\">"
    );
}

#[test]
fn a_codec_replaces_the_html_and_the_plain_text_for_its_family() {
    let mut ed = editor();
    ed.register_atom_codec("citation", Rc::new(CiteCodec));
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    insert_cite(&mut ed, "(Ford 2021)");
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .unwrap();
    let html = payload.html.clone().unwrap();
    assert!(
        html.contains(r#"<cite data-key="ford21">(Ford 2021)</cite>"#),
        "{html}"
    );
    assert_eq!(payload.text, "a[ford21]b", "the codec's plain text");

    let mut codecs = AtomCodecs::none();
    codecs.set("citation", Rc::new(CiteCodec));
    let blocks = proseframe::engine::from_html_with(
        "<p>Ref <cite data-key='katz19'>Katz 2019</cite> here.</p>",
        ed.document().schema(),
        &codecs,
    )
    .blocks;
    let atom = blocks[0].runs.iter().find_map(|r| r.atom.as_ref()).unwrap();
    assert_eq!(atom.meta.str("key"), Some("katz19"));
    assert_eq!(atom.meta.text(), Some("Katz 2019"));
    assert_eq!(blocks[0].plain_text(), "Ref Katz 2019 here.");
    let fragment = proseframe::model::Fragment {
        source: ed.document().id(),
        blocks: blocks.clone(),
        annotations: Vec::new(),
        containers: Vec::new(),
        closed: false,
    };
    assert_eq!(
        fragment.plain_text(ed.document().schema()),
        "Ref Katz 2019 here."
    );
    assert_eq!(
        fragment.plain_text_with(ed.document().schema(), &codecs),
        "Ref [katz19] here.",
        "the codec's plain text"
    );
    assert_eq!(
        payload
            .fragment
            .unwrap()
            .plain_text_with(ed.document().schema(), &codecs),
        payload.text
    );
}

struct MentionCodec;

impl InstanceCodec for MentionCodec {
    fn to_html(&self, atom: &FragmentAtom) -> Option<AtomElement> {
        Some(AtomElement::void("input").attr("data-mention", atom.meta.str("who").unwrap_or("")))
    }

    fn claims(&self, tag: &str, attrs: &[(String, String)]) -> bool {
        tag == "input" && attrs.iter().any(|(k, _)| k == "data-mention")
    }

    fn parse_html(
        &self,
        _tag: &str,
        attrs: &[(String, String)],
        _text: &str,
    ) -> Option<FragmentAtom> {
        let who = attrs
            .iter()
            .find(|(k, _)| k == "data-mention")
            .map(|(_, v)| v.clone())?;
        Some(FragmentAtom::new(
            "mention",
            Payload::new()
                .with("text", format!("@{who}"))
                .with("who", who),
        ))
    }
}

struct PickyCiteCodec;

impl InstanceCodec for PickyCiteCodec {
    fn to_html(&self, atom: &FragmentAtom) -> Option<AtomElement> {
        Some(AtomElement::new("cite").text(atom.fallback_text()))
    }

    fn claims(&self, tag: &str, _attrs: &[(String, String)]) -> bool {
        tag == "cite"
    }

    fn parse_html(
        &self,
        _tag: &str,
        _attrs: &[(String, String)],
        text: &str,
    ) -> Option<FragmentAtom> {
        if !text.is_empty() && !text.chars().any(|ch| ch.is_ascii_digit()) {
            return None;
        }
        Some(FragmentAtom::new(
            "citation",
            Payload::new().with("text", text),
        ))
    }
}

fn rule() -> Block {
    Block::new(builtin::HORIZONTAL_RULE)
}

fn rule_between_paragraphs() -> Editor {
    let mut ed = editor();
    type_str(&mut ed, "before");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(rule())).unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "after");
    assert_eq!(ed.render(), "before\n[horizontal-rule] \nafter|");
    ed
}

fn leading_rule(more: Option<Block>, text: &str) -> Editor {
    let mut ed = editor();
    ed.execute(Command::SetBlockType(rule())).unwrap();
    if let Some(block) = more {
        ed.execute(Command::SplitBlock).unwrap();
        ed.execute(Command::SetBlockType(block)).unwrap();
    }
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, text);
    ed
}

fn well_formed(ed: &Editor) {
    let doc = ed.document();
    assert_eq!(doc.validate(), vec![]);
    doc.verify_cache()
        .expect("span cache agrees with the store");
    let mut pos = 0;
    for (i, block) in doc.blocks().enumerate() {
        assert_eq!((block.index, block.range.start), (i, pos));
        pos = block.range.end;
    }
    assert_eq!(pos, doc.len());
}

fn types(ed: &Editor) -> Vec<String> {
    ed.document()
        .blocks()
        .map(|b| b.block.type_name.clone())
        .collect()
}

#[test]
fn the_dash_rule_needs_its_hyphen_and_stays_inside_its_container() {
    for (typed, want) in [
        ("\u{2014} Hello", "\u{2014} Hello|"),
        ("\u{2014}-", "[horizontal-rule] \n|"),
        ("___", "___|"),
        ("*** ", "[horizontal-rule] \n|"),
        ("___ ", "[horizontal-rule] \n|"),
    ] {
        let mut ed = editor();
        for c in typed.chars() {
            match c {
                ' ' => drop(ed.handle_key(&Keystroke::key("space")).unwrap()),
                c => type_str(&mut ed, &c.to_string()),
            }
        }
        assert_eq!(ed.render(), want, "{typed:?}");
    }

    let mut ed = editor();
    for c in "> --- ".chars() {
        let key = if c == ' ' {
            "space".to_owned()
        } else {
            c.to_string()
        };
        ed.handle_key(&Keystroke::key(&key)).unwrap();
    }
    let blocks: Vec<Block> = ed.document().blocks().map(|b| b.block).collect();
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert_eq!(blocks[0], rule().within(builtin::BLOCKQUOTE));
    assert_eq!(blocks[1].parents, vec![builtin::BLOCKQUOTE.to_owned()]);
}

#[test]
fn edits_around_and_over_a_block_atom_never_rest_inside_it() {
    for (keys, want) in [
        ("node:7", "before⟨\n[horizontal-rule] ⟩\nafter"),
        ("caret:8", "before|\n[horizontal-rule] \nafter"),
        ("caret:1 caret:8", "before\n[horizontal-rule] \n|after"),
        ("node:7 type:x", "before\nx|\nafter"),
        ("node:7 type:X undo", "before⟨\n[horizontal-rule] ⟩\nafter"),
        ("node:7 type:X undo redo", "before\nX|\nafter"),
        ("node:7 backspace", "before\n|after"),
        ("node:7 delete", "before\n|after"),
        ("node:7 paste:X", "before\nX|\nafter"),
        ("node:7 compose:X", "before\nX|\nafter"),
        ("caret:4 extend:8", "bef⟨ore⟩\n[horizontal-rule] \nafter"),
        (
            "caret:4 extend:8 type:X",
            "befX|\n[horizontal-rule] \nafter",
        ),
        ("caret:7 extend:11 type:X", "beforeX|ter"),
    ] {
        let mut ed = rule_between_paragraphs();
        steps(&mut ed, keys);
        assert_eq!(ed.render(), want, "{keys}");
        well_formed(&ed);
    }

    let mut ed = rule_between_paragraphs();
    step(&mut ed, "node:7");
    let outcome = ed.execute(Command::SelectParentBlock).unwrap();
    assert!(!outcome.selection_changed());
    assert_eq!(ed.selection(), Selection::node(7));
    let mut ed = rule_between_paragraphs();
    ed.set_selection(Selection::new(8, 8)).unwrap();
    assert_ne!(ed.selection().head(), 8);

    let mut ed = editor();
    type_str(&mut ed, "before");
    step(&mut ed, "enter");
    ed.execute(Command::SetBlockType(rule())).unwrap();
    assert_eq!(ed.render(), "before⟨\n[horizontal-rule] ⟩");
    step(&mut ed, "enter");
    assert_eq!(ed.render(), "before\n[horizontal-rule] \n|");
    assert_eq!(ed.document().block(1).unwrap().block, rule());
    for (keys, want) in [
        ("pause backspace", "before⟨\n[horizontal-rule] ⟩"),
        ("backspace", "before|"),
        ("undo", "before\n[horizontal-rule] \n|"),
        ("caret:7 delete", "before|\n"),
    ] {
        steps(&mut ed, keys);
        assert_eq!(ed.render(), want, "{keys}");
    }

    let mut ed = leading_rule(None, "after");
    steps(&mut ed, "node:0 type:X");
    assert_eq!(ed.render(), "X|\nafter");
    well_formed(&ed);
}

#[test]
fn a_block_atom_selected_is_replaced_by_a_rule_and_marks_nothing_with_a_link() {
    let mut ed = editor();
    type_str(&mut ed, "before");
    let image = Block::new(builtin::IMAGE).with_attr("src", "x.png");
    for block in [rule(), image, Block::new(builtin::PARAGRAPH)] {
        ed.execute(Command::SplitBlock).unwrap();
        ed.execute(Command::SetBlockType(block)).unwrap();
    }
    type_str(&mut ed, "after");
    steps(&mut ed, "node:7 rule");
    assert_eq!(
        types(&ed),
        ["paragraph", "horizontal-rule", "image", "paragraph"]
    );
    well_formed(&ed);
    let mut ed = leading_rule(Some(rule()), "after");
    steps(&mut ed, "node:0 rule");
    assert_eq!(
        types(&ed),
        ["horizontal-rule", "horizontal-rule", "paragraph"]
    );
    well_formed(&ed);

    let href = || "https://x.test".to_owned();
    for (leading, cmd) in [
        (true, Command::SetLink { href: href() }),
        (true, Command::ToggleLink { href: href() }),
        (false, Command::SetLink { href: href() }),
        (false, Command::ToggleLink { href: href() }),
    ] {
        let mut ed = if leading {
            leading_rule(None, "text")
        } else {
            rule_between_paragraphs()
        };
        step(&mut ed, if leading { "node:0" } else { "node:7" });
        let spans = ed.document().spans();
        assert!(ed.can(&cmd), "{cmd:?}");
        assert!(ed.execute(cmd.clone()).unwrap().is_applied(), "{cmd:?}");
        assert_eq!(ed.document().spans(), spans, "{cmd:?}");
    }
}

#[test]
fn replacing_or_cutting_a_select_all_that_opens_with_a_block_atom_lands_in_a_paragraph() {
    for (keys, want) in [
        ("type:x", "x|"),
        ("break", "\u{23CE}|"),
        ("paste:pasted", "pasted|"),
        ("compose:X", "X|"),
    ] {
        let mut ed = editor();
        steps(&mut ed, "rule type:tail select-all pause");
        let before = ed.document().spans();
        steps(&mut ed, keys);
        assert_eq!(ed.render(), want, "{keys}");
        well_formed(&ed);
        step(&mut ed, "undo");
        assert_eq!(ed.document().spans(), before, "{keys} undone");
    }
    let mut ed = editor();
    ed.execute(Command::SetBlockType(rule().within(builtin::BLOCKQUOTE)))
        .unwrap();
    steps(&mut ed, "enter type:tail select-all type:x");
    assert_eq!(ed.render(), "> x|");
    well_formed(&ed);

    for atom in [rule(), Block::new(builtin::IMAGE).with_attr("src", "x.png")] {
        let mut ed = editor();
        ed.execute(Command::SetBlockType(atom.clone())).unwrap();
        assert_eq!(ed.document().len(), 1);
        let out = steps(&mut ed, "select-all cut").pop().unwrap();
        let copied = out.clipboard().and_then(|c| c.fragment.clone()).unwrap();
        assert_eq!(copied.blocks[0].block.type_name, atom.type_name);
        assert_eq!(ed.render(), "|", "{atom:?}");
        well_formed(&ed);
    }
}

#[test]
fn block_atoms_round_trip_through_html() {
    let schema = Schema::builtin();
    let text = |t: &str| FragmentBlock {
        block: Block::new(builtin::PARAGRAPH),
        runs: vec![FragmentRun::new(t, BTreeSet::new())],
    };
    let bare = |block: Block| FragmentBlock {
        block,
        runs: Vec::new(),
    };
    let image = Block::new(builtin::IMAGE).with_attr("src", "cat.png");
    for (blocks, html) in [
        (
            vec![
                text("above"),
                bare(rule()),
                bare(
                    image
                        .clone()
                        .with_attr("alt", "a cat")
                        .with_attr("width", 300_i64),
                ),
                text("below"),
            ],
            r#"<p>above</p><hr><img src="cat.png" alt="a cat" width="300"><p>below</p>"#,
        ),
        (vec![bare(image)], r#"<img src="cat.png">"#),
    ] {
        assert_eq!(to_html(&blocks, &schema), html);
        assert_eq!(from_html(html, &schema).blocks, blocks);
    }
}
