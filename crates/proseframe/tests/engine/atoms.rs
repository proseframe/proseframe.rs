use crate::engine::common;
use crate::engine::common::editors::{caret, editor_for, every_block, type_str};
use crate::support::schema_with_atoms;

use common::render::Render;

use std::collections::BTreeSet;
use std::rc::Rc;

use proseframe::engine::clipboard::ClipboardPayload;
use proseframe::engine::html::{AtomCodecs, AtomElement, InstanceCodec};
use proseframe::engine::{
    Case, Command, Direction, Editor, Granularity, Keystroke, MoveUnit, Rejection, Selection,
    SurfaceConfig, TextUnit,
};
use proseframe::model::atoms::SENTINEL;
use proseframe::model::testing;
use proseframe::model::{Block, FragmentAtom, Mark, Payload, Schema, builtin};

fn schema() -> Schema {
    schema_with_atoms(&["citation", "mention"])
}

fn config() -> SurfaceConfig {
    every_block(&schema())
}

fn editor() -> Editor {
    editor_for(schema())
}

fn cite(text: &str) -> Payload {
    Payload::new().with("text", text).with("key", "ford21")
}

fn insert_cite(ed: &mut Editor, text: &str) -> proseframe::model::InstanceId {
    let outcome = ed
        .execute(Command::InsertAtom {
            family: "citation".into(),
            meta: cite(text),
        })
        .unwrap();
    match outcome {
        proseframe::engine::Outcome::Applied(a) => {
            a.instance.expect("the command reports the atom")
        }
        proseframe::engine::Outcome::Rejected(r) => panic!("rejected: {r}"),
        proseframe::engine::Outcome::Forward(c) => panic!("passed on: {c:?}"),
    }
}

fn pause(ed: &mut Editor) {
    let now = ed.time_ms();
    ed.set_time_ms(now + 1_000);
}

#[test]
fn insert_atom_is_one_undo_entry_and_renders_as_its_family_and_text() {
    let mut ed = editor();
    type_str(&mut ed, "As shown we agree.");
    caret(&mut ed, 9);
    let id = insert_cite(&mut ed, "(Ford 2021)");

    assert_eq!(ed.render(), "As shown⟦citation:(Ford 2021)⟧| we agree.");
    assert_eq!(ed.selection(), Selection::caret(10));
    assert_eq!(ed.document().atom(&id).unwrap().position(), Some(9));

    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "As shown| we agree.");
    assert!(ed.document().atom(&id).is_none());
    ed.execute(Command::Redo).unwrap();
    assert_eq!(ed.render(), "As shown⟦citation:(Ford 2021)⟧| we agree.");

    ed.execute(Command::RemoveAtom(id.clone())).unwrap();
    assert_eq!(ed.render(), "As shown| we agree.");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().atom(&id).unwrap().position(), Some(9));
}

#[test]
fn insert_atom_replaces_the_selection_as_one_entry() {
    let mut ed = editor();
    type_str(&mut ed, "cite this thing");
    ed.execute(Command::SelectUnit {
        pos: 7,
        unit: TextUnit::Word,
    })
    .unwrap();
    assert_eq!(ed.render(), "cite ⟨this⟩ thing");
    insert_cite(&mut ed, "[1]");
    assert_eq!(ed.render(), "cite ⟦citation:[1]⟧| thing");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "cite ⟨this⟩ thing");
}

#[test]
fn the_surface_and_the_schema_gate_atoms() {
    let mut ed = Editor::with_document(
        testing::fresh_with_schema(schema()),
        SurfaceConfig::rich_text_for(proseframe::engine::Platform::Mac).atoms(false),
    );
    type_str(&mut ed, "hello");
    let outcome = ed
        .execute(Command::InsertAtom {
            family: "citation".into(),
            meta: cite("[1]"),
        })
        .unwrap();
    assert_eq!(outcome.rejection(), Some(&Rejection::AtomsDisabled));

    let mut ed = editor();
    let outcome = ed
        .execute(Command::InsertAtom {
            family: "footnote".into(),
            meta: Payload::new(),
        })
        .unwrap();
    assert_eq!(
        outcome.rejection(),
        Some(&Rejection::UnknownAtomFamily("footnote".into()))
    );

    let mut ed = editor();
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    let id = insert_cite(&mut ed, "[1]");
    ed.config_mut().atoms = false;
    let outcome = ed.execute(Command::RemoveAtom(id.clone())).unwrap();
    assert!(outcome.is_applied(), "{outcome:?}");
    assert!(ed.document().atoms().is_empty());
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().atom(&id).unwrap().position(), Some(2));
    assert_eq!(ed.render(), "a⟦citation:[1]⟧|b");
}

