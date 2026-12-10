use std::cell::Cell;
#[cfg(feature = "automerge")]
use std::cell::RefCell;
#[cfg(feature = "automerge")]
use std::rc::Rc;

#[cfg(feature = "automerge")]
use automerge::ReadDoc;
use proseframe::Document;
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Error, Feature, Initial, Kit};
use proseframe::engine::block_cache::BlockCache;
use proseframe::engine::drawn::{DrawnEdit, DrawnRun, DrawnText, Materialized, Materializing};
#[cfg(feature = "automerge")]
use proseframe::engine::hidden::{HiddenRange, HiddenText};
use proseframe::engine::{Command, Selection};
#[cfg(feature = "automerge")]
use proseframe::model::testing;
use proseframe::model::{Block, Contents, PlaceError, builtin};

use super::{handle, paragraphs_of, session, texts, type_text, undo};

fn heading() -> Block {
    Block::new(builtin::HEADING).with_attr("level", 1i64)
}

fn type_name(doc: &Document<Chosen>, block: usize) -> String {
    doc.read(|r| {
        let contents: &Contents = &r;
        contents.block(block).unwrap().block.type_name
    })
    .unwrap()
}

#[test]
fn the_block_at_an_index_gives_the_id_and_the_places_an_edit_writes_by() {
    let (doc, _clock) = handle(&["one", "two", "three", "four"]);
    doc.edit(EditOptions::undoable("Retype"), |edit| {
        let fourth = edit.nth_block(3).unwrap().id().clone();
        edit.set_block(&fourth, heading())?;
        let inside = edit.nth_block(1).unwrap().at(1)?;
        edit.split(&inside, Block::new(builtin::PARAGRAPH))?;
        Ok::<_, Error>(())
    })
    .unwrap();
    assert_eq!(texts(&doc), ["one", "t", "wo", "three", "four"]);
    assert_eq!(type_name(&doc, 4), builtin::HEADING);
    assert_eq!(type_name(&doc, 3), builtin::PARAGRAPH);
    assert!(doc.read(|r| r.nth_block(5).is_none()).unwrap());
}

#[test]
fn a_place_reads_back_as_the_flat_position_of_its_letter_until_its_paragraph_changes() {
    let (doc, _clock) = handle(&["one", "", "three"]);
    doc.read(|r| {
        let contents: &Contents = &r;
        for (i, block) in contents.blocks().enumerate() {
            let text = block.text_range();
            for k in 0..=text.end - text.start {
                let place = r.nth_block(i).unwrap().at(k).unwrap();
                assert_eq!(r.position_of(&place), Ok(text.start + k), "{i}, {k}");
            }
        }
    })
    .unwrap();
    let kept = doc
        .read(|r| r.nth_block(2).unwrap().at(2).unwrap())
        .unwrap();
    doc.edit(EditOptions::undoable("Type"), |edit| {
        edit.insert(&edit.read().end(), "!").map(drop)
    })
    .unwrap();
    let refused = doc.read(|r| r.position_of(&kept)).unwrap();
    assert!(
        matches!(refused, Err(PlaceError::Changed { .. })),
        "{refused:?}"
    );
}

#[cfg(feature = "automerge")]
struct Ops(Rc<RefCell<Vec<Option<u64>>>>);

#[cfg(feature = "automerge")]
impl HiddenText for Ops {
    fn hidden(&self, doc: &Contents) -> Vec<HiddenRange> {
        self.0
            .borrow_mut()
            .push(doc.with_native(|am| am.stats().num_ops));
        Vec::new()
    }
}

#[cfg(feature = "automerge")]
#[test]
fn a_read_and_a_provider_reach_the_automerge_document_and_other_stores_answer_none() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let profile = Kit::rich_text()
        .with(Feature::new("ops").hide(Ops(seen.clone())))
        .unwrap()
        .profile("notes");
    let initial = Initial::new().content(paragraphs_of(&["ferry pier"]));
    let doc = Document::create(Chosen, profile, session().0, initial).unwrap();
    type_text(&doc, "the ");
    let read = doc
        .read(|r| r.with_native(|am| am.stats().num_ops))
        .unwrap();
    let asked = seen.borrow().last().cloned().unwrap();
    assert_eq!(asked, read);
    match testing::store_name() {
        "automerge" => assert!(read.is_some_and(|ops| ops > 0)),
        _ => assert_eq!(read, None),
    }
}

#[test]
fn a_cache_keeping_three_states_reads_three_documents_asked_in_turn_once_per_change() {
    let docs: Vec<Document<Chosen>> = (0..3).map(|_| handle(&["a", "b", "c"]).0).collect();
    let mut cache = BlockCache::new().keeping(3);
    let reads = Cell::new(0);
    let ask_each = |cache: &mut BlockCache<()>| {
        for doc in &docs {
            doc.read(|r| cache.update(&r, |_, _| reads.set(reads.get() + 1)))
                .unwrap();
        }
    };
    ask_each(&mut cache);
    ask_each(&mut cache);
    assert_eq!(reads.get(), 9);
    type_text(&docs[1], "x");
    ask_each(&mut cache);
    assert_eq!(reads.get(), 10);
}

struct Salutation;

impl DrawnText for Salutation {
    fn runs(&self, doc: &Contents) -> Vec<DrawnRun> {
        if doc.block_text(0).as_deref() == Some("") {
            vec![DrawnRun::new(1, "Dear reader,")]
        } else {
            Vec::new()
        }
    }

    fn materialize_in(
        &self,
        doc: &mut Materializing<'_>,
        run: &DrawnRun,
        _edit: &DrawnEdit,
    ) -> proseframe::model::Result<Materialized> {
        let stored = doc.store(run)?;
        doc.set_block_type(0, heading())?;
        Ok(stored)
    }
}

#[test]
fn what_a_provider_writes_while_materializing_and_the_edit_are_one_undo_step() {
    let profile = Kit::rich_text()
        .with(Feature::new("salutation").drawn(Salutation))
        .unwrap()
        .profile("notes");
    let initial = Initial::new().content(paragraphs_of(&["", "the letter"]));
    let doc = Document::create(Chosen, profile, session().0, initial).unwrap();
    doc.edit(EditOptions::maintenance("Put the caret"), |w| {
        w.select(Selection::caret(1))
    })
    .unwrap();
    type_text(&doc, "Oh, ");
    assert_eq!(texts(&doc), ["Oh, Dear reader,", "the letter"]);
    assert_eq!(type_name(&doc, 0), builtin::HEADING);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["", "the letter"]);
    assert_eq!(type_name(&doc, 0), builtin::PARAGRAPH);
    assert!(doc.execute(Command::Redo).unwrap().is_applied());
    assert_eq!(type_name(&doc, 0), builtin::HEADING);
}
