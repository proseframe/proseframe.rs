use proseframe::Document;
use proseframe::adapter::store::{Persistent, Store};
use proseframe::document::testing::Chosen;
use proseframe::document::{Access, Backend, Opening};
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
