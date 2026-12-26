use proseframe::Document;
use proseframe::adapter::store::{Persistent, Store};
use proseframe::document::testing::Chosen;
use proseframe::document::{Access, Backend, Loader, Opening};
use proseframe::model::{ModelError, Schema, testing};
use proseframe::store::StoreError;

use crate::model::common::failing::FailingStore;

use super::{handle, profile, session};

struct NoLoads;

impl Backend for NoLoads {
    fn create_store(&self) -> Result<Box<dyn Store>, StoreError> {
        Ok(Box::new(FailingStore::new(Chosen.create_store()?).0))
    }
}

impl Persistent for NoLoads {
    fn load_store(&self, _: &[u8]) -> Result<Box<dyn Store>, StoreError> {
        panic!("a store opened in memory is loaded from no bytes")
    }
}

fn texts_of<B: Backend>(doc: &Document<B>) -> Vec<String> {
    doc.read(|r| {
        (0..r.block_count())
            .map(|i| r.block_text(i).unwrap())
            .collect()
    })
    .unwrap()
}

#[test]
fn a_store_in_memory_opens_as_it_is_with_nothing_saved_or_loaded_under_a_backend_of_its_kind() {
    if !testing::skip_unless_persist() {
        return;
    }
    let (writer, _clock) = handle(&["Um, so this is", "the second"]);
    let bytes = writer.checkpoint().unwrap().snapshot().to_vec();
    let (store, switch) = FailingStore::new(testing::load_store(&bytes).unwrap());
    let reading = session().0.with_access(Access::ReadOnly);
    let opened = Document::open(
        NoLoads,
        profile(Schema::builtin()),
        reading,
        Opening::InMemory(Box::new(store)),
    )
    .unwrap();
    assert_eq!(texts_of(&opened), ["Um, so this is", "the second"]);
    assert_eq!(switch.serializations(), 0);
    let (other, _) = FailingStore::new(testing::load_store(&bytes).unwrap());
    let refused = Document::open(
        Chosen,
        profile(Schema::builtin()),
        session().0,
        Opening::InMemory(Box::new(other)),
    );
    assert!(matches!(
        refused,
        Err(proseframe::document::Error::Model(ModelError::Store(
            StoreError::Mismatch(_)
        )))
    ));
}

#[test]
fn a_document_loaded_on_another_thread_opens_as_one_opened_here() {
    if !testing::skip_unless_persist() {
        return;
    }
    let (writer, _clock) = handle(&["the first", "the second"]);
    let bytes = writer.checkpoint().unwrap().snapshot().to_vec();
    let profile = || profile(Schema::builtin());
    for from_destination in [false, true] {
        let opening = |bytes| match from_destination {
            true => Opening::FromDestination(bytes),
            false => Opening::Saved(bytes),
        };
        let session = session().0;
        let here = Document::open(Chosen, profile(), session.clone(), opening(&bytes)).unwrap();
        let loader = Loader::new(Chosen, &profile(), &session);
        let loaded = std::thread::scope(|scope| {
            let load = scope.spawn(|| loader.load(opening(&bytes)));
            load.join().unwrap().unwrap()
        });
        let opened = loaded.open(profile(), session).unwrap();
        assert_eq!(texts_of(&opened), texts_of(&here));
        assert_eq!(opened.unsent(), here.unsent(), "{from_destination}");
    }
    let loader = Loader::new(Chosen, &profile(), &session().0);
    let loaded = loader.load(Opening::Saved(&bytes)).unwrap();
    let other = proseframe::document::Profile::new(
        "another format",
        Schema::builtin(),
        profile().config().clone(),
    );
    assert!(loaded.open(other, session().0).is_err());
}

#[cfg(feature = "automerge")]
#[test]
fn an_automerge_document_opens_from_its_autocommit() {
    let initial =
        proseframe::document::Initial::new().content(super::paragraphs_of(&["ferry pier"]));
    let made = Document::create(
        proseframe::document::Automerge,
        profile(Schema::builtin()),
        session().0,
        initial,
    )
    .unwrap();
    let native = made.with_native(automerge::AutoCommit::clone).unwrap();
    let opened = Document::open(
        proseframe::document::Automerge,
        profile(Schema::builtin()),
        session().0,
        native,
    )
    .unwrap();
    assert_eq!(texts_of(&opened), ["ferry pier"]);
}

#[cfg(feature = "automerge")]
#[test]
fn a_copy_of_the_destinations_document_owes_it_nothing_and_writes_beside_it() {
    use proseframe::document::{Automerge, Initial};
    let session = || session().0;
    let initial = Initial::new().content(super::paragraphs_of(&["ferry pier"]));
    let profile = || profile(Schema::builtin());
    let made = Document::create(Automerge, profile(), session(), initial).unwrap();
    let mut held = made.with_native(automerge::AutoCommit::clone).unwrap();
    let opened = Document::open(
        Automerge,
        profile(),
        session(),
        Opening::copy_from_destination(held.clone()),
    )
    .unwrap();
    assert_eq!(texts_of(&opened), ["ferry pier"]);
    assert!(!opened.unsent());
    let native = opened.with_native(automerge::AutoCommit::clone).unwrap();
    assert_ne!(native.get_actor(), held.get_actor());
    opened
        .execute(proseframe::engine::Command::InsertText("the ".into()))
        .unwrap();
    assert!(opened.unsent());
    let mut written = opened.with_native(automerge::AutoCommit::clone).unwrap();
    held.merge(&mut written).unwrap();
    let merged = Document::open(Automerge, profile(), session(), held).unwrap();
    assert_eq!(texts_of(&merged), ["the ferry pier"]);
}
