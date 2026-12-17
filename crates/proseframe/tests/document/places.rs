use std::collections::BTreeSet;

use proseframe::Document;
use proseframe::adapter::store::Persistent;
use proseframe::document::testing::Chosen;
use proseframe::document::{Backend, EditOptions, Here, Initial, Profile, Replicated, Where};
use proseframe::engine::{ClipboardPayload, Command, Selection, SurfaceConfig};
use proseframe::model::{
    Block, BlockId, BlockSpec, Contents, Fragment, Mark, PlaceError, Schema, TextRange, Unit,
    builtin, testing,
};

use super::{block_on, counted, handle, profile, session};

pub fn insert_at_start<B: Backend>(doc: &Document<B>, of: &TextRange, s: &str) {
    doc.edit(EditOptions::undoable("Write"), |w| {
        let at = w.read().block(of.start().block()).unwrap().start();
        w.insert(&at, s)
    })
    .unwrap();
}

fn empty_paragraph() -> Fragment {
    Fragment::build(|f| {
        f.paragraph();
    })
}

fn text_of<B: Backend>(doc: &Document<B>, range: &TextRange) -> Result<String, PlaceError> {
    doc.read(|r| r.text_of(range)).unwrap()
}

fn bold() -> Mark {
    Mark::flag(builtin::BOLD)
}

#[test]
fn a_place_stays_good_through_formatting_and_other_paragraphs_and_is_refused_once_its_own_text_changes()
 {
    let (doc, _clock) = handle(&["frost line", "late planting", "the gate"]);
    let (line, late, gate) = doc
        .read(|r| {
            (
                r.find("line").unwrap(),
                r.find("late").unwrap(),
                r.find("gate").unwrap(),
            )
        })
        .unwrap();
    doc.edit(EditOptions::undoable("Rework"), |w| {
        w.format(&w.read().find("frost").unwrap(), &bold(), true)?;
        let heading = Block::new(builtin::HEADING).with_attr("level", 1i64);
        w.set_block(line.start().block(), heading)?;
        let at = w.read().block(late.start().block()).unwrap().start();
        w.insert(&at, "very ")?;
        let first = w.read().first_block().id().clone();
        w.insert_blocks(Where::Before(first), &empty_paragraph())
    })
    .unwrap();
    assert_eq!(text_of(&doc, &line).as_deref(), Ok("line"));
    assert_eq!(text_of(&doc, &gate).as_deref(), Ok("gate"));
    assert_eq!(
        text_of(&doc, &late),
        Err(PlaceError::Changed {
            block: late.start().block().clone()
        })
    );

    insert_at_start(&doc, &line, "the ");
    assert!(matches!(
        text_of(&doc, &line),
        Err(PlaceError::Changed { .. })
    ));
    assert_eq!(text_of(&doc, &gate).as_deref(), Ok("gate"));

    doc.edit(EditOptions::undoable("Cut"), |w| {
        w.remove_block(gate.start().block())
    })
    .unwrap();
    assert_eq!(
        text_of(&doc, &gate),
        Err(PlaceError::Gone {
            block: gate.start().block().clone()
        })
    );
}

fn a_teammates_change<B: Persistent + Replicated + Clone>(doc: &Document<B>) {
    let (line, late) = doc
        .read(|r| (r.find("line").unwrap(), r.find("late").unwrap()))
        .unwrap();
    let teammate = doc.fork(session().0).unwrap();
    insert_at_start(&teammate, &late, "very ");
    let packet = teammate.replica_packet().unwrap();
    block_on(doc.receive(&packet, Here)).unwrap();
    assert_eq!(text_of(doc, &line).as_deref(), Ok("line"));
    assert!(matches!(
        text_of(doc, &late),
        Err(PlaceError::Changed { .. })
    ));
    let refused = doc
        .edit(EditOptions::undoable("Stress"), |w| {
            w.insert(late.end(), "!")
        })
        .unwrap_err();
    assert!(
        matches!(
            refused,
            proseframe::document::Error::Model(proseframe::model::ModelError::Place(
                PlaceError::Changed { .. }
            ))
        ),
        "a write at the changed paragraph is refused: {refused:?}"
    );
    doc.edit(EditOptions::undoable("Stress"), |w| {
        w.insert(line.end(), "!")
    })
    .unwrap();
    let texts = doc
        .read(|r| r.blocks().map(|b| b.text().to_owned()).collect::<Vec<_>>())
        .unwrap();
    assert_eq!(texts, ["frost line!", "very late planting"]);
}

