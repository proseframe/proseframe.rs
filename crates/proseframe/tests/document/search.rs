use proseframe::Document;
use proseframe::document::search::{self, ReplaceStep, SearchQuery};
use proseframe::document::testing::Chosen;
use proseframe::document::{EditOptions, Initial, Kit};
use proseframe::engine::Selection;

use super::{paragraphs_of, session, texts, undo};

fn create(paragraphs: &[&str]) -> Document<Chosen> {
    let kit = Kit::rich_text().with(search::feature()).unwrap();
    let initial = Initial::new().content(paragraphs_of(paragraphs));
    Document::create(Chosen, kit.profile("notes"), session().0, initial).unwrap()
}

fn select(doc: &Document<Chosen>, from: usize, to: usize) {
    doc.edit(EditOptions::maintenance("Select"), |w| {
        w.select(Selection::new(from, to))
    })
    .unwrap();
}

#[test]
fn replace_one_through_the_feature_replaces_the_current_match_and_selects_the_next() {
    let doc = create(&["ferry pier", "ferry dock"]);
    let query = SearchQuery::new("ferry").replace("barge");
    let first = doc
        .read(|r| search::find_all(&r, &query, None))
        .unwrap()
        .remove(0);
    select(&doc, first.range.start, first.range.end);
    let step = doc
        .read(|r| search::replace_next_command(&r, &query, None, r.selection().range(), true, true))
        .unwrap();
    let Some(ReplaceStep::Replace {
        command, selected, ..
    }) = step
    else {
        panic!("a replacement")
    };
    assert!(selected.is_some());
    assert!(doc.execute(command).unwrap().is_applied());
    assert_eq!(texts(&doc), ["barge pier", "ferry dock"]);
    let now = doc.read(|r| r.selection().range()).unwrap();
    assert_eq!(Some(now), selected.map(|m| m.range));
}

#[test]
fn replace_all_through_the_feature_is_one_undo_step() {
    let doc = create(&["ferry pier", "ferry dock, ferry"]);
    let query = SearchQuery::new("ferry").replace("barge");
    let (command, count) = doc
        .read(|r| search::replace_all_command(&r, &query, None, |_| false))
        .unwrap()
        .unwrap();
    assert_eq!(count, 3);
    assert!(doc.execute(command).unwrap().is_applied());
    assert_eq!(texts(&doc), ["barge pier", "barge dock, barge"]);
    assert!(undo(&doc));
    assert_eq!(texts(&doc), ["ferry pier", "ferry dock, ferry"]);
}

#[test]
fn a_document_without_the_feature_refuses_the_replace_command() {
    let kit = Kit::rich_text();
    let initial = Initial::new().content(paragraphs_of(&["ferry"]));
    let doc = Document::create(Chosen, kit.profile("notes"), session().0, initial).unwrap();
    let query = SearchQuery::new("ferry").replace("barge");
    let (command, _) = doc
        .read(|r| search::replace_all_command(&r, &query, None, |_| false))
        .unwrap()
        .unwrap();
    assert!(!doc.execute(command).unwrap().is_applied());
    assert_eq!(texts(&doc), ["ferry"]);
}
