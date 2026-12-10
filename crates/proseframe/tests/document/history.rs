use automerge::ReadDoc;
use proseframe::Document;
use proseframe::adapter::store::Store;
use proseframe::document::{
    Automerge, Checkpoint, EditOptions, Error, Here, HistoryQuery, Initial, Revision, Session,
};
use proseframe::engine::Command;
use proseframe::model::{ModelError, Schema};
use proseframe::store::ChangeKind;
use proseframe::store::automerge::{AutomergeStore, Inspection};

use super::{AUTHOR, TYPING, block_on, profile, session};
use proseframe::adapter::store::PersistentStore;

fn created() -> (Document<Automerge>, proseframe::view::clock::ManualClock) {
    let (session, clock) = session();
    let doc = Document::create(
        Automerge,
        profile(Schema::builtin()),
        session,
        Initial::new(),
    )
    .unwrap();
    (doc, clock)
}

fn key(doc: &Document<Automerge>, clock: &proseframe::view::clock::ManualClock, text: &str) {
    clock.advance(5_000);
    assert!(
        doc.execute(Command::InsertText(text.into()))
            .unwrap()
            .is_applied()
    );
}

fn all(doc: &Document<Automerge>, first: HistoryQuery<Automerge>) -> Vec<String> {
    let mut out = Vec::new();
    let mut query = Some(first);
    while let Some(next) = query {
        let page = doc.history(next).unwrap();
        out.extend(page.entries().iter().map(|e| format!("{:?}", e.revision())));
        query = page.next();
    }
    out
}

#[test]
fn history_pages_read_from_one_point_while_the_editor_and_a_teammate_write() {
    let (doc, clock) = created();
    for letter in ["a", "b", "c", "d", "e", "f", "g"] {
        key(&doc, &clock, letter);
    }
    let whole = all(&doc, HistoryQuery::newest(100));
    assert_eq!(whole.len(), 8);
    let first = doc.history(HistoryQuery::newest(3)).unwrap();
    let teammate = doc.fork(Session::new("p-40")).unwrap();
    teammate
        .edit(EditOptions::undoable("Add a note"), |w| {
            w.insert(&w.read().start(), "note ")
        })
        .unwrap();
    block_on(doc.receive(&teammate.replica_packet().unwrap(), Here)).unwrap();
    key(&doc, &clock, "h");
    let mut paged: Vec<String> = first
        .entries()
        .iter()
        .map(|e| format!("{:?}", e.revision()))
        .collect();
    paged.extend(all(&doc, first.next().unwrap()));
    assert_eq!(paged, whole);
    assert_eq!(all(&doc, HistoryQuery::newest(100)).len(), 10);
    let (other, _) = created();
    assert!(matches!(
        other.history(first.next().unwrap()),
        Err(Error::Model(ModelError::Unsupported(_)))
    ));
}

#[test]
fn a_changes_author_reason_kind_and_time_read_back_after_a_reload() {
    let (doc, clock) = created();
    clock.advance(61_500);
    doc.edit(EditOptions::undoable("Add the date"), |w| {
        w.insert(&w.read().start(), "Monday")
    })
    .unwrap();
    key(&doc, &clock, "!");
    let bytes = doc.checkpoint().unwrap().encode();
    let reopened = Document::open(
        Automerge,
        profile(Schema::builtin()),
        Session::new("p-99"),
        &Checkpoint::decode(&bytes).unwrap(),
    )
    .unwrap();
    let page = reopened.history(HistoryQuery::newest(3)).unwrap();
    let read: Vec<_> = page
        .entries()
        .iter()
        .map(|e| (e.author(), e.kind(), e.reason(), e.time_ms(), e.is_legacy()))
        .collect();
    assert_eq!(
        read,
        [
            (
                Some(AUTHOR),
                Some(ChangeKind::Input),
                Some(TYPING),
                Some(1_700_000_066_000),
                false
            ),
            (
                Some(AUTHOR),
                Some(ChangeKind::Edit),
                Some("Add the date"),
                Some(1_700_000_061_000),
                false
            ),
            (
                Some(AUTHOR),
                Some(ChangeKind::Create),
                None,
                Some(1_700_000_000_000),
                false
            ),
        ]
    );
    assert!(page.next().is_none());
    let actor = doc
        .with_native(|am| am.get_actor().to_hex_string())
        .unwrap();
    assert!(page.entries().iter().all(|e| e.actor() == actor));
}

#[test]
fn a_change_written_before_the_record_keeps_its_actor_and_message() {
    let mut made =
        proseframe::model::Document::with_store(Box::new(AutomergeStore::new()), Schema::builtin())
            .unwrap();
    let mut legacy = AutomergeStore::load(&made.save().unwrap()).unwrap();
    legacy.insert_text(1, "Imported").unwrap();
    legacy.as_autocommit_mut().commit_with(
        automerge::transaction::CommitOptions::default().with_message("Imported from the old app"),
    );
    let actor = legacy.actor();
    let doc = Document::open(
        Automerge,
        profile(Schema::builtin()),
        Session::new(AUTHOR),
        legacy.save().unwrap().as_slice(),
    )
    .unwrap();
    let page = doc.history(HistoryQuery::newest(10)).unwrap();
    let old = page
        .entries()
        .iter()
        .find(|e| e.message().is_some())
        .unwrap();
    assert!(old.is_legacy());
    assert_eq!(
        (
            old.actor(),
            old.message(),
            old.reason(),
            old.author(),
            old.kind(),
            old.time_ms()
        ),
        (
            actor.as_str(),
            Some("Imported from the old app"),
            Some("Imported from the old app"),
            None,
            None,
            None
        )
    );
}

#[test]
fn a_revision_turns_into_heads_for_a_native_read_of_the_document_then() {
    let (doc, clock) = created();
    key(&doc, &clock, "first");
    let then = doc.revision().unwrap();
    key(&doc, &clock, " second");
    let heads = then.heads();
    assert_eq!(Revision::from_heads(&heads), then);
    let (text_then, text_now) = doc
        .with_native(|am| {
            let content = Inspection::new(am).unwrap().content().clone();
            (
                am.text_at(&content, &heads).unwrap(),
                am.text(&content).unwrap(),
            )
        })
        .unwrap();
    assert!(text_then.ends_with("first") && text_now.ends_with("first second"));
}

#[test]
fn an_edit_reads_the_native_document_with_its_own_writes_where_the_handle_is_busy() {
    let (doc, _clock) = created();
    let inner = doc.clone();
    let (busy, text) = doc
        .edit(EditOptions::undoable("Add the date"), |w| {
            w.insert(&w.read().start(), "Monday")?;
            let text = w.with_native(|am| {
                let content = Inspection::new(am).unwrap().content().clone();
                am.text(&content).unwrap()
            });
            Ok::<_, Error>((inner.with_native(|_| ()), text))
        })
        .unwrap();
    assert!(matches!(busy, Err(Error::Busy)));
    assert!(text.is_some_and(|text| text.contains("Monday")));
}