#[test]
fn a_teammates_change_to_another_paragraph_keeps_a_place_and_one_to_its_own_refuses_it() {
    if !testing::skip_unless_merge() {
        return;
    }
    a_teammates_change(&handle(&["frost line", "late planting"]).0);
    let (doc, switch) = counted(&["frost line", "late planting"]);
    switch.reset_merges();
    a_teammates_change(&doc);
}

#[test]
fn blocks_and_runs_carry_their_own_ranges() {
    let (doc, _clock) = handle(&["We planted late", "Check the line"]);
    doc.edit(EditOptions::undoable("Stress"), |w| {
        w.format(&w.read().find("late").unwrap(), &bold(), true)
    })
    .unwrap();
    doc.read(|r| {
        let mut runs = Vec::new();
        for block in r.blocks() {
            assert_eq!(r.block(block.id()).unwrap().text(), block.text());
            assert_eq!(
                block.id().to_string().parse::<BlockId>().as_ref(),
                Ok(block.id())
            );
            for run in block.runs() {
                assert_eq!(r.text_of(&run.range()).as_deref(), Ok(run.text()));
                let bolded = r.marks_at(run.range().start()).unwrap().contains(&bold());
                assert_eq!(run.formatting().contains(&bold()), bolded);
                runs.push((run.text().to_owned(), bolded));
            }
        }
        let expected = [
            ("We planted ", false),
            ("late", true),
            ("Check the line", false),
        ];
        assert_eq!(runs, expected.map(|(t, b)| (t.to_owned(), b)));
        let ids: BTreeSet<_> = r.blocks().map(|b| b.id().clone()).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(
            r.text_of(&r.everything()).as_deref(),
            Ok("We planted late\nCheck the line")
        );
    })
    .unwrap();
}

#[test]
fn find_answers_each_match_inside_one_paragraph() {
    let (doc, _clock) = handle(&["um, née um", "drum um"]);
    doc.read(|r| {
        let ids: Vec<BlockId> = r.blocks().map(|b| b.id().clone()).collect();
        let hits: Vec<(usize, usize)> = r
            .find_all("um")
            .iter()
            .map(|hit| {
                assert_eq!(r.text_of(hit).as_deref(), Ok("um"));
                let block = ids.iter().position(|id| id == hit.start().block()).unwrap();
                (block, hit.start().offset())
            })
            .collect();
        assert_eq!(hits, [(0, 0), (0, 8), (1, 2), (1, 5)]);
        assert!(r.find("um\ndrum").is_none());
        assert!(r.find("").is_none());
        let second = r.last_block();
        assert_eq!(second.find("um").unwrap().start().offset(), 2);
    })
    .unwrap();
}

#[test]
fn plain_text_turns_a_services_offsets_back_into_ranges_and_refuses_a_changed_paragraph() {
    let (doc, _clock) = handle(&["Tamsin 🌍 road", "née Ward"]);
    let (road, ward, nee, across) = doc
        .read(|r| {
            let plain = r.plain_text();
            let s = plain.as_str();
            assert_eq!(s, "Tamsin 🌍 road\nnée Ward");
            let bytes = s.find("road").unwrap();
            let road = plain.range_from_bytes(bytes..bytes + 4).unwrap();
            assert_eq!(plain.bytes_of(&road), Ok(bytes..bytes + 4));
            let units = s[..s.find("Ward").unwrap()].encode_utf16().count();
            let ward = plain.range_from_utf16(units..units + 4).unwrap();
            assert_eq!(plain.utf16_of(&ward), Ok(units..units + 4));
            let chars = s[..s.find("née").unwrap()].chars().count();
            let nee = plain.range_from_chars(chars..chars + 3).unwrap();
            let across = plain.range_from_bytes(bytes..s.find("é").unwrap()).unwrap();

            let globe = s.find('🌍').unwrap();
            assert!(matches!(
                plain.range_from_bytes(globe + 1..globe + 4),
                Err(PlaceError::NotAnOffset {
                    unit: Unit::Bytes,
                    ..
                })
            ));
            let globe_units = s[..globe].encode_utf16().count();
            assert!(matches!(
                plain.range_from_utf16(globe_units + 1..globe_units + 2),
                Err(PlaceError::NotAnOffset {
                    unit: Unit::Utf16,
                    ..
                })
            ));
            assert!(matches!(
                plain.range_from_chars(0..s.chars().count() + 1),
                Err(PlaceError::PastEnd { .. })
            ));

            let first = r.first_block();
            let at = first.at_utf16(globe_units + 2).unwrap();
            assert_eq!(at.offset(), 8);
            assert_eq!(first.byte_of(&at), Ok(globe + 4));
            assert!(first.at_byte(globe + 2).is_err());
            (road, ward, nee, across)
        })
        .unwrap();
    assert_eq!(text_of(&doc, &road).as_deref(), Ok("road"));
    assert_eq!(text_of(&doc, &ward).as_deref(), Ok("Ward"));
    assert_eq!(text_of(&doc, &nee).as_deref(), Ok("née"));
    assert_eq!(text_of(&doc, &across).as_deref(), Ok("road\nn"));

    insert_at_start(&doc, &ward, "Mrs ");
    assert_eq!(text_of(&doc, &road).as_deref(), Ok("road"));
    assert!(matches!(
        text_of(&doc, &ward),
        Err(PlaceError::Changed { .. })
    ));
    assert!(matches!(
        text_of(&doc, &across),
        Err(PlaceError::Changed { .. })
    ));
}