#[test]
fn movement_steps_over_an_atom_between_combining_sequences() {
    let mut ed = editor();
    type_str(&mut ed, "e\u{301}e\u{301}");
    caret(&mut ed, 3);
    insert_cite(&mut ed, "[1]");
    assert_eq!(ed.document().block_text(0).unwrap().chars().count(), 5);

    let back = |ed: &mut Editor| {
        ed.execute(Command::MoveBy {
            unit: MoveUnit::Grapheme,
            direction: Direction::Backward,
            extend: false,
        })
        .unwrap();
        ed.selection()
    };
    let forward = |ed: &mut Editor| {
        ed.execute(Command::MoveBy {
            unit: MoveUnit::Grapheme,
            direction: Direction::Forward,
            extend: false,
        })
        .unwrap();
        ed.selection()
    };
    assert_eq!(back(&mut ed), Selection::node(3), "the atom is selected");
    assert_eq!(back(&mut ed), Selection::caret(3));
    assert_eq!(
        back(&mut ed),
        Selection::caret(1),
        "the combining sequence is one grapheme"
    );
    assert_eq!(forward(&mut ed), Selection::caret(3));
    assert_eq!(
        forward(&mut ed),
        Selection::node(3),
        "one step covers the whole atom"
    );
    assert_eq!(forward(&mut ed), Selection::caret(4));
    assert_eq!(forward(&mut ed), Selection::caret(6));
}

#[test]
fn word_movement_and_selection_treat_an_atom_as_a_word() {
    let mut ed = editor();
    type_str(&mut ed, "see  now");
    caret(&mut ed, 5);
    insert_cite(&mut ed, "[1]");
    assert_eq!(ed.render(), "see ⟦citation:[1]⟧| now");

    ed.execute(Command::SelectUnit {
        pos: 5,
        unit: TextUnit::Word,
    })
    .unwrap();
    assert_eq!(
        ed.selection().range(),
        proseframe::model::Range::new(5, 6),
        "the atom is a word of its own"
    );
    caret(&mut ed, 1);
    ed.execute(Command::MoveBy {
        unit: MoveUnit::Word,
        direction: Direction::Forward,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.selection().head(), 4, "end of `see`");
    ed.execute(Command::MoveBy {
        unit: MoveUnit::Word,
        direction: Direction::Forward,
        extend: false,
    })
    .unwrap();
    assert_eq!(ed.selection().head(), 6, "end of the atom");
}

#[test]
fn backspace_and_delete_take_the_whole_atom() {
    let mut ed = editor();
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    let id = insert_cite(&mut ed, "[1]");
    assert_eq!(ed.render(), "a⟦citation:[1]⟧|b");

    pause(&mut ed);
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.render(), "a|b");
    assert!(
        ed.document().atom(&id).unwrap().is_dangling(),
        "the metadata is kept until the atom is removed"
    );
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "a⟦citation:[1]⟧|b");

    caret(&mut ed, 2);
    ed.execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.render(), "a|b");
    ed.execute(Command::Undo).unwrap();
    caret(&mut ed, 2);
    ed.execute(Command::DeleteForward(Granularity::Word))
        .unwrap();
    assert_eq!(ed.render(), "a|b");
}

#[test]
fn typing_at_either_edge_lands_outside_the_atom() {
    let mut ed = editor();
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    let id = insert_cite(&mut ed, "[1]");
    caret(&mut ed, 2);
    type_str(&mut ed, "X");
    caret(&mut ed, 4);
    type_str(&mut ed, "Y");
    assert_eq!(ed.render(), "aX⟦citation:[1]⟧Y|b");
    assert_eq!(ed.document().atom(&id).unwrap().position(), Some(3));
    assert!(ed.document().atoms_at(2).is_empty());
    assert!(ed.document().atoms_at(4).is_empty());
}

#[test]
fn transform_case_leaves_the_sentinel_and_recases_around_it() {
    let mut ed = editor();
    type_str(&mut ed, "abc def");
    caret(&mut ed, 5);
    let id = insert_cite(&mut ed, "[1]");
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::TransformCase(Case::Upper)).unwrap();
    assert_eq!(ed.document().block_text(0).unwrap(), "ABC \u{fffc}DEF");
    assert_eq!(
        ed.document().atom(&id).unwrap().position(),
        Some(5),
        "the atom keeps its identity and its place"
    );
    assert!(ed.render().contains("⟦citation:[1]⟧"));
}