#[test]
fn a_fragment_holds_the_blocks_and_runs_of_its_range() {
    let (doc, _clock) = handle(&["We planted late", "Check the line"]);
    doc.edit(EditOptions::undoable("Stress"), |w| {
        w.format(&w.read().find("late").unwrap(), &bold(), true)
    })
    .unwrap();
    let fragment = doc
        .read(|r| {
            let from = r.find("late").unwrap();
            let to = r.find("Check").unwrap();
            r.fragment(&r.range(from.start(), to.end()).unwrap())
        })
        .unwrap()
        .unwrap();
    let runs: Vec<Vec<(String, bool)>> = fragment
        .blocks
        .iter()
        .map(|block| {
            block
                .runs
                .iter()
                .map(|run| (run.text.clone(), run.formatting.contains(&bold())))
                .collect()
        })
        .collect();
    assert_eq!(
        runs,
        [
            vec![("late".to_owned(), true)],
            vec![("Check".to_owned(), false)]
        ]
    );
}

const NOTE_KINDS: [(&str, &str); 11] = [
    (
        "paragraphs",
        "<p>We planted late.</p><p>The frost held off.</p>",
    ),
    (
        "marks",
        "<p>A <strong>bold</strong>, <em>soft</em> and <s>struck</s> word.</p>",
    ),
    (
        "a link",
        "<p>See <a href=\"https://example.com/frost\">the frost table</a> first.</p>",
    ),
    (
        "a flat bullet list",
        "<p>Before</p><ul><li>apples</li><li>pears</li></ul><p>after</p>",
    ),
    (
        "a flat ordered list",
        "<ol><li>dig</li><li>plant</li><li>water</li></ol><p>after</p>",
    ),
    (
        "a nested list",
        "<ul><li>apples<ul><li>pears</li></ul></li></ul><p>after</p>",
    ),
    (
        "an ordered list in a bullet list",
        "<ul><li>tools<ol><li>spade</li><li>rake</li></ol></li><li>seeds</li></ul><p>after</p>",
    ),
    (
        "a list-only note",
        "<ul><li>apples</li><li>pears<ul><li>late pears</li></ul></li></ul>",
    ),
    (
        "unfit blocks",
        "<h1>Title</h1><blockquote><p>quoted</p></blockquote><table><tr><td>cell</td></tr></table><pre>code</pre>",
    ),
    ("blank", "<p></p><p>   </p>"),
    ("plain text", "just the words, no tags"),
];

fn note_of(html: &str) -> Document<Chosen> {
    let surface = SurfaceConfig::rich_text()
        .blocks([
            builtin::PARAGRAPH,
            builtin::BULLET_ITEM,
            builtin::ORDERED_ITEM,
        ])
        .tables(false);
    let profile = Profile::new("test-notes", Schema::builtin(), surface);
    let doc = Document::create(Chosen, profile, session().0, Initial::new()).unwrap();
    let payload = ClipboardPayload {
        text: String::new(),
        fragment: None,
        html: Some(html.to_owned()),
    };
    doc.execute(Command::Paste(payload)).unwrap();
    doc
}

fn copied_and_copy(doc: &Document<Chosen>) -> (Option<String>, Option<String>) {
    let read = doc.read(|r| r.copied(&r.selection())).unwrap();
    let copy = doc.execute(Command::Copy).unwrap();
    let clipboard = copy.clipboard().and_then(|copied| copied.html.clone());
    (read.and_then(|copied| copied.html), clipboard)
}