#[test]
fn copy_and_paste_re_create_an_atom_with_a_fresh_id() {
    let mut ed = editor();
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    let id = insert_cite(&mut ed, "(Ford 2021)");
    ed.execute(Command::SelectAll).unwrap();
    let payload = ed
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .unwrap();

    let fragment = payload.fragment.as_ref().unwrap();
    let atoms: Vec<&FragmentAtom> = fragment.atoms().collect();
    assert_eq!(atoms.len(), 1);
    assert_eq!(atoms[0].family, "citation");
    assert_eq!(atoms[0].meta.str("key"), Some("ford21"));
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

    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.document().atoms().len(), 1);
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

        let mut ed = Editor::with_document(a, config());
        ed.execute(Command::SelectAll).unwrap();
        let payload = ed
            .execute(Command::Copy)
            .unwrap()
            .clipboard()
            .cloned()
            .unwrap();
        let expected = if ed.document().atoms()[0].position() == Some(11) {
            inside += 1;
            "As shownxy(Ford 2021) we agree."
        } else {
            "As shown(Ford 2021)xy we agree."
        };
        assert_eq!(payload.text, expected);
        assert!(
            payload.html.as_ref().unwrap().contains("xy"),
            "{:?}",
            payload.html
        );
        let fragment = payload.fragment.as_ref().unwrap();
        assert_eq!(fragment.atoms().count(), 1);
        let text: String = fragment.blocks[0]
            .runs
            .iter()
            .filter(|run| run.atom.is_none())
            .map(|run| run.text.as_str())
            .collect();
        assert_eq!(text, "As shownxy we agree.", "{text:?}");
    }
    assert!(
        inside > 0,
        "the concurrent insert never landed inside the mark"
    );
}

#[test]
fn an_atom_crosses_into_another_document_that_knows_the_family() {
    let mut source = editor();
    type_str(&mut source, "x");
    caret(&mut source, 2);
    insert_cite(&mut source, "(Ford 2021)");
    source.execute(Command::SelectAll).unwrap();
    let payload = source
        .execute(Command::Copy)
        .unwrap()
        .clipboard()
        .cloned()
        .unwrap();

    let mut target = editor();
    target.execute(Command::Paste(payload.clone())).unwrap();
    assert_eq!(target.document().atoms().len(), 1);
    assert_eq!(target.render(), "x⟦citation:(Ford 2021)⟧|");

    let mut plain = Editor::with_document(testing::fresh(), SurfaceConfig::rich_text());
    plain.execute(Command::Paste(payload.clone())).unwrap();
    assert_eq!(plain.document().block_text(0).unwrap(), "x(Ford 2021)");
    assert!(!plain.document().text().contains(&format!("x{SENTINEL}")));

    let mut off = editor();
    off.config_mut().atoms = false;
    off.execute(Command::Paste(payload)).unwrap();
    assert_eq!(off.document().block_text(0).unwrap(), "x(Ford 2021)");
    assert!(off.document().atoms().is_empty());
}

#[test]
fn cut_takes_the_atom_and_undo_brings_it_back() {
    let mut ed = editor();
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    insert_cite(&mut ed, "[1]");
    ed.execute(Command::SelectAll).unwrap();
    pause(&mut ed);
    let payload = ed
        .execute(Command::Cut)
        .unwrap()
        .clipboard()
        .cloned()
        .unwrap();
    assert_eq!(payload.text, "a[1]b");
    assert!(ed.document().atoms().iter().all(|a| a.is_dangling()));
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "⟨a⟦citation:[1]⟧b⟩");
}

#[test]
fn a_void_element_inside_an_atom_does_not_escape_it() {
    let schema = schema();
    let blocks = proseframe::engine::from_html(
        r#"<p><span data-atom="citation" data-attr-key="k">a<hr>b</span>tail</p>"#,
        &schema,
    )
    .blocks;
    assert_eq!(blocks.len(), 1, "one block, no rule: {blocks:?}");
    let runs = &blocks[0].runs;
    assert_eq!(runs.len(), 2, "{runs:?}");
    let atom = runs[0].atom.as_ref().expect("the atom");
    assert_eq!(atom.family, "citation");
    assert_eq!(atom.meta.str("key"), Some("k"));
    assert_eq!(atom.meta.text(), Some("ab"));
    assert_eq!(runs[1].text, "tail");
}