#[test]
fn a_copy_read_is_the_html_copy_writes_for_everything_and_each_selected_block_and_list_of_every_kind_of_note()
 {
    for (kind, html) in NOTE_KINDS {
        let doc = note_of(html);
        let everything = doc
            .read(|r| r.copied(&Selection::All { end: r.len() }))
            .unwrap()
            .and_then(|copied| copied.html);
        doc.execute(Command::SelectAll).unwrap();
        let (_, clipboard) = copied_and_copy(&doc);
        assert!(clipboard.is_some(), "{kind}: Copy wrote no HTML");
        assert_eq!(everything, clipboard, "{kind}: everything");
        let starts: Vec<usize> = doc
            .read(|r| {
                (0..r.block_count())
                    .map(|i| Contents::block(&r, i).unwrap().text_range().start)
                    .collect()
            })
            .unwrap();
        for (block, pos) in starts.into_iter().enumerate() {
            doc.execute(Command::MoveTo { pos, extend: false }).unwrap();
            for parent in 0..3 {
                doc.execute(Command::SelectParentBlock).unwrap();
                let (read, clipboard) = copied_and_copy(&doc);
                assert_eq!(read, clipboard, "{kind}: block {block}, parent {parent}");
            }
        }
    }
}

#[test]
fn a_copy_read_of_a_container_selected_inside_another_is_the_html_copy_writes() {
    let mut schema = Schema::builtin();
    schema
        .add_block(BlockSpec::container("aside"))
        .unwrap()
        .add_block(BlockSpec::container("section").selectable(true))
        .unwrap();
    let within =
        |parents: &[&str]| Block::new(builtin::PARAGRAPH).with_parents(parents.iter().copied());
    let content = Fragment::build(|f| {
        f.block(within(&["aside", "section"])).text("inner one");
        f.block(within(&["aside", "section"])).text("inner two");
        f.block(within(&["aside"])).text("outer");
    });
    let initial = Initial::new().content(content);
    let doc = Document::create(Chosen, profile(schema), session().0, initial).unwrap();
    let pos = doc
        .read(|r| Contents::block(&r, 0).unwrap().range.start)
        .unwrap();
    let selected = doc
        .execute(Command::SelectNode {
            pos,
            level: Some(1),
        })
        .unwrap();
    assert!(selected.is_applied());
    let (read, clipboard) = copied_and_copy(&doc);
    assert!(clipboard.is_some());
    assert_eq!(read, clipboard);
}

#[test]
fn checking_a_place_makes_no_store_call() {
    let (doc, switch) = counted(&["frost line", "late planting"]);
    let planting = doc.read(|r| r.find("planting").unwrap()).unwrap();
    doc.edit(EditOptions::maintenance("Open a line"), |w| {
        let first = w.read().first_block().id().clone();
        w.insert_blocks(Where::Before(first), &empty_paragraph())
    })
    .unwrap();
    let calls = switch.calls();
    doc.read(|r| {
        assert_eq!(r.text_of(&planting).as_deref(), Ok("planting"));
        r.marks_at(planting.start()).unwrap();
        r.annotations_at(planting.end()).unwrap();
        r.range(planting.end(), planting.start()).unwrap();
    })
    .unwrap();
    assert_eq!(switch.calls(), calls);
}

fn content_of(r: &proseframe::document::Read<'_>, id: &proseframe::model::InstanceId) -> TextRange {
    let whole = r.inline_range(id).unwrap();
    r.range(
        &whole.start().after(1).unwrap(),
        &whole.end().before(1).unwrap(),
    )
    .unwrap()
}

#[test]
fn an_inline_containers_range_runs_from_its_open_token_past_its_close_token() {
    let initial = proseframe::document::Initial::new()
        .content(super::paragraphs_of(&["a ferry", "see  here"]));
    let doc = Document::create(
        proseframe::document::testing::Chosen,
        super::profile(crate::model::common::inline::schema()),
        session().0,
        initial,
    )
    .unwrap();
    let note = doc
        .edit(EditOptions::undoable("Add a note"), |w| {
            let at = w.read().last_block().at(4)?;
            let content = proseframe::model::InlineFragment::new().text("Ames");
            w.insert_inline(&at, "footnote", &Default::default(), Some(&content))
        })
        .unwrap();
    let (whole, last) = doc
        .read(|r| (r.inline_range(&note).unwrap(), r.last_block().id().clone()))
        .unwrap();
    assert_eq!(whole.start().block(), &last);
    assert_eq!((whole.start().offset(), whole.end().offset()), (4, 10));
    assert_eq!(
        doc.read(|r| r.text_of(&content_of(&r, &note)))
            .unwrap()
            .unwrap(),
        "Ames"
    );
    doc.edit(EditOptions::undoable("Write"), |w| {
        let end = content_of(&w.read(), &note).end().clone();
        w.insert(&end, "!")
    })
    .unwrap();
    assert_eq!(
        doc.read(|r| r.text_of(&content_of(&r, &note)))
            .unwrap()
            .unwrap(),
        "Ames!"
    );
}