#[test]
fn a_nested_element_of_the_same_tag_does_not_close_the_atom() {
    let schema = schema();
    let blocks = proseframe::engine::from_html(
        r#"<p><span data-atom="citation" data-attr-key="k">a <span>b</span> c</span>tail</p>"#,
        &schema,
    )
    .blocks;
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    let runs = &blocks[0].runs;
    assert_eq!(runs.len(), 2, "{runs:?}");
    let atom = runs[0].atom.as_ref().expect("the atom");
    assert_eq!(atom.family, "citation");
    assert_eq!(atom.meta.str("key"), Some("k"));
    assert_eq!(atom.meta.text(), Some("a b c"));
    assert_eq!(runs[1].text, "tail");
}

#[test]
fn an_atom_round_trips_through_html() {
    let mut ed = editor();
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
    assert!(html.contains(r#"<span data-atom="citation""#), "{html}");
    assert!(html.contains(r#"data-attr-key="ford21""#), "{html}");
    assert!(html.contains("(Ford 2021)</span>"), "{html}");

    let blocks = proseframe::engine::from_html(&html, ed.document().schema()).blocks;
    let atoms: Vec<&FragmentAtom> = blocks
        .iter()
        .flat_map(|b| b.runs.iter())
        .filter_map(|r| r.atom.as_ref())
        .collect();
    assert_eq!(atoms.len(), 1, "{blocks:?}");
    assert_eq!(atoms[0].family, "citation");
    assert_eq!(atoms[0].meta.str("key"), Some("ford21"));
    assert_eq!(atoms[0].meta.text(), Some("(Ford 2021)"));

    let mut target = editor();
    target
        .execute(Command::Paste(proseframe::engine::ClipboardPayload {
            text: payload.text.clone(),
            html: Some(html),
            fragment: None,
        }))
        .unwrap();
    assert_eq!(target.document().atoms().len(), 1);
    assert_eq!(target.render(), "a⟦citation:(Ford 2021)⟧b|");
}

#[test]
fn html_returns_the_metadata_the_atom_had_and_no_more() {
    let schema = schema();
    let atom = proseframe::model::FragmentAtom::new(
        "citation",
        Payload::new()
            .with("key", "ford21")
            .with("year", "2021")
            .with("draft", "true")
            .with("pages", 12i64)
            .with("open", false),
    );
    let html = proseframe::engine::to_html(
        &[proseframe::model::FragmentBlock {
            block: Block::new(builtin::PARAGRAPH),
            runs: vec![proseframe::model::FragmentRun::atom(
                atom.clone(),
                BTreeSet::new(),
            )],
        }],
        &schema,
    );
    assert!(html.contains(">citation</span>"), "{html}");

    let back = proseframe::engine::from_html(&html, &schema).blocks;
    let read = back[0].runs.iter().find_map(|r| r.atom.as_ref()).unwrap();
    assert_eq!(read.meta, atom.meta, "the metadata came home unchanged");
    assert_eq!(read.meta.text(), None, "no text was invented");
    assert_eq!(read.meta.str("year"), Some("2021"), "a string stays one");
    assert_eq!(read.meta.str("draft"), Some("true"));
    assert_eq!(read.meta.int("pages"), Some(12));
    assert_eq!(read.meta.bool("open"), Some(false));

    let foreign = proseframe::engine::from_html(
        r#"<p><span data-atom="citation" data-attr-year="2021">Ford 2021</span></p>"#,
        &schema,
    )
    .blocks;
    let read = foreign[0]
        .runs
        .iter()
        .find_map(|r| r.atom.as_ref())
        .unwrap();
    assert_eq!(read.meta.int("year"), Some(2021));
    assert_eq!(read.meta.text(), Some("Ford 2021"));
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

#[test]
fn a_codec_may_claim_a_void_element() {
    let mut codecs = AtomCodecs::none();
    codecs.set("mention", Rc::new(MentionCodec));
    let blocks = proseframe::engine::from_html_with(
        r#"<p>hi <input data-mention="kim"> and the rest.</p>"#,
        &schema(),
        &codecs,
    )
    .blocks;
    assert_eq!(blocks.len(), 1);
    let runs = &blocks[0].runs;
    let atom = runs.iter().find_map(|r| r.atom.as_ref()).expect("the atom");
    assert_eq!(atom.family, "mention");
    assert_eq!(atom.meta.str("who"), Some("kim"));
    assert_eq!(blocks[0].plain_text(), "hi @kim and the rest.");
}

#[test]
fn an_atom_of_an_unknown_family_arrives_as_its_text() {
    let blocks = proseframe::engine::from_html(
        r#"<p>hi <span data-atom="mention" data-attr-text="@kim">@kim</span>!</p>"#,
        &Schema::builtin(),
    )
    .blocks;
    assert_eq!(blocks[0].text(), "hi @kim!");
    assert!(blocks[0].runs.iter().all(|r| r.atom.is_none()));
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

#[test]
fn the_text_of_an_element_no_codec_claimed_is_not_decoded_twice() {
    let mut codecs = AtomCodecs::none();
    codecs.set("citation", Rc::new(PickyCiteCodec));
    let blocks = proseframe::engine::from_html_with(
        "<p>see <cite>&amp;amp;</cite> here</p>",
        &schema(),
        &codecs,
    )
    .blocks;
    assert_eq!(blocks[0].text(), "see &amp; here");
    assert!(blocks[0].runs.iter().all(|r| r.atom.is_none()));
}

fn rule() -> Block {
    Block::new(builtin::HORIZONTAL_RULE)
}

#[test]
fn an_em_dash_needs_a_hyphen_after_it_to_be_a_horizontal_rule() {
    let mut ed = editor();
    type_str(&mut ed, "\u{2014}");
    ed.handle_key(&Keystroke::key("space")).unwrap();
    type_str(&mut ed, "Hello");
    assert_eq!(ed.render(), "\u{2014} Hello|");
    assert_eq!(ed.document().block_count(), 1);

    let mut ed = editor();
    type_str(&mut ed, "\u{2014}-");
    assert_eq!(ed.render(), "[horizontal-rule] \n|");

    for prefix in ["___", "***"] {
        let mut ed = editor();
        type_str(&mut ed, prefix);
        assert_eq!(ed.render(), format!("{prefix}|"));
        ed.handle_key(&Keystroke::key("space")).unwrap();
        assert_eq!(ed.render(), "[horizontal-rule] \n|");
    }
}

#[test]
fn the_dash_rule_stays_inside_its_container() {
    let mut ed = editor();
    for c in "> ".chars() {
        let key = if c == ' ' {
            "space".to_owned()
        } else {
            c.to_string()
        };
        ed.handle_key(&Keystroke::key(&key)).unwrap();
    }
    for c in "--- ".chars() {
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
    assert_eq!(
        blocks[1].parents,
        vec![builtin::BLOCKQUOTE.to_owned()],
        "the block left behind is still quoted: {blocks:?}"
    );
    type_str(&mut ed, "next");
    assert_eq!(
        blocks[1].type_name,
        ed.document().block(1).unwrap().block.type_name
    );
}

#[test]
fn enter_backspace_and_delete_around_a_block_atom() {
    let mut ed = editor();
    type_str(&mut ed, "before");
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(rule())).unwrap();
    assert_eq!(ed.selection(), Selection::node(7));
    assert_eq!(ed.render(), "before⟨\n[horizontal-rule] ⟩");

    ed.execute(Command::SplitBlock).unwrap();
    assert_eq!(ed.render(), "before\n[horizontal-rule] \n|");
    assert_eq!(ed.document().block(1).unwrap().block, rule());

    pause(&mut ed);
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.render(), "before⟨\n[horizontal-rule] ⟩");
    assert_eq!(ed.selection(), Selection::node(7));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.render(), "before|");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "before\n[horizontal-rule] \n|");

    caret(&mut ed, 7);
    ed.execute(Command::DeleteForward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.render(), "before|\n");
    assert_eq!(ed.document().block_count(), 2);
}

#[test]
fn a_selection_never_rests_inside_a_block_atom() {
    let mut ed = rule_between_paragraphs();
    caret(&mut ed, 8);
    assert_eq!(ed.selection(), Selection::caret(7));
    caret(&mut ed, 1);
    caret(&mut ed, 8);
    assert_eq!(ed.selection(), Selection::caret(9));
    ed.set_selection(Selection::new(8, 8)).unwrap();
    assert!(ed.selection().is_collapsed());
    assert_ne!(ed.selection().head(), 8);
    ed.execute(Command::SelectNode {
        pos: 7,
        level: None,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::node(7));
    assert_eq!(ed.render(), "before⟨\n[horizontal-rule] ⟩\nafter");
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(ed.render(), "before\nx|\nafter");
    assert_no_rule(&ed);
}

#[test]
fn select_parent_from_a_top_level_node_selection_changes_nothing() {
    let mut ed = rule_between_paragraphs();
    ed.execute(Command::SelectNode {
        pos: 7,
        level: None,
    })
    .unwrap();
    let outcome = ed.execute(Command::SelectParentBlock).unwrap();
    assert!(!outcome.selection_changed());
    assert_eq!(ed.selection(), Selection::node(7));
    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
        .unwrap();
    assert_eq!(ed.render(), "before\n|after");
    assert_no_rule(&ed);
}

#[test]
fn block_atoms_round_trip_through_html() {
    let schema = Schema::builtin();
    let blocks = vec![
        proseframe::model::FragmentBlock {
            block: Block::new(builtin::PARAGRAPH),
            runs: vec![proseframe::model::FragmentRun::new(
                "above",
                BTreeSet::new(),
            )],
        },
        proseframe::model::FragmentBlock {
            block: rule(),
            runs: Vec::new(),
        },
        proseframe::model::FragmentBlock {
            block: Block::new(builtin::IMAGE)
                .with_attr("src", "cat.png")
                .with_attr("alt", "a cat")
                .with_attr("width", 300_i64),
            runs: Vec::new(),
        },
        proseframe::model::FragmentBlock {
            block: Block::new(builtin::PARAGRAPH),
            runs: vec![proseframe::model::FragmentRun::new(
                "below",
                BTreeSet::new(),
            )],
        },
    ];
    let html = proseframe::engine::to_html(&blocks, &schema);
    assert!(html.contains("<hr>"), "{html}");
    assert!(
        html.contains(r#"<img src="cat.png" alt="a cat" width="300">"#),
        "{html}"
    );
    assert_eq!(proseframe::engine::from_html(&html, &schema).blocks, blocks);

    let no_alt = vec![proseframe::model::FragmentBlock {
        block: Block::new(builtin::IMAGE).with_attr("src", "cat.png"),
        runs: Vec::new(),
    }];
    let html = proseframe::engine::to_html(&no_alt, &schema);
    assert_eq!(html, r#"<img src="cat.png">"#);
    assert_eq!(proseframe::engine::from_html(&html, &schema).blocks, no_alt);
}

#[test]
fn a_mark_carries_over_an_atom_without_covering_it_twice() {
    let mut ed = editor();
    type_str(&mut ed, "ab");
    caret(&mut ed, 2);
    insert_cite(&mut ed, "[1]");
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::ToggleFormat(Mark::flag(builtin::BOLD)))
        .unwrap();
    let runs = ed.document().block_runs(0).unwrap();
    assert!(
        runs.iter()
            .all(|r| r.formatting.contains(&Mark::flag(builtin::BOLD)))
    );
    assert_eq!(ed.document().atoms().len(), 1);
    assert_eq!(ed.render(), "⟨**a⟦citation:[1]⟧b**⟩");
}

#[test]
fn a_selection_that_reaches_a_block_atom_stops_at_the_text_beside_it() {
    let mut ed = rule_between_paragraphs();
    caret(&mut ed, 4);
    ed.execute(Command::MoveTo {
        pos: 8,
        extend: true,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::new(4, 7));
    let outcome = ed.execute(Command::InsertText("X".into())).unwrap();
    assert_eq!(outcome.rejection(), None);
    assert_eq!(ed.render(), "befX|\n[horizontal-rule] \nafter");
}

#[test]
fn typing_over_a_selection_across_a_block_atom_replaces_it() {
    let mut ed = rule_between_paragraphs();
    caret(&mut ed, 7);
    ed.execute(Command::MoveTo {
        pos: 11,
        extend: true,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::new(7, 11));
    let outcome = ed.execute(Command::InsertText("X".into())).unwrap();
    assert_eq!(outcome.rejection(), None);
    assert_eq!(ed.render(), "beforeX|ter");
    assert_no_rule(&ed);
}

type Edit = (&'static str, fn(&mut Editor), &'static str);

#[test]
fn every_edit_over_a_selected_block_atom_replaces_it() {
    let edits: [Edit; 5] = [
        (
            "an inline atom",
            |ed| drop(insert_cite(ed, "[1]")),
            "before
⟦citation:[1]⟧|
after",
        ),
        (
            "Backspace",
            |ed| {
                drop(
                    ed.execute(Command::DeleteBackward(Granularity::Grapheme))
                        .unwrap(),
                )
            },
            "before
|after",
        ),
        (
            "Delete",
            |ed| {
                drop(
                    ed.execute(Command::DeleteForward(Granularity::Grapheme))
                        .unwrap(),
                )
            },
            "before
|after",
        ),
        (
            "a paste",
            |ed| {
                drop(
                    ed.execute(Command::Paste(ClipboardPayload::plain("X")))
                        .unwrap(),
                )
            },
            "before
X|
after",
        ),
        (
            "a composition",
            |ed| {
                ed.begin_composition().unwrap();
                ed.update_composition("X", 1).unwrap();
                ed.end_composition().unwrap();
            },
            "before
X|
after",
        ),
    ];
    for (what, edit, expected) in edits {
        let mut ed = rule_between_paragraphs();
        ed.execute(Command::SelectNode {
            pos: 7,
            level: None,
        })
        .unwrap();
        edit(&mut ed);
        assert_eq!(ed.render(), expected, "{what}");
        assert_no_rule(&ed);
    }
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

fn assert_no_rule(ed: &Editor) {
    let doc = ed.document();
    assert!(
        doc.blocks().all(|b| b.block != rule()),
        "the rule is gone: {:?}",
        doc.blocks().map(|b| b.block.clone()).collect::<Vec<_>>()
    );
    doc.verify_cache()
        .expect("span cache agrees with Automerge");
    let mut pos = 0;
    for (i, block) in doc.blocks().enumerate() {
        assert_eq!(block.index, i);
        assert_eq!(block.range.start, pos);
        pos = block.range.end;
    }
    assert_eq!(pos, doc.len());
}

#[test]
fn typing_over_a_selected_leading_block_atom_makes_a_paragraph() {
    let mut ed = editor();
    ed.execute(Command::SetBlockType(rule())).unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "after");
    ed.execute(Command::SelectNode {
        pos: 0,
        level: None,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::node(0));
    let outcome = ed.execute(Command::InsertText("X".into())).unwrap();
    assert_eq!(outcome.rejection(), None);
    assert_eq!(ed.render(), "X|\nafter");
    assert_no_rule(&ed);
}

#[test]
fn undo_of_typing_over_a_selected_block_atom_restores_the_rule_selected() {
    let mut ed = rule_between_paragraphs();
    ed.execute(Command::SelectNode {
        pos: 7,
        level: None,
    })
    .unwrap();
    ed.execute(Command::InsertText("X".into())).unwrap();
    assert_eq!(ed.render(), "before\nX|\nafter");
    ed.execute(Command::Undo).unwrap();
    assert_eq!(ed.render(), "before⟨\n[horizontal-rule] ⟩\nafter");
    assert_eq!(ed.selection(), Selection::node(7));
    assert_eq!(
        ed.document().blocks().nth(1).map(|b| b.block.clone()),
        Some(rule())
    );
    ed.document().verify_cache().unwrap();
    ed.execute(Command::Redo).unwrap();
    assert_eq!(ed.render(), "before\nX|\nafter");
    assert_no_rule(&ed);
}

fn rule_then_image() -> Editor {
    let mut doc = testing::fresh_with_schema(schema());
    doc.insert(1, "before").unwrap();
    doc.split_block(doc.len(), rule()).unwrap();
    doc.split_block(
        doc.len(),
        Block::new(builtin::IMAGE).with_attr("src", "x.png"),
    )
    .unwrap();
    doc.split_block(doc.len(), Block::new(builtin::PARAGRAPH))
        .unwrap();
    doc.insert(doc.len(), "after").unwrap();
    doc.take_changes();
    Editor::with_document(doc, config())
}

fn types(ed: &Editor) -> Vec<String> {
    ed.document()
        .blocks()
        .map(|b| b.block.type_name.clone())
        .collect()
}

#[test]
fn inserting_a_rule_over_a_selected_block_atom_replaces_only_that_atom() {
    let mut ed = rule_then_image();
    ed.execute(Command::SelectNode {
        pos: 7,
        level: None,
    })
    .unwrap();
    assert_eq!(ed.selection(), Selection::node(7));
    assert!(
        ed.execute(Command::InsertHorizontalRule)
            .unwrap()
            .is_applied()
    );
    assert_eq!(
        types(&ed),
        ["paragraph", "horizontal-rule", "image", "paragraph"]
    );
    assert!(ed.document().validate().is_empty());

    let mut ed = editor();
    ed.execute(Command::SetBlockType(rule())).unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    ed.execute(Command::SetBlockType(rule())).unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "after");
    ed.execute(Command::SelectNode {
        pos: 0,
        level: None,
    })
    .unwrap();
    assert!(
        ed.execute(Command::InsertHorizontalRule)
            .unwrap()
            .is_applied()
    );
    assert_eq!(
        types(&ed),
        ["horizontal-rule", "horizontal-rule", "paragraph"]
    );
    assert!(ed.document().validate().is_empty());
}

#[test]
fn a_link_over_a_selected_block_atom_marks_nothing() {
    for leading in [true, false] {
        for cmd in [
            Command::SetLink {
                href: "https://x.test".into(),
            },
            Command::ToggleLink {
                href: "https://x.test".into(),
            },
        ] {
            let mut ed = if leading {
                let mut ed = editor();
                ed.execute(Command::SetBlockType(rule())).unwrap();
                ed.execute(Command::SplitBlock).unwrap();
                type_str(&mut ed, "text");
                ed
            } else {
                rule_between_paragraphs()
            };
            let pos = if leading { 0 } else { 7 };
            ed.execute(Command::SelectNode { pos, level: None })
                .unwrap();
            let spans = ed.document().spans();
            assert!(ed.can(&cmd), "{cmd:?}");
            let out = ed.execute(cmd.clone()).unwrap();
            assert!(out.is_applied(), "{cmd:?}: {out:?}");
            assert_eq!(ed.document().spans(), spans, "{cmd:?}");
        }
    }
}

#[test]
fn replacing_a_select_all_that_opens_with_a_block_atom_lands_in_a_paragraph() {
    let opens_with_a_rule = || {
        let mut ed = editor();
        ed.execute(Command::InsertHorizontalRule).unwrap();
        type_str(&mut ed, "tail");
        assert_eq!(ed.render(), "[horizontal-rule] \ntail|");
        ed.execute(Command::SelectAll).unwrap();
        pause(&mut ed);
        ed
    };
    for (cmd, shown) in [
        (Command::InsertText("x".into()), "x|"),
        (Command::InsertLineBreak, "\u{23CE}|"),
        (Command::Paste(ClipboardPayload::plain("pasted")), "pasted|"),
    ] {
        let mut ed = opens_with_a_rule();
        let before = ed.document().spans();
        assert!(ed.execute(cmd.clone()).unwrap().is_applied(), "{cmd:?}");
        assert_eq!(ed.render(), shown, "{cmd:?}");
        assert!(ed.document().validate().is_empty(), "{cmd:?}");
        ed.execute(Command::Undo).unwrap();
        assert_eq!(ed.document().spans(), before, "{cmd:?} undone");
    }
    let mut ed = opens_with_a_rule();
    ed.begin_composition().unwrap();
    ed.update_composition("x", 1).unwrap();
    ed.end_composition().unwrap();
    assert_eq!(ed.render(), "x|");

    let mut ed = editor();
    ed.execute(Command::SetBlockType(rule().within(builtin::BLOCKQUOTE)))
        .unwrap();
    ed.execute(Command::SplitBlock).unwrap();
    type_str(&mut ed, "tail");
    ed.execute(Command::SelectAll).unwrap();
    ed.execute(Command::InsertText("x".into())).unwrap();
    assert_eq!(ed.render(), "> x|");
    assert!(ed.document().validate().is_empty());
}

#[test]
fn cutting_a_select_all_of_a_lone_block_atom_takes_it() {
    for atom in [rule(), Block::new(builtin::IMAGE).with_attr("src", "x.png")] {
        let mut ed = editor();
        ed.execute(Command::SetBlockType(atom.clone())).unwrap();
        assert_eq!(ed.document().len(), 1, "one {atom:?} and nothing else");
        ed.execute(Command::SelectAll).unwrap();
        let out = ed.execute(Command::Cut).unwrap();
        let copied = out.clipboard().and_then(|c| c.fragment.clone());
        assert_eq!(
            copied.map(|f| f.blocks.iter().map(|b| b.block.type_name.clone()).collect()),
            Some(vec![atom.type_name.clone()]),
            "the atom is copied"
        );
        assert_eq!(ed.render(), "|", "{atom:?}");
        assert!(ed.document().validate().is_empty());
    }
}
